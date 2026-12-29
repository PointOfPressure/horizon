//! One bounded writer owner. Receiving callbacks never block their own receive loop
//! while a large reply waits for the peer to drain its socket or memory pipe.
use horizon_mod_runtime::byte_channel::{self, Permit, ReserveError, Sender, TrySendError};
use horizon_protocol::payload_negotiation::Phase;
use horizon_protocol::{
    Error, Result,
    adapter::ServerVersion,
    connection::{Closer, ConnWriter, Framing},
    frame::FrameSize,
};
use mod_api::{PayloadFrameStage, PayloadId, PayloadSendError, SendPacketError};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicBool, Ordering},
};

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::thread::JoinHandle;

/// What the writer thread owns.
struct Drain {
    writer: ConnWriter,
    receiver: byte_channel::Receiver<WriteJob>,
    batch: Vec<u8>,
    scratch: Vec<u8>,
    running: Arc<AtomicBool>,
    #[cfg(any(test, feature = "test-payload-probe"))]
    writing: Arc<[std::sync::atomic::AtomicUsize; 4]>,
}
impl Drain {
    /// Write `first` and what is queued behind it. True when the connection is finished.
    fn write(&mut self, first: WriteJob) -> bool {
        let Self {
            writer,
            receiver,
            batch,
            scratch,
            running,
            #[cfg(any(test, feature = "test-payload-probe"))]
            writing,
        } = self;
        batch.clear();
        let mut disconnect = matches!(&first, WriteJob::Disconnect(_));
        #[cfg(any(test, feature = "test-payload-probe"))]
        let mut jobs_in_batch = 1usize;
        #[cfg(any(test, feature = "test-payload-probe"))]
        {
            let bytes = match &first {
                WriteJob::Packet(b) | WriteJob::Contents(b) | WriteJob::Disconnect(b) => b.len(),
            };
            writing[0].fetch_add(1, Ordering::Relaxed);
            writing[2].store(bytes, Ordering::Relaxed);
            writing[3].store(1, Ordering::Relaxed);
        }
        let mut result = match first {
            WriteJob::Packet(body) | WriteJob::Disconnect(body) => {
                writer.frame_body_into(&body, scratch, batch)
            }
            WriteJob::Contents(contents) => {
                writer.frame_into(&contents, batch);
                Ok(())
            }
        };
        if result.is_err() {
            batch.clear();
        }
        while result.is_ok() && !disconnect && batch.len() < 64 * 1024 {
            let Ok(next) = receiver.try_recv() else {
                break;
            };
            if matches!(&next, WriteJob::Disconnect(_)) {
                disconnect = true;
            }
            #[cfg(any(test, feature = "test-payload-probe"))]
            {
                jobs_in_batch += 1;
                writing[0].fetch_add(1, Ordering::Relaxed);
            }
            let batch_end = batch.len();
            let next_result = match next {
                WriteJob::Packet(body) | WriteJob::Disconnect(body) => {
                    writer.frame_body_into(&body, scratch, batch)
                }
                WriteJob::Contents(contents) => {
                    writer.frame_into(&contents, batch);
                    Ok(())
                }
            };
            if next_result.is_err() {
                batch.truncate(batch_end);
                result = next_result;
                break;
            }
        }
        if !batch.is_empty() {
            let write_result = writer.write_framed(batch);
            if write_result.is_err() {
                result = write_result;
            }
        }
        batch.clear();
        scratch.clear();
        if batch.capacity() > 256 * 1024 {
            batch.shrink_to(64 * 1024);
        }
        if scratch.capacity() > 256 * 1024 {
            scratch.shrink_to(64 * 1024);
        }
        #[cfg(any(test, feature = "test-payload-probe"))]
        {
            if result.is_ok() {
                writing[1].fetch_add(jobs_in_batch, Ordering::Relaxed);
            }
            writing[2].store(0, Ordering::Relaxed);
            writing[3].store(0, Ordering::Relaxed);
        }
        if result.is_err() || disconnect {
            running.store(false, Ordering::Release);
            writer.shutdown();
            return true;
        }
        false
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
type InlineWriter = Arc<Mutex<Option<Drain>>>;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
thread_local! {
    static INLINE: std::cell::RefCell<Vec<Weak<Mutex<Option<Drain>>>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn drain_inline(worker: &Mutex<Option<Drain>>) {
    if let Some(drain) = worker.lock().unwrap().as_mut() {
        while let Ok(first) = drain.receiver.try_recv() {
            if drain.write(first) {
                break;
            }
        }
    }
}
/// Writes what every live writer has queued: for a published payload, which knows no writer.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn pump_inline() {
    let live: Vec<InlineWriter> = INLINE.with_borrow_mut(|inline| {
        inline.retain(|worker| worker.strong_count() > 0);
        inline.iter().filter_map(Weak::upgrade).collect()
    });
    for worker in live {
        drain_inline(&worker);
    }
}

const CAPACITY: usize = 16 * 1024 * 1024;
// Covers the pending transaction journal record as well as the queue's own node.
const PUBLICATION_OVERHEAD: usize = 512;
enum WriteJob {
    Packet(Vec<u8>),
    Contents(Vec<u8>),
    Disconnect(Vec<u8>),
}

#[derive(Clone)]
pub(crate) struct QueuedWriter(Arc<Inner>);
pub(crate) struct Inner {
    #[cfg(any(test, feature = "test-payload-probe"))]
    // attempts, successful send returns, active input bytes, active calls.
    // ConnWriter::send_contents returns after write_all; it does not flush.
    probe: Arc<[std::sync::atomic::AtomicUsize; 4]>,
    sender: Mutex<Option<Sender<WriteJob>>>,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    worker: Mutex<Option<JoinHandle<ConnWriter>>>,
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    worker: InlineWriter,
    framing: Framing,
    closer: Arc<Closer>,
    alive: Arc<AtomicBool>,
    retired: AtomicBool,
    terminal: AtomicBool,
    version: ServerVersion,
    /// The older release this writer's client is on (`ConnWriter::older_client`).
    client: Option<ServerVersion>,
    secure_chat: Box<dyn Fn() -> Option<bool> + Send + Sync>,
    biome_seed: Box<dyn Fn() -> Option<i64> + Send + Sync>,
    phase: Mutex<(u64, Phase)>,
}
impl std::ops::Deref for QueuedWriter {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

/// Prepared once, charged immediately, invisible to the writer until root commit.
pub struct PreparedPayload {
    permit: Permit<WriteJob>,
    job: WriteJob,
    alive: Arc<AtomicBool>,
}
impl PreparedPayload {
    pub fn publish(self) -> std::result::Result<(), PayloadSendError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PayloadSendError::Disconnected);
        }
        self.permit
            .publish(self.job)
            .map_err(|_| PayloadSendError::Disconnected)?;
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        pump_inline();
        Ok(())
    }
}
enum PrepareFailure {
    Closed,
    Full,
    Encode(Error),
}
/// An exact physical writer and protocol incarnation, never a Play/CFG boolean.
pub struct PreparedPacket {
    writer: Weak<Inner>,
    generation: u64,
    payload: PreparedPayload,
}
impl PreparedPacket {
    pub fn publish(self) {
        let Some(writer) = self.writer.upgrade() else {
            return;
        };
        let phase = writer.phase.lock().unwrap();
        if phase.0 == self.generation && phase.1 == Phase::Play {
            let _ = self.payload.publish();
        }
    }
}
impl QueuedWriter {
    #[cfg(any(test, feature = "test-payload-probe"))]
    pub(crate) fn diagnostics(&self) -> String {
        let stats = match self.sender.try_lock() {
            Ok(sender) => sender.as_ref().map(|s| s.stats()),
            Err(_) => return "writer sender busy/poisoned".into(),
        };
        let window = stats.map(|s| CAPACITY.saturating_sub(s.reserved_bytes));
        format!(
            "writer window={window:?} capacity={CAPACITY} alive={} terminal={} retired={} stats={stats:?} send_attempts={} send_ok={} active_send_input_bytes={} active_sends={} flush_count=unavailable(no flush call)",
            self.alive.load(Ordering::Acquire),
            self.terminal.load(Ordering::Acquire),
            self.retired.load(Ordering::Acquire),
            self.probe[0].load(Ordering::Relaxed),
            self.probe[1].load(Ordering::Relaxed),
            self.probe[2].load(Ordering::Relaxed),
            self.probe[3].load(Ordering::Relaxed)
        )
    }
    /// Queue the ACK and change incarnation under the generic-publication gate.
    /// Raw publication uses its separate epoch gate; this never acquires it.
    pub(crate) fn transition_protocol(&self, protocol: Phase, ack: &[u8]) -> Result<()> {
        let mut phase = self.phase.lock().unwrap();
        let generation = phase
            .0
            .checked_add(1)
            .ok_or_else(|| Error::new("network phase incarnation exhausted"))?;
        self.send(ack)?;
        *phase = (generation, protocol);
        Ok(())
    }
    pub(crate) fn prepare_packet(
        &self,
        body: Vec<u8>,
    ) -> std::result::Result<PreparedPacket, SendPacketError> {
        let (generation, protocol) = *self.phase.lock().unwrap();
        if protocol != Phase::Play {
            return Err(SendPacketError::NotInPlay);
        }
        // Legacy adapters are stateful. Their FIFO worker must translate only
        // after root publication, with all preceding ACKs applied in order.
        let prepared = if self.version == ServerVersion::Current {
            self.prepare_contents(body)
        } else {
            self.prepare_job(WriteJob::Packet(body))
        };
        let payload = prepared.map_err(|error| match error {
            PrepareFailure::Closed => SendPacketError::NotConnected,
            PrepareFailure::Full => SendPacketError::Backpressure,
            PrepareFailure::Encode(error) => match error.frame_limit() {
                Some(detail) => SendPacketError::FrameTooLarge {
                    size: detail.size as u64,
                    limit: detail.limit as u64,
                },
                None => SendPacketError::EncodeFailed {
                    message: error.to_string(),
                },
            },
        })?;
        Ok(PreparedPacket {
            writer: Arc::downgrade(&self.0),
            generation,
            payload,
        })
    }
    pub(crate) fn new(writer: ConnWriter) -> Result<Self> {
        let framing = writer.framing();
        let closer = Arc::new(writer.closer()?);
        let alive = Arc::new(AtomicBool::new(true));
        let version = writer.server_version();
        let client = writer.older_client();
        let secure_chat = Box::new(writer.legacy_secure_chat_observer());
        let biome_seed = Box::new(writer.biome_seed_observer());
        let (sender, receiver) = byte_channel::channel(CAPACITY).expect("nonzero writer capacity");
        #[cfg(any(test, feature = "test-payload-probe"))]
        let probe = Arc::new(std::array::from_fn::<_, 4, _>(|_| {
            std::sync::atomic::AtomicUsize::new(0)
        }));
        let drain = Drain {
            writer,
            receiver,
            batch: Vec::with_capacity(4096),
            scratch: Vec::with_capacity(4096),
            running: alive.clone(),
            #[cfg(any(test, feature = "test-payload-probe"))]
            writing: probe.clone(),
        };
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let worker = std::thread::Builder::new()
            .name("horizon-net-write".into())
            .spawn(move || {
                let mut drain = drain;
                while let Ok(first) = drain.receiver.recv() {
                    if drain.write(first) {
                        break;
                    }
                }
                drain.writer
            })
            .map_err(|error| Error::new(format!("cannot start client writer: {error}")))?;
        // The page has no threads: what is queued is written as it is queued.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let worker = {
            let worker = Arc::new(Mutex::new(Some(drain)));
            INLINE.with_borrow_mut(|inline| inline.push(Arc::downgrade(&worker)));
            worker
        };
        Ok(Self(Arc::new(Inner {
            #[cfg(any(test, feature = "test-payload-probe"))]
            probe,
            sender: Mutex::new(Some(sender)),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            worker: Mutex::new(Some(worker)),
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            worker,
            retired: AtomicBool::new(false),
            terminal: AtomicBool::new(false),
            framing,
            closer,
            alive,
            version,
            client,
            secure_chat,
            biome_seed,
            phase: Mutex::new((0, Phase::Configuration)),
        })))
    }
    /// Stop acceptance, cancel unpublished reservations and drain published writes.
    pub(crate) fn drain_and_take(&self) -> Result<ConnWriter> {
        let mut sender = self.sender.lock().unwrap();
        self.retired.store(true, Ordering::Release);
        sender.take();
        drop(sender);
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        let writer = self
            .worker
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| Error::new("writer already taken"))?
            .join()
            .map_err(|_| Error::new("writer panicked"))?;
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let writer = {
            drain_inline(&self.worker);
            self.worker
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| Error::new("writer already taken"))?
                .writer
        };
        if !self.alive.swap(false, Ordering::AcqRel) {
            return Err(Error::new("writer disconnected"));
        }
        Ok(writer)
    }
    pub(crate) fn is_terminal(&self) -> bool {
        self.terminal.load(Ordering::Acquire)
    }
    pub(crate) fn framing(&self) -> Framing {
        self.framing
    }
    pub(crate) fn payload_capacity(&self) -> usize {
        CAPACITY
    }
    pub(crate) fn server_version(&self) -> ServerVersion {
        self.version
    }
    pub(crate) fn older_client(&self) -> Option<ServerVersion> {
        self.client
    }
    pub(crate) fn biome_seed(&self) -> Option<i64> {
        (self.biome_seed)()
    }
    pub(crate) fn legacy_secure_chat_enforcement(&self) -> Option<bool> {
        (self.secure_chat)()
    }
    pub(crate) fn shutdown(&self) {
        if self.retired.load(Ordering::Acquire) {
            return;
        }
        self.alive.store(false, Ordering::Release);
        if !self.retired.load(Ordering::Acquire) {
            self.closer.close();
        }
        self.sender.lock().unwrap().take();
    }
    pub(crate) fn send(&self, body: &[u8]) -> Result<()> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(Error::new("client writer disconnected"));
        }
        let owned = body.to_vec();
        let capacity = owned.capacity();
        let sender = self.sender.lock().unwrap();
        let Some(sender) = sender.as_ref() else {
            return Err(Error::new("writer retired"));
        };
        match sender.try_send(WriteJob::Packet(owned), capacity) {
            Ok(()) => {
                // At once: the server's next step may be a blocking read of the reply.
                #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
                drain_inline(&self.worker);
                Ok(())
            }
            Err(TrySendError::Full(_)) => {
                self.alive.store(false, Ordering::Release);
                self.closer.close();
                Err(Error::new("client writer backpressure"))
            }
            Err(TrySendError::Disconnected(_)) => Err(Error::new("client writer disconnected")),
        }
    }
    pub(crate) fn disconnect(&self, body: Vec<u8>) {
        let mut sender = self.sender.lock().unwrap();
        self.terminal.store(true, Ordering::Release);
        let Some(queue) = sender.take() else {
            return;
        };
        let bytes = body.capacity();
        if queue.try_send(WriteJob::Disconnect(body), bytes).is_err() {
            self.closer.close();
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        drain_inline(&self.worker);
    }
    pub(crate) fn prepare_payload(
        &self,
        body: Vec<u8>,
        id: &PayloadId,
    ) -> std::result::Result<PreparedPayload, PayloadSendError> {
        self.prepare_contents(body)
            .map_err(|failure| match failure {
                PrepareFailure::Closed => PayloadSendError::Disconnected,
                PrepareFailure::Full => PayloadSendError::Backpressure,
                PrepareFailure::Encode(error) => {
                    if let Some(detail) = error.frame_limit() {
                        PayloadSendError::FrameTooLarge {
                            id: id.clone(),
                            stage: match detail.stage {
                                FrameSize::Encoded => PayloadFrameStage::Encoded,
                                FrameSize::Uncompressed => PayloadFrameStage::Uncompressed,
                            },
                            size: detail.size as u64,
                            limit: detail.limit as u64,
                        }
                    } else {
                        PayloadSendError::EncodeFailed(error.to_string())
                    }
                }
            })
    }
    fn prepare_contents(
        &self,
        body: Vec<u8>,
    ) -> std::result::Result<PreparedPayload, PrepareFailure> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PrepareFailure::Closed);
        }
        let contents = self
            .framing
            .contents_owned(body)
            .map_err(PrepareFailure::Encode)?;
        self.prepare_job(WriteJob::Contents(contents))
    }
    fn prepare_job(&self, job: WriteJob) -> std::result::Result<PreparedPayload, PrepareFailure> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(PrepareFailure::Closed);
        }
        let capacity = match &job {
            WriteJob::Packet(bytes) | WriteJob::Contents(bytes) | WriteJob::Disconnect(bytes) => {
                bytes.capacity()
            }
        };
        let sender = self.sender.lock().unwrap();
        let permit = sender
            .as_ref()
            .ok_or(PrepareFailure::Closed)?
            .reserve(capacity.saturating_add(PUBLICATION_OVERHEAD))
            .map_err(|error| match error {
                ReserveError::Full => PrepareFailure::Full,
                ReserveError::Disconnected => PrepareFailure::Closed,
            })?;
        Ok(PreparedPayload {
            permit,
            job,
            alive: self.alive.clone(),
        })
    }
}
#[cfg(test)]
mod tests;

impl Drop for Inner {
    fn drop(&mut self) {
        if !self.retired.load(Ordering::Acquire) && !self.terminal.load(Ordering::Acquire) {
            self.closer.close();
        }
    }
}
