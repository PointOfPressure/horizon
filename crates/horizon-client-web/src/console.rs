//! `log` records and panics to the browser console.
//!
//! Horizon logs its renderer start step by step (`startup_step`); in the
//! browser those lines and any panic message go to the developer console,
//! where a crash would otherwise show only `unreachable executed`.

use std::sync::Once;

use wasm_bindgen::JsValue;

struct Console;

impl log::Log for Console {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = JsValue::from_str(&format!("[{}] {}", record.level(), record.args()));
        match record.level() {
            log::Level::Error => web_sys::console::error_1(&line),
            log::Level::Warn => web_sys::console::warn_1(&line),
            log::Level::Info => web_sys::console::info_1(&line),
            log::Level::Debug | log::Level::Trace => web_sys::console::debug_1(&line),
        }
    }

    fn flush(&self) {}
}

static CONSOLE: Console = Console;

/// Route `log` and panics to the console; later calls do nothing.
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if log::set_logger(&CONSOLE).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
        std::panic::set_hook(Box::new(|info| {
            // The page's stack names the Rust functions the panic came through.
            let stack = js_sys::Reflect::get(&js_sys::Error::new(""), &JsValue::from_str("stack"))
                .ok()
                .and_then(|stack| stack.as_string())
                .unwrap_or_default();
            web_sys::console::error_1(&JsValue::from_str(&format!(
                "Horizon panicked: {info}\n{stack}"
            )));
            // A panic aborts the instance, so the game's state never turns to "error": the page
            // reads the message here and goes back to the launcher with it (web/session.js).
            let _ = js_sys::Reflect::set(
                &js_sys::global(),
                &JsValue::from_str("horizonPanic"),
                &JsValue::from_str(&info.to_string()),
            );
        }));
    });
}
