//! What the launcher page tells the game before Play: which packs are on.
//!
//! The launcher keeps the player's packs (IndexedDB) and writes them into the
//! game's folders with `add_uploaded_file`. This says which of them are
//! enabled, through the same files the game's own screens write
//! (`options.txt`, `horizon-mods.txt`, `horizon-graphics.txt`), so the game
//! reads them as it reads a player's choices on any other platform.

use std::path::Path;

use horizon_client::{
    graphics::{self, Graphics},
    mod_list::{self, ModList},
    options_file::{OptionsFile, V},
    profile,
};
use wasm_bindgen::prelude::*;

/// The game's folder (`horizon_files::current_dir`), which holds `options.txt`.
const HOME: &str = "/horizon";

/// Apply the launcher's pack choices, given as JSON (a missing field is left
/// as it is): `resourcePacks` (the packs on, bottom first, as the game names
/// them, `file/<name>.zip`), `shader` (the shader pack picked, `""` for none),
/// `mods` (ids of the `.hmod` mods that are on), `nativeMods` (ids of the mods built into this game that are on; with it,
/// the launcher chooses and Options > Mods cannot) and `lang` (`en_us`). Call it
/// after the packs are added with `add_uploaded_file` and before `run_game`.
#[wasm_bindgen]
pub fn set_pack_selection(json: &str) -> Result<(), JsValue> {
    crate::persist::install();
    let selection: serde_json::Value =
        serde_json::from_str(json).map_err(|e| JsValue::from_str(&format!("selection: {e}")))?;
    let strings = |key: &str| -> Option<Vec<String>> {
        selection.get(key)?.as_array().map(|list| {
            list.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
    };
    let text = |key: &str| selection.get(key)?.as_str().map(str::to_owned);
    let dir = Path::new(HOME);
    let options_path = dir.join("options.txt");
    let (packs, lang) = (strings("resourcePacks"), text("lang"));
    if packs.is_some() || lang.is_some() {
        let mut options = horizon_files::read_to_string(&options_path)
            .map(|text| OptionsFile::parse(&text))
            .unwrap_or_default();
        if let Some(packs) = packs {
            options.set("resourcePacks", V::List(packs));
        }
        if let Some(lang) = lang {
            options.set("lang", V::Str(lang));
        }
        write(&options_path, &options.serialize())?;
    }
    if let Some(shader) = text("shader") {
        let mut graphics = Graphics::load(dir);
        graphics.shader_pack = shader;
        write(&dir.join(graphics::FILE), &graphics.serialize())?;
    }
    let (ids, native) = (strings("mods"), strings("nativeMods"));
    if ids.is_some() || native.is_some() {
        let mut list = ModList::load(dir);
        if let Some(ids) = ids {
            list.enabled = ids.into_iter().collect();
        }
        if let Some(native) = native {
            // The launcher chooses the built-in mods: only these run, and the game's own screen
            // cannot change that.
            list.managed = true;
            list.enabled.extend(native);
        }
        write(&dir.join(mod_list::FILE), &list.serialize())?;
    }
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), JsValue> {
    horizon_files::write(path, text.as_bytes())
        .map_err(|e| JsValue::from_str(&format!("{}: {e}", path.display())))
}

/// What the launcher shows about the `.hmod` at `path` in the game's folders
/// (add it with `add_uploaded_file` first), as JSON: `id`, `name`, `version`,
/// `description`, `capabilities`, `hasCode` (it has a WebAssembly component,
/// which needs the browser mod runtime) and `content` (it has blocks, items or
/// assets, which load now).
#[wasm_bindgen]
pub fn mod_info(path: &str) -> Result<String, JsValue> {
    let path = crate::game_app::game_path(path);
    let path = path.as_path();
    let package = horizon_mod_package::Package::read(path).map_err(|e| JsValue::from_str(&e))?;
    let manifest = &package.manifest;
    let content = horizon_mod_package::Content::read(path, manifest)
        .map(|content| !content.is_empty())
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(serde_json::json!({
        "id": manifest.id,
        "name": manifest.name,
        "version": manifest.version,
        "description": manifest.description,
        "capabilities": manifest.capabilities.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "hasCode": manifest.wasm.is_some(),
        "content": content,
    })
    .to_string())
}

/// The player's profile from the launcher, applied on every Play: the game
/// wears it as `profile::load` and `profile::apply` find it (the game has no
/// screen to edit it). `skin` is `"custom"` (with `skin_png`) or the name of a
/// default skin; a missing `cape_png` is no cape. The pictures are checked
/// again here, so a refusal comes back as the error text. Call it before
/// `run_game`.
#[wasm_bindgen]
pub fn set_profile(
    name: &str,
    skin: &str,
    slim: bool,
    skin_png: Option<Vec<u8>>,
    cape_png: Option<Vec<u8>>,
) -> Result<(), JsValue> {
    crate::persist::install();
    profile::write_all(
        Path::new(HOME),
        name,
        skin,
        slim,
        skin_png.as_deref(),
        cape_png.as_deref(),
    )
    .map_err(|e| JsValue::from_str(&e))?;
    // Joins use this name (`persist::player_name`).
    crate::persist::player_name(Some(name));
    Ok(())
}

/// The player has no profile: the game's default skin and a generated name.
#[wasm_bindgen]
pub fn clear_profile() {
    crate::persist::install();
    profile::clear(Path::new(HOME));
}

/// The page's `?spikes=MS`: log the timed spans of every frame slower than `ms`
/// (`HORIZON_SPIKES` on the desktop). A negative value turns it off. Call it
/// before `run_game`.
#[wasm_bindgen]
pub fn set_spikes(ms: f32) {
    horizon_client::spans::request_spikes((ms >= 0.0).then_some(ms));
}

/// Mount the resource package in this instance, so [`default_skin_png`] can
/// read the default skins (the launcher's own instance, not a game's).
#[wasm_bindgen]
pub fn mount_resources(bytes: js_sys::Uint8Array) -> Result<String, JsValue> {
    let mounted = crate::package::mount(bytes, Path::new(crate::game_app::RESOURCE_ROOT))
        .map_err(|e| JsValue::from_str(&format!("resource package: {e}")))?;
    Ok(format!("{} files", mounted.entries))
}

/// A default skin's PNG, from the mounted resources: `index` into
/// `profile::CHARACTERS`, with the wide or slim arms model.
#[wasm_bindgen]
pub fn default_skin_png(index: u32, slim: bool) -> Result<Vec<u8>, JsValue> {
    let character = profile::CHARACTERS
        .get(index as usize)
        .ok_or_else(|| JsValue::from_str("no such default skin"))?;
    let path = format!(
        "{}/assets/minecraft/textures/entity/player/{}/{character}.png",
        crate::game_app::RESOURCE_ROOT,
        if slim { "slim" } else { "wide" }
    );
    horizon_files::read(&path).map_err(|e| JsValue::from_str(&format!("{path}: {e}")))
}

/// The name rule the launcher shows beside a refused name.
#[wasm_bindgen]
pub fn name_rule() -> String {
    profile::NAME_RULE.to_owned()
}
