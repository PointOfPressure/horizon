//! A browser `WebSocket` as a stream of binary messages that Rust code can
//! `await`: the page's side of the connection to `horizon-web-proxy`.
//!
//! The browser calls back from its event loop; the callbacks queue messages
//! and wake the task that waits for them.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    task::{Poll, Waker},
};

use js_sys::Uint8Array;
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

/// Why a read returned no bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsError {
    /// The socket closed (after any queued messages were read).
    Closed { code: u16, reason: String },
    /// Nothing arrived in time.
    Timeout,
}

/// One WebSocket message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Binary(Vec<u8>),
    Text(String),
}

#[derive(Default)]
struct State {
    opened: bool,
    queue: VecDeque<Message>,
    closed: Option<(u16, String)>,
    waker: Option<Waker>,
}

impl State {
    fn wake(&mut self) {
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

/// The callbacks, kept alive as long as the socket.
struct Handlers {
    _open: Closure<dyn FnMut()>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
}

pub struct WsStream {
    socket: WebSocket,
    state: Rc<RefCell<State>>,
    _handlers: Handlers,
}

/// A browser timer that sets `fired` and wakes the waiting task.
struct Timer {
    handle: i32,
    _callback: Closure<dyn FnMut()>,
}

impl Timer {
    fn start(ms: i32, fired: Rc<Cell<bool>>, state: Rc<RefCell<State>>) -> Option<Self> {
        let callback = Closure::<dyn FnMut()>::new(move || {
            fired.set(true);
            state.borrow_mut().wake();
        });
        let handle = web_sys::window()?
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                ms,
            )
            .ok()?;
        Some(Self {
            handle,
            _callback: callback,
        })
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.handle);
        }
    }
}

impl WsStream {
    /// Open `url` and wait for it to open. `Err` says why not.
    pub async fn connect(url: &str, timeout_ms: i32, relay: bool) -> Result<Self, String> {
        let socket = WebSocket::new(url).map_err(|e| format!("bad proxy address {url}: {e:?}"))?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let state = Rc::new(RefCell::new(State::default()));
        let on_open = {
            let state = state.clone();
            Closure::<dyn FnMut()>::new(move || {
                let mut state = state.borrow_mut();
                state.opened = true;
                state.wake();
            })
        };
        let on_message = {
            let state = state.clone();
            Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
                let data = event.data();
                let message = if let Some(text) = data.as_string() {
                    Message::Text(text)
                } else if let Ok(buffer) = data.dyn_into::<js_sys::ArrayBuffer>() {
                    Message::Binary(Uint8Array::new(&buffer).to_vec())
                } else {
                    return;
                };
                let mut state = state.borrow_mut();
                state.queue.push_back(message);
                state.wake();
            })
        };
        let on_close = {
            let state = state.clone();
            Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
                let mut state = state.borrow_mut();
                state.closed = Some((event.code(), event.reason()));
                state.wake();
            })
        };
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        let stream = Self {
            socket,
            state,
            _handlers: Handlers {
                _open: on_open,
                _message: on_message,
                _close: on_close,
            },
        };
        let outcome = stream
            .wait_for(Some(timeout_ms), |state| {
                if state.opened {
                    Some(true)
                } else if state.closed.is_some() {
                    Some(false)
                } else {
                    None
                }
            })
            .await;
        match outcome {
            Ok(true) => Ok(stream),
            Ok(false) | Err(WsError::Closed { .. }) if relay => Err(format!(
                "Could not reach the Horizon proxy at {url}. Start horizon-web-proxy and try again"
            )),
            Ok(false) | Err(WsError::Closed { .. }) => Err(format!("Could not connect to {url}")),
            Err(WsError::Timeout) if relay => {
                Err(format!("The Horizon proxy at {url} did not answer"))
            }
            Err(WsError::Timeout) => Err(format!("{url} did not answer")),
        }
    }

    /// Wait until `ready` gives a value, the socket closes or `timeout_ms` passes.
    async fn wait_for<T>(
        &self,
        timeout_ms: Option<i32>,
        mut ready: impl FnMut(&mut State) -> Option<T>,
    ) -> Result<T, WsError> {
        let fired = Rc::new(Cell::new(false));
        let _timer = timeout_ms.and_then(|ms| Timer::start(ms, fired.clone(), self.state.clone()));
        std::future::poll_fn(|cx| {
            let mut state = self.state.borrow_mut();
            if let Some(value) = ready(&mut state) {
                return Poll::Ready(Ok(value));
            }
            if fired.get() {
                return Poll::Ready(Err(WsError::Timeout));
            }
            state.waker = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }

    /// The next binary message, skipping text ones.
    pub async fn read(&self, timeout_ms: Option<i32>) -> Result<Vec<u8>, WsError> {
        loop {
            if let Message::Binary(bytes) = self.read_message(timeout_ms).await? {
                return Ok(bytes);
            }
        }
    }

    /// The next message. Messages that arrived before a close are still
    /// delivered; the close is reported after them.
    pub async fn read_message(&self, timeout_ms: Option<i32>) -> Result<Message, WsError> {
        let got = self
            .wait_for(timeout_ms, |state| {
                if let Some(message) = state.queue.pop_front() {
                    Some(Ok(message))
                } else {
                    state
                        .closed
                        .clone()
                        .map(|(code, reason)| Err(WsError::Closed { code, reason }))
                }
            })
            .await;
        got?
    }

    pub fn send(&self, bytes: &[u8]) -> Result<(), String> {
        self.socket
            .send_with_u8_array(bytes)
            .map_err(|e| format!("could not send: {e:?}"))
    }

    pub fn send_text(&self, text: &str) -> Result<(), String> {
        self.socket
            .send_with_str(text)
            .map_err(|e| format!("could not send: {e:?}"))
    }
}

impl Drop for WsStream {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}
