//! The page's side of the input the browser only lets JavaScript reach
//! (`web/input.js`). A page without the hooks makes these errors.
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = horizonClipboardRead, catch)]
    pub(crate) fn clipboard_read() -> Result<Option<String>, JsValue>;
    #[wasm_bindgen(js_name = horizonClipboardWrite, catch)]
    pub(crate) fn clipboard_write(text: &str) -> Result<(), JsValue>;
    /// Asks for the bytes of a music file; true once no more of it is coming.
    #[wasm_bindgen(js_name = horizonWantSound, catch)]
    pub(crate) fn want_sound(path: &str) -> Result<bool, JsValue>;
    /// Whether a text box has the focus, so the page opens an input method.
    #[wasm_bindgen(js_name = horizonTextInput, catch)]
    pub(crate) fn text_input(wanted: bool) -> Result<(), JsValue>;
}
