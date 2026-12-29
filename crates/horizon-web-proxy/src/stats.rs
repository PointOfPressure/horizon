//! What the relay is doing and has done: the pages connected now, the servers
//! they reach, and how many bytes went each way. The control panel (`admin`)
//! shows it. It holds addresses and byte counts only, never packet contents,
//! and it lives in memory: restarting the program starts it afresh.
//!
//! "Down" is data going down to the pages (server to page), "up" the other way.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::{IpAddr, Shutdown, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

/// How many finished or refused connections are remembered.
const RECENT: usize = 200;
/// Bounds on what a stranger can make the program remember.
const MAX_PEERS: usize = 10_000;
const MAX_TARGETS: usize = 500;

/// Seconds since 1970.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Bytes moved by one connection; the two relay threads add to it.
#[derive(Default)]
pub struct Counters {
    pub up: AtomicU64,
    pub down: AtomicU64,
}

struct Live {
    ip: Option<IpAddr>,
    origin: String,
    host: String,
    port: u16,
    started: Instant,
    started_unix: u64,
    counters: Arc<Counters>,
    /// A handle to the page's socket, to close it from outside.
    page: Option<TcpStream>,
}

#[derive(Default, Clone)]
struct Target {
    connections: u64,
    up: u64,
    down: u64,
    last: u64,
}

/// How a connection ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// It was relayed.
    Relayed,
    /// It was turned away by the rules (origin, target, limit).
    Refused,
    /// The server could not be reached.
    Failed,
}

impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Relayed => "relayed",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
        }
    }
}

pub struct Finished {
    pub time: u64,
    pub peer: String,
    pub target: String,
    pub outcome: Outcome,
    pub detail: String,
    pub seconds: u64,
    pub up: u64,
    pub down: u64,
}

#[derive(Default)]
struct Inner {
    live: HashMap<u64, Live>,
    targets: HashMap<String, Target>,
    recent: VecDeque<Finished>,
    peers: HashSet<IpAddr>,
    closed_up: u64,
    closed_down: u64,
    relayed: u64,
    refused: u64,
    failed: u64,
}

pub struct Stats {
    /// Pages being served now, from the handshake until they close.
    pub active: AtomicUsize,
    started: Instant,
    next: AtomicU64,
    inner: Mutex<Inner>,
}

impl Default for Stats {
    fn default() -> Self {
        Self::new()
    }
}

/// One connection in a [`Snapshot`].
pub struct SessionView {
    pub id: u64,
    pub peer: String,
    pub origin: String,
    pub host: String,
    pub port: u16,
    pub since: u64,
    pub seconds: u64,
    pub up: u64,
    pub down: u64,
}

impl SessionView {
    /// `host:port` of the server this connection reaches.
    pub fn target(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// One Minecraft server in a [`Snapshot`].
pub struct TargetView {
    pub target: String,
    pub connections: u64,
    pub active: usize,
    pub up: u64,
    pub down: u64,
    pub last: u64,
}

/// Everything the panel shows, taken at one moment.
pub struct Snapshot {
    pub uptime: u64,
    pub active: usize,
    pub users_active: usize,
    pub users_total: usize,
    pub relayed: u64,
    pub refused: u64,
    pub failed: u64,
    pub up: u64,
    pub down: u64,
    pub sessions: Vec<SessionView>,
    pub targets: Vec<TargetView>,
    pub recent: Vec<Finished>,
}

impl Stats {
    pub fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            started: Instant::now(),
            next: AtomicU64::new(1),
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A page is now being relayed to `host:port`.
    pub fn open(
        &self,
        ip: Option<IpAddr>,
        origin: &str,
        host: &str,
        port: u16,
        page: &TcpStream,
    ) -> Session<'_> {
        let id = self.next.fetch_add(1, Relaxed);
        let counters = Arc::new(Counters::default());
        let key = target_key(host, port);
        let mut inner = self.lock();
        if let Some(ip) = ip
            && (inner.peers.len() < MAX_PEERS || inner.peers.contains(&ip))
        {
            inner.peers.insert(ip);
        }
        if inner.targets.len() < MAX_TARGETS || inner.targets.contains_key(&key) {
            let target = inner.targets.entry(key).or_default();
            target.connections += 1;
            target.last = unix_now();
        }
        inner.relayed += 1;
        inner.live.insert(
            id,
            Live {
                ip,
                origin: origin.to_owned(),
                host: host.to_owned(),
                port,
                started: Instant::now(),
                started_unix: unix_now(),
                counters: counters.clone(),
                page: page.try_clone().ok(),
            },
        );
        Session {
            stats: self,
            id,
            counters,
        }
    }

    /// A page that was turned away or whose server could not be reached.
    pub fn reject(
        &self,
        ip: Option<IpAddr>,
        host: &str,
        port: u16,
        outcome: Outcome,
        detail: &str,
    ) {
        let mut inner = self.lock();
        match outcome {
            Outcome::Failed => inner.failed += 1,
            _ => inner.refused += 1,
        }
        let peer = ip.map_or_else(|| "?".to_owned(), |i| i.to_string());
        push_recent(
            &mut inner,
            Finished {
                time: unix_now(),
                peer,
                target: target_key(host, port),
                outcome,
                detail: detail.to_owned(),
                seconds: 0,
                up: 0,
                down: 0,
            },
        );
    }

    /// Close one connection from outside. Returns whether it was open.
    pub fn disconnect(&self, id: u64) -> bool {
        let page = self
            .lock()
            .live
            .get(&id)
            .and_then(|l| l.page.clone_stream());
        match page {
            Some(page) => {
                let _ = page.shutdown(Shutdown::Both);
                true
            }
            None => false,
        }
    }

    /// Close every connection.
    pub fn disconnect_all(&self) {
        let pages: Vec<TcpStream> = self
            .lock()
            .live
            .values()
            .filter_map(|l| l.page.clone_stream())
            .collect();
        for page in pages {
            let _ = page.shutdown(Shutdown::Both);
        }
    }

    /// Forget the history and zero the counters (connections stay open).
    pub fn reset(&self) {
        let mut inner = self.lock();
        let live = std::mem::take(&mut inner.live);
        let peers: HashSet<IpAddr> = live.values().filter_map(|l| l.ip).collect();
        for l in live.values() {
            l.counters.up.store(0, Relaxed);
            l.counters.down.store(0, Relaxed);
        }
        let mut targets: HashMap<String, Target> = HashMap::new();
        for l in live.values() {
            let target = targets.entry(target_key(&l.host, l.port)).or_default();
            target.connections += 1;
            target.last = l.started_unix;
        }
        *inner = Inner {
            live,
            targets,
            peers,
            ..Inner::default()
        };
    }

    pub fn snapshot(&self) -> Snapshot {
        let inner = self.lock();
        let mut up = inner.closed_up;
        let mut down = inner.closed_down;
        let keys: Vec<(u64, String)> = inner
            .live
            .iter()
            .map(|(id, l)| (*id, target_key(&l.host, l.port)))
            .collect();
        let mut sessions = Vec::with_capacity(inner.live.len());
        let mut live_ips = HashSet::new();
        let mut live_up_down: HashMap<String, (u64, u64, usize)> = HashMap::new();
        for (id, key) in &keys {
            let l = &inner.live[id];
            let (u, d) = (l.counters.up.load(Relaxed), l.counters.down.load(Relaxed));
            up += u;
            down += d;
            let entry = live_up_down.entry(key.clone()).or_default();
            entry.0 += u;
            entry.1 += d;
            entry.2 += 1;
            if let Some(ip) = l.ip {
                live_ips.insert(ip);
            }
            sessions.push(SessionView {
                id: *id,
                peer: l.ip.map_or_else(|| "?".to_owned(), |i| i.to_string()),
                origin: l.origin.clone(),
                host: l.host.clone(),
                port: l.port,
                since: l.started_unix,
                seconds: l.started.elapsed().as_secs(),
                up: u,
                down: d,
            });
        }
        sessions.sort_by_key(|s| std::cmp::Reverse(s.id));
        let mut target_views: Vec<TargetView> = inner
            .targets
            .iter()
            .map(|(key, t)| {
                let live = live_up_down.get(key).copied().unwrap_or_default();
                TargetView {
                    target: key.clone(),
                    connections: t.connections,
                    active: live.2,
                    up: t.up + live.0,
                    down: t.down + live.1,
                    last: t.last,
                }
            })
            .collect();
        target_views.sort_by(|a, b| {
            (b.active, b.connections, b.last).cmp(&(a.active, a.connections, a.last))
        });
        Snapshot {
            uptime: self.started.elapsed().as_secs(),
            active: self.active.load(Relaxed),
            users_active: live_ips.len(),
            users_total: inner.peers.len(),
            relayed: inner.relayed,
            refused: inner.refused,
            failed: inner.failed,
            up,
            down,
            sessions,
            targets: target_views,
            recent: inner
                .recent
                .iter()
                .rev()
                .map(|f| Finished {
                    time: f.time,
                    peer: f.peer.clone(),
                    target: f.target.clone(),
                    outcome: f.outcome,
                    detail: f.detail.clone(),
                    seconds: f.seconds,
                    up: f.up,
                    down: f.down,
                })
                .collect(),
        }
    }
}

fn target_key(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_ascii_lowercase())
}

fn push_recent(inner: &mut Inner, finished: Finished) {
    if inner.recent.len() >= RECENT {
        inner.recent.pop_front();
    }
    inner.recent.push_back(finished);
}

/// `Option<TcpStream>` cloned without the `?` noise.
trait CloneStream {
    fn clone_stream(&self) -> Option<TcpStream>;
}
impl CloneStream for Option<TcpStream> {
    fn clone_stream(&self) -> Option<TcpStream> {
        self.as_ref().and_then(|s| s.try_clone().ok())
    }
}

/// An open connection; dropping it records how it went.
pub struct Session<'a> {
    stats: &'a Stats,
    id: u64,
    counters: Arc<Counters>,
}

impl Session<'_> {
    pub fn counters(&self) -> Arc<Counters> {
        self.counters.clone()
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let mut inner = self.stats.lock();
        // `reset` keeps live entries, so this is normally there.
        let Some(live) = inner.live.remove(&self.id) else {
            return;
        };
        let (up, down) = (
            self.counters.up.load(Relaxed),
            self.counters.down.load(Relaxed),
        );
        inner.closed_up += up;
        inner.closed_down += down;
        let key = target_key(&live.host, live.port);
        if let Some(target) = inner.targets.get_mut(&key) {
            target.up += up;
            target.down += down;
        }
        let seconds = live.started.elapsed().as_secs();
        push_recent(
            &mut inner,
            Finished {
                time: unix_now(),
                peer: live.ip.map_or_else(|| "?".to_owned(), |i| i.to_string()),
                target: key,
                outcome: Outcome::Relayed,
                detail: String::new(),
                seconds,
                up,
                down,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    fn pair() -> TcpStream {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let _ = listener.accept().unwrap();
        client
    }

    #[test]
    fn sessions_are_counted_while_open_and_after() {
        let stats = Stats::new();
        let page = pair();
        let ip: IpAddr = "10.0.0.7".parse().unwrap();
        let session = stats.open(Some(ip), "null", "Play.Example.org", 25565, &page);
        session.counters().down.fetch_add(300, Relaxed);
        session.counters().up.fetch_add(20, Relaxed);
        let open = stats.snapshot();
        assert_eq!((open.users_active, open.users_total), (1, 1));
        assert_eq!((open.up, open.down), (20, 300));
        assert_eq!(open.targets[0].target, "play.example.org:25565");
        assert_eq!(open.targets[0].active, 1);
        drop(session);
        let closed = stats.snapshot();
        assert!(closed.sessions.is_empty());
        assert_eq!((closed.up, closed.down), (20, 300));
        assert_eq!(closed.targets[0].down, 300);
        assert_eq!(closed.recent[0].outcome, Outcome::Relayed);
        assert_eq!(closed.users_total, 1);
    }

    #[test]
    fn rejections_are_listed_newest_first_and_reset_clears_them() {
        let stats = Stats::new();
        stats.reject(None, "a", 1, Outcome::Refused, "one");
        stats.reject(None, "b", 2, Outcome::Failed, "two");
        let snap = stats.snapshot();
        assert_eq!((snap.refused, snap.failed), (1, 1));
        assert_eq!(snap.recent[0].detail, "two");
        stats.reset();
        let snap = stats.snapshot();
        assert!(snap.recent.is_empty());
        assert_eq!((snap.refused, snap.failed, snap.relayed), (0, 0, 0));
    }
}
