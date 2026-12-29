//! Starting, stopping and re-configuring the relay while the program runs:
//! what the control panel (`admin`) drives.

use std::{
    net::{SocketAddr, TcpListener},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

use crate::{Config, Shared, serve_with, stats::unix_now};

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    bound: SocketAddr,
    since: u64,
}

impl Running {
    /// Stop accepting pages. Pages already connected stay.
    fn halt(self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.join();
    }
}

struct State {
    /// Where the relay listens, or will when started.
    listen: SocketAddr,
    running: Option<Running>,
}

/// The relay as the panel sees it.
pub struct Status {
    pub running: bool,
    pub listen: SocketAddr,
    pub since: Option<u64>,
    pub config: Arc<Config>,
}

pub struct Relay {
    pub shared: Arc<Shared>,
    state: Mutex<State>,
}

impl Relay {
    /// A relay that is not yet listening.
    pub fn new(listen: SocketAddr, config: Config) -> Result<Arc<Self>, String> {
        config.check(listen)?;
        Ok(Arc::new(Self {
            shared: Shared::new(Arc::new(config)),
            state: Mutex::new(State {
                listen,
                running: None,
            }),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn launch(&self, listen: SocketAddr) -> Result<Running, String> {
        let listener =
            TcpListener::bind(listen).map_err(|e| format!("cannot listen on {listen}: {e}"))?;
        let bound = listener.local_addr().unwrap_or(listen);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (shared, stop) = (self.shared.clone(), stop.clone());
            std::thread::Builder::new()
                .name("horizon-web-proxy-accept".into())
                .spawn(move || serve_with(listener, shared, stop))
                .map_err(|e| format!("cannot start the relay: {e}"))?
        };
        Ok(Running {
            stop,
            thread,
            bound,
            since: unix_now(),
        })
    }

    pub fn status(&self) -> Status {
        let state = self.lock();
        Status {
            running: state.running.is_some(),
            listen: state.running.as_ref().map_or(state.listen, |r| r.bound),
            since: state.running.as_ref().map(|r| r.since),
            config: self.shared.config(),
        }
    }

    /// Start listening. Does nothing when already running.
    pub fn start(&self) -> Result<(), String> {
        let mut state = self.lock();
        if state.running.is_some() {
            return Ok(());
        }
        self.shared.config().check(state.listen)?;
        state.running = Some(self.launch(state.listen)?);
        Ok(())
    }

    /// Stop listening and close every connected page.
    pub fn stop(&self) {
        let running = self.lock().running.take();
        if let Some(running) = running {
            running.halt();
        }
        self.shared.stats.disconnect_all();
    }

    /// Use a new address and rules. A running relay keeps serving: the rules
    /// apply to the next page, and a new address is bound before the old one
    /// is given up (connected pages stay either way).
    pub fn apply(&self, listen: SocketAddr, config: Config) -> Result<(), String> {
        config.check(listen)?;
        let mut state = self.lock();
        if state.running.is_some() && state.listen != listen {
            let replacement = self.launch(listen)?;
            if let Some(old) = state.running.replace(replacement) {
                old.halt();
            }
        }
        state.listen = listen;
        self.shared.set_config(Arc::new(config));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{net::TcpStream, time::Duration};

    use super::*;

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn accepts(addr: SocketAddr) -> bool {
        TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
    }

    #[test]
    fn start_stop_and_move_to_another_port() {
        let (a, b): (SocketAddr, SocketAddr) = (
            ([127, 0, 0, 1], free_port()).into(),
            ([127, 0, 0, 1], free_port()).into(),
        );
        let relay = Relay::new(a, Config::default()).unwrap();
        assert!(!relay.status().running);
        relay.start().unwrap();
        assert!(relay.status().running);
        assert!(accepts(a));
        relay.apply(b, Config::default()).unwrap();
        assert!(accepts(b));
        assert!(!accepts(a), "the old port is given up");
        relay.stop();
        assert!(!relay.status().running);
        assert!(!accepts(b));
    }

    #[test]
    fn an_address_others_can_reach_needs_rules() {
        let open: SocketAddr = ([0, 0, 0, 0], free_port()).into();
        assert!(Relay::new(open, Config::default()).is_err());
        let relay = Relay::new(([127, 0, 0, 1], free_port()).into(), Config::default()).unwrap();
        assert!(relay.apply(open, Config::default()).is_err());
        let ruled = Config {
            allow_origins: vec!["https://me.example".into()],
            allow_targets: vec!["mc.example".into()],
            ..Config::default()
        };
        relay.apply(open, ruled).unwrap();
    }

    #[test]
    fn a_port_in_use_leaves_the_running_relay_alone() {
        let a: SocketAddr = ([127, 0, 0, 1], free_port()).into();
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        let relay = Relay::new(a, Config::default()).unwrap();
        relay.start().unwrap();
        assert!(
            relay
                .apply(taken.local_addr().unwrap(), Config::default())
                .is_err()
        );
        assert!(accepts(a));
        assert_eq!(relay.status().listen, a);
        relay.stop();
    }
}
