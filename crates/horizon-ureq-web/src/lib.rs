//! ureq 2's API as the game calls it, for `wasm32-unknown-unknown`. A crate
//! takes it as `ureq` with `extern crate horizon_ureq_web as ureq;` in its root.
//!
//! A page has no sockets and no TLS of its own, and the game's HTTPS clients
//! (accounts, skins, cosmetics, pack downloads) block a thread on the answer,
//! which a page cannot do. So each request fails at once with a transport
//! error, which the callers already treat as "the service did not answer".
//! Natively the real ureq is used; this crate is only the browser build's.
use std::{fmt, io, time::Duration};

/// How a request failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The browser build has no HTTP client.
    Io,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Network Error: no HTTP client in the browser")
    }
}

/// `ureq::Transport`: the request never reached the server.
#[derive(Debug)]
pub struct Transport {
    url: String,
}

impl Transport {
    pub fn kind(&self) -> ErrorKind {
        ErrorKind::Io
    }
    pub fn message(&self) -> Option<&str> {
        Some("no HTTP client in the browser")
    }
    pub fn url(&self) -> Option<&str> {
        Some(&self.url)
    }
}

impl fmt::Display for Transport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.url, self.kind())
    }
}

impl std::error::Error for Transport {}

/// `ureq::Error`. Only `Transport` happens here.
#[derive(Debug)]
pub enum Error {
    Status(u16, Response),
    Transport(Transport),
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        ErrorKind::Io
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Status(code, _) => write!(f, "status code {code}"),
            Error::Transport(t) => t.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

/// `ureq::Response`: never made here, as no request is answered.
#[derive(Debug)]
pub struct Response {
    never: std::convert::Infallible,
}

impl Response {
    pub fn status(&self) -> u16 {
        match self.never {}
    }
    pub fn status_text(&self) -> &str {
        match self.never {}
    }
    pub fn get_url(&self) -> &str {
        match self.never {}
    }
    pub fn header(&self, _name: &str) -> Option<&str> {
        match self.never {}
    }
    pub fn headers_names(&self) -> Vec<String> {
        match self.never {}
    }
    pub fn content_type(&self) -> &str {
        match self.never {}
    }
    pub fn into_string(self) -> io::Result<String> {
        match self.never {}
    }
    pub fn into_reader(self) -> Box<dyn io::Read + Send + Sync + 'static> {
        match self.never {}
    }
}

/// `ureq::Request`.
#[derive(Clone, Debug)]
pub struct Request {
    url: String,
}

impl Request {
    pub fn set(self, _name: &str, _value: &str) -> Self {
        self
    }
    pub fn query(self, _name: &str, _value: &str) -> Self {
        self
    }
    pub fn timeout(self, _timeout: Duration) -> Self {
        self
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    fn fail(&self) -> Result<Response, Error> {
        Err(Error::Transport(Transport {
            url: self.url.clone(),
        }))
    }
    pub fn call(self) -> Result<Response, Error> {
        self.fail()
    }
    pub fn send_string(self, _body: &str) -> Result<Response, Error> {
        self.fail()
    }
    pub fn send_bytes(self, _body: &[u8]) -> Result<Response, Error> {
        self.fail()
    }
    pub fn send_form(self, _form: &[(&str, &str)]) -> Result<Response, Error> {
        self.fail()
    }
    pub fn send(self, _reader: impl io::Read) -> Result<Response, Error> {
        self.fail()
    }
}

/// `ureq::Agent`.
#[derive(Clone, Debug, Default)]
pub struct Agent {}

impl Agent {
    pub fn new() -> Self {
        Self {}
    }
    pub fn request(&self, _method: &str, url: &str) -> Request {
        Request {
            url: url.to_owned(),
        }
    }
    pub fn get(&self, url: &str) -> Request {
        self.request("GET", url)
    }
    pub fn post(&self, url: &str) -> Request {
        self.request("POST", url)
    }
    pub fn put(&self, url: &str) -> Request {
        self.request("PUT", url)
    }
    pub fn delete(&self, url: &str) -> Request {
        self.request("DELETE", url)
    }
    pub fn head(&self, url: &str) -> Request {
        self.request("HEAD", url)
    }
}

/// `ureq::AgentBuilder`: what it sets has no effect.
#[derive(Clone, Debug, Default)]
pub struct AgentBuilder {}

impl AgentBuilder {
    pub fn new() -> Self {
        Self {}
    }
    pub fn timeout(self, _timeout: Duration) -> Self {
        self
    }
    pub fn timeout_connect(self, _timeout: Duration) -> Self {
        self
    }
    pub fn timeout_read(self, _timeout: Duration) -> Self {
        self
    }
    pub fn timeout_write(self, _timeout: Duration) -> Self {
        self
    }
    pub fn user_agent(self, _agent: &str) -> Self {
        self
    }
    pub fn redirects(self, _count: u32) -> Self {
        self
    }
    pub fn max_idle_connections(self, _count: usize) -> Self {
        self
    }
    pub fn max_idle_connections_per_host(self, _count: usize) -> Self {
        self
    }
    pub fn https_only(self, _only: bool) -> Self {
        self
    }
    pub fn build(self) -> Agent {
        Agent {}
    }
}

pub fn agent() -> Agent {
    Agent::new()
}
pub fn request(method: &str, url: &str) -> Request {
    Agent::new().request(method, url)
}
pub fn get(url: &str) -> Request {
    request("GET", url)
}
pub fn post(url: &str) -> Request {
    request("POST", url)
}
pub fn put(url: &str) -> Request {
    request("PUT", url)
}
pub fn delete(url: &str) -> Request {
    request("DELETE", url)
}
pub fn head(url: &str) -> Request {
    request("HEAD", url)
}

#[cfg(test)]
mod tests {
    /// Every request fails before it is sent, as with no network.
    #[test]
    fn requests_fail_as_transport_errors() {
        let agent = super::AgentBuilder::new().user_agent("test").build();
        match agent.get("https://example.invalid/x").set("A", "b").call() {
            Err(super::Error::Transport(t)) => {
                assert_eq!(t.url(), Some("https://example.invalid/x"));
            }
            _ => panic!("expected a transport error"),
        }
        assert!(
            super::post("https://example.invalid")
                .send_string("{}")
                .is_err()
        );
    }
}
