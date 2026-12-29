//! The browser's plugin runtime: JavaScript plugins behind the game's hooks (docs/web-plugin-api.md).
//!
//! `horizon_plugin_bridge::Bridge` is installed as the game's one trait mod. It asks [`JsRuntime`] whether a hook has
//! a listener (a flag per hook, which the page sets as plugins come and go), and for a hook that has, hands it the
//! event as JSON text to the page's dispatch function (`web/plugins.js`), which runs the plugins' listeners and
//! returns the event as they left it.
use std::{
    cell::RefCell,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use horizon_plugin_bridge::{Bridge, HOOKS, Runtime, describe};
use mod_api::{ModEntry, __private::try_install};
use wasm_bindgen::prelude::*;

/// Whether each hook (by its place in `HOOKS`) has a listener. Made on first use: the page sets flags as it enables
/// plugins, before the game itself starts.
static LISTENING: OnceLock<Box<[AtomicBool]>> = OnceLock::new();

fn flags() -> &'static [AtomicBool] {
    LISTENING.get_or_init(|| HOOKS.iter().map(|_| AtomicBool::new(false)).collect())
}

thread_local! {
    /// The page's `(hook, json) => json | null`.
    static DISPATCH: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

struct JsRuntime;

impl Runtime for JsRuntime {
    fn listening(&self, hook: usize) -> bool {
        flags()
            .get(hook)
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    fn call(
        &self,
        _hook: usize,
        name: &str,
        event: serde_json::Value,
    ) -> Option<serde_json::Value> {
        DISPATCH.with_borrow(|dispatch| {
            let dispatch = dispatch.as_ref()?;
            let answer = dispatch
                .call2(
                    &JsValue::NULL,
                    &JsValue::from_str(name),
                    &JsValue::from_str(&event.to_string()),
                )
                .ok()?;
            serde_json::from_str(&answer.as_string()?).ok()
        })
    }
}

/// Makes the bridge the game's trait mod. Before the game starts. Safe to call more than once.
pub fn install() {
    static DONE: OnceLock<()> = OnceLock::new();
    if DONE.set(()).is_err() {
        return;
    }
    flags();
    let bridge = ModEntry::new(
        horizon_plugin_bridge::MOD_ID,
        Box::new(Bridge::new(JsRuntime)),
    );
    if !try_install(Arc::from(vec![bridge])) {
        log::warn!("Trait mods were installed before the plugin bridge");
    }
}

/// The hooks the game can hand to plugins, in the order of their ids.
#[wasm_bindgen]
pub fn plugin_hooks() -> js_sys::Array {
    HOOKS.iter().map(|name| JsValue::from_str(name)).collect()
}

/// Tells the game whether the hook with this id has a listener, so it can skip the hooks nobody listens to.
#[wasm_bindgen]
pub fn plugin_set_listening(hook: usize, on: bool) {
    if let Some(flag) = flags().get(hook) {
        flag.store(on, Ordering::Relaxed);
    }
}

/// The page's function the game hands events to: `(hook, json) => json | null`.
#[wasm_bindgen]
pub fn plugin_set_dispatch(dispatch: js_sys::Function) {
    DISPATCH.with_borrow_mut(|slot| *slot = Some(dispatch));
}

/// What a plugin can do with a hook, as JSON: `{"kind": "listen" | "cancel" | "answer", "fields": [{"name", "type",
/// "writable"}]}`; `None` for a name that is not a hook.
#[wasm_bindgen]
pub fn plugin_describe(hook: &str) -> Option<String> {
    let (fields, kind) = describe(hook)?;
    let fields: Vec<_> = fields
        .iter()
        .map(|(name, ty, writable)| serde_json::json!({ "name": name, "type": ty, "writable": writable }))
        .collect();
    Some(serde_json::json!({ "kind": kind, "fields": fields }).to_string())
}

/// Installs the bridge without starting a game: for the page's own checks (`web/tests/plugins-browser.mjs`).
#[wasm_bindgen]
pub fn plugin_install() {
    install();
}

/// Runs the game's own `compute_fov` dispatch (what the camera calls every frame) and returns the field of view
/// the mods left. For the page's checks: no world is needed.
#[wasm_bindgen]
pub fn plugin_probe_fov(degrees: f32) -> f32 {
    horizon_plugin_bridge::probe_fov(degrees)
}

/// Runs the game's own `server_chat` dispatch; true when a mod cancelled the message.
#[wasm_bindgen]
pub fn plugin_probe_chat(name: &str, message: &str) -> bool {
    horizon_plugin_bridge::probe_chat(name, message)
}
