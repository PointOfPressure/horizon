//! An Eaglercraft server from the browser: the plugin's login and its MOTD
//! query, over the WebSocket of a `ws://` or `wss://` address. The messages
//! themselves are `horizon_protocol::eagler`'s.

use std::{cell::RefCell, collections::HashMap, sync::Arc};

use horizon_protocol::{
    PROTOCOL_VERSION,
    eagler::{self, OtherLook},
};
use web_time::Instant;

use crate::{
    net::{Connection, RecvError},
    ws::Message,
};

/// How long each step of the plugin's login may take: it gives a client 10 s
/// for the whole handshake, and the backend's login comes on top.
const STEP_MS: i32 = 30_000;

thread_local! {
    static SKINS: RefCell<Skins> = RefCell::new(Skins::default());
}

/// The skins asked of the plugin and those it sent.
#[derive(Default)]
struct Skins {
    next_request: i32,
    /// Request id → the player it asked for.
    pending: HashMap<i32, u128>,
    /// `None` while asked.
    looks: HashMap<u128, Option<Arc<OtherLook>>>,
    /// Players to ask the plugin about, sent by the connection's task.
    wanted: Vec<u128>,
}

/// What a player of the Eaglercraft server the page is on wears: asked of the
/// plugin the first time, `None` until it answers.
pub fn other_look(uuid: u128) -> Option<Arc<OtherLook>> {
    SKINS.with_borrow_mut(|skins| {
        if let Some(look) = skins.looks.get(&uuid) {
            return look.clone();
        }
        skins.looks.insert(uuid, None);
        skins.wanted.push(uuid);
        None
    })
}

/// Forget the last server's players.
pub fn reset_skins() {
    SKINS.with_borrow_mut(|skins| *skins = Skins::default());
}

/// The requests to send the plugin now.
pub fn take_requests() -> Vec<Vec<u8>> {
    SKINS.with_borrow_mut(|skins| {
        let wanted = std::mem::take(&mut skins.wanted);
        wanted
            .into_iter()
            .map(|uuid| {
                let request = skins.next_request;
                skins.next_request = request.wrapping_add(1);
                skins.pending.insert(request, uuid);
                eagler::request_textures(request, uuid)
            })
            .collect()
    })
}

/// The plugin's messages after their `0xEE`.
pub fn plugin_messages(data: &[u8]) {
    for message in eagler::plugin_messages(data) {
        if let Some((request, look)) = eagler::textures(message) {
            SKINS.with_borrow_mut(|skins| {
                if let Some(uuid) = skins.pending.remove(&request) {
                    skins.looks.insert(uuid, Some(Arc::new(look)));
                }
            });
        }
    }
}

fn recv_error(e: RecvError) -> String {
    eagler::text(&e.to_string())
}

/// The next binary message of the login.
async fn next(c: &mut Connection) -> Result<Vec<u8>, String> {
    loop {
        match c.read_message(Some(STEP_MS)).await {
            Ok(Message::Binary(data)) if !data.is_empty() => return Ok(data),
            Ok(_) => {}
            Err(RecvError::Timeout) => return Err(eagler::text("Timed out")),
            Err(e) => return Err(recv_error(e)),
        }
    }
}

/// The plugin's login (EaglerXServer's HandshakerV5): the name and UUID the
/// server gave, or the reason it refused, as a JSON component.
pub async fn login(c: &mut Connection, name: &str) -> Result<(String, u128), String> {
    c.send(&eagler::client_version(PROTOCOL_VERSION, name))
        .map_err(|e| eagler::text(&e))?;
    let reply = next(c).await?;
    eagler::refusal(&reply)?;
    if !eagler::is_server_version(&reply) {
        return Err(eagler::text("Unexpected reply from the Eaglercraft server"));
    }
    c.send(&eagler::request_login(name))
        .map_err(|e| eagler::text(&e))?;
    // ALLOW_LOGIN comes once the backend took the login.
    let reply = next(c).await?;
    eagler::refusal(&reply)?;
    let allowed = eagler::allow_login(&reply)
        .ok_or_else(|| eagler::text("Unexpected reply from the Eaglercraft server"))?;
    // PROFILE_DATA with the skin and cape, if set (without, the plugin gives
    // the default ones), then FINISH_LOGIN.
    let (skin, cape) = horizon_client::profile::login_look();
    let data = eagler::profile_data(
        skin.as_ref().map(|(rgba, slim)| (rgba.as_slice(), *slim)),
        cape.as_deref(),
    );
    if let Some(data) = data {
        c.send(&data).map_err(|e| eagler::text(&e))?;
    }
    c.send(&eagler::FINISH_LOGIN)
        .map_err(|e| eagler::text(&e))?;
    loop {
        let reply = next(c).await?;
        eagler::refusal(&reply)?;
        if eagler::is_login_finished(&reply) {
            reset_skins();
            return Ok(allowed);
        }
    }
}

/// The server list's status from the plugin's MOTD query, in the JSON a
/// vanilla server answers with, and the round trip in milliseconds.
pub async fn ping(
    c: &mut Connection,
    timeout_ms: i32,
) -> Result<(serde_json::Value, u128), String> {
    let start = Instant::now();
    c.send_text(eagler::MOTD_QUERY)?;
    let reply = loop {
        match c.read_message(Some(timeout_ms)).await {
            Ok(Message::Text(t)) => break t,
            Ok(Message::Binary(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    };
    let elapsed = start.elapsed().as_millis();
    // A server with an icon sends it next, as a message of its own.
    let mut icon = None;
    if eagler::motd_has_icon(&reply) {
        while let Ok(message) = c.read_message(Some(timeout_ms)).await {
            if let Message::Binary(pixels) = message {
                icon = Some(pixels);
                break;
            }
        }
    }
    Ok((
        eagler::status_json(&reply, PROTOCOL_VERSION, icon.as_deref()),
        elapsed,
    ))
}
