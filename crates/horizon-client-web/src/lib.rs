//! Browser entry points for Horizon.
//!
//! In the browser, [`run_game`] runs Horizon's own game (the one the native
//! client runs, `horizon_client::game`) on a canvas through winit's web backend
//! and WebGPU. This crate gives it what a page has instead of an operating
//! system: the resource package as files, a WebSocket to the proxy in place of
//! a socket, and `localStorage` for the options and the server list.
#![forbid(unsafe_code)]

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod backend;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod connect;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod console;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod eagler;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod game_app;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod launch;
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod local;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod net;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod package;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod page;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod persist;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod platform;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod plugins;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod touch_api;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod ws;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use game_app::{
    WebClient, add_saved_file, add_uploaded_file, ping_server, remove_uploaded_file, run_game,
    set_older_servers, set_proxy, set_server_version, take_saved_changes,
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
use horizon_protocol::{
    buf::Reader,
    frame,
    packets::status::{self, StatusResponse},
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use launch::{
    clear_profile, default_skin_png, mount_resources, name_rule, set_pack_selection, set_profile,
};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use plugins::{plugin_describe, plugin_hooks, plugin_set_dispatch, plugin_set_listening};
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use touch_api::{
    debug_state, set_touch, touch_attack, touch_back, touch_button, touch_context, touch_hotbar,
    touch_hotbar_rect, touch_hotbar_step, touch_look, touch_move, touch_pointer, touch_scroll,
    touch_use,
};
use wasm_bindgen::prelude::*;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

/// The pinned Java Edition version implemented by this build.
#[wasm_bindgen]
pub fn game_version() -> String {
    horizon_core::VANILLA_VERSION.to_owned()
}

/// The Java Edition wire protocol implemented by this build.
#[wasm_bindgen]
pub fn protocol_version() -> i32 {
    horizon_protocol::PROTOCOL_VERSION
}

/// Encode and decode a status response through Horizon's packet codec.
///
/// This is the first browser smoke-test boundary. It proves that the packet
/// codec linked into WebAssembly is the same implementation used natively.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[wasm_bindgen]
pub fn round_trip_status(json: &str) -> Result<String, JsValue> {
    let body = status::Clientbound::StatusResponse(StatusResponse {
        json: json.to_owned(),
    })
    .encode();
    let mut reader = Reader::new(&body);
    let id = reader.varint().map_err(js_error)?;
    match status::Clientbound::decode(id, reader.rest()).map_err(js_error)? {
        status::Clientbound::StatusResponse(response) => Ok(response.json),
        _ => Err(JsValue::from_str(
            "status response decoded as another packet",
        )),
    }
}

/// Frame, split and decompress one packet payload using Horizon's native codec.
///
/// `compression_threshold` is absent before Set Compression and otherwise uses
/// the server's non-negative threshold.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[wasm_bindgen]
pub fn round_trip_frame(
    payload: &[u8],
    compression_threshold: Option<u32>,
) -> Result<Vec<u8>, JsValue> {
    let threshold = compression_threshold.map(|value| value as usize);
    let mut encoded = frame::encode(payload, threshold).map_err(js_error)?;
    let contents = crate::net::split_frame(&mut encoded)
        .map_err(js_error)?
        .ok_or_else(|| JsValue::from_str("encoded frame was incomplete"))?;
    if !encoded.is_empty() {
        return Err(JsValue::from_str("encoded frame left trailing bytes"));
    }
    crate::net::frame_body(contents, threshold, &mut frame::Inflater::default()).map_err(js_error)
}
