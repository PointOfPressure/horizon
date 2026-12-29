//! Files the browser keeps between visits: the server list and the options. They live in
//! `horizon_files`' in-memory tree while the page runs, and in the page's
//! `localStorage` (as base64) between visits.
//!
//! Worlds will need more room than `localStorage` has and will use another
//! store; only these small files are kept here.

use std::{cell::RefCell, path::Path, sync::Arc};

use base64::Engine;
use horizon_client::options_file::{OptionsFile, V};
use wasm_bindgen::{JsCast, JsValue};

/// The files kept, by absolute path in the in-memory tree.
const KEPT: [&str; 11] = [
    "/horizon/servers.dat",
    "/horizon/options.txt",
    "/horizon/horizon-player.txt",
    "/horizon/command_history.txt",
    // Which mods are on, and the keys chosen for them (`mod.<id>:true`, `key.<id>.<name>`).
    "/horizon/horizon-mods.txt",
    // Where the player nudged or hid the HUD's corner boxes.
    "/horizon/hud-layout.txt",
    // Horizon's own settings beside `options.txt`: graphics, extras, controllers, touch.
    "/horizon/horizon-graphics.txt",
    "/horizon/horizon-extras.txt",
    "/horizon/horizon-controller.txt",
    "/horizon/horizon-touch.json",
    // The creative inventory's saved hotbars.
    "/horizon/hotbar.nbt",
];
/// Folders whose every file is kept, each bounded by its mod's own quota (`localStorage` holds about 5 MB per
/// origin for all of it): a native mod's settings (`horizon-mods/.horizon-mod-data/<id>/<key>`, where
/// `Game::native_data_dir` puts them), a WebAssembly mod's `storage` (`.horizon-mod-data/` beside the game's own
/// files) and the mods' shared `config/` folder.
const KEPT_DIRS: [&str; 3] = [
    "/horizon/horizon-mods/.horizon-mod-data/",
    "/horizon/.horizon-mod-data/",
    "/horizon/config/",
];
const PREFIX: &str = "horizon.file:";

/// Worlds live here. They are too big for `localStorage`, so the page keeps
/// them in IndexedDB: the change hook records every write and removal under
/// this path, and [`take_saved_changes`] hands them to the page each frame.
const SAVES: &str = "/horizon/saves/";

/// Where F2 writes (`Game::take_screenshot`).
const SCREENSHOTS: &str = "/horizon/screenshots/";

/// The writer flushes as it goes: only a file that ends in PNG's last chunk is a picture.
fn whole_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG") && bytes.ends_with(b"IEND\xaeB`\x82")
}

/// Hands the file to the browser's downloads through a link it clicks itself.
fn download(name: &str, png: &[u8]) -> Result<(), JsValue> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or_else(|| JsValue::from_str("no document"))?;
    let link: web_sys::HtmlElement = document.create_element("a")?.unchecked_into();
    let base64 = base64::engine::general_purpose::STANDARD.encode(png);
    link.set_attribute("href", &format!("data:image/png;base64,{base64}"))?;
    link.set_attribute("download", name)?;
    link.click();
    Ok(())
}

fn kept(path: &str) -> bool {
    KEPT.contains(&path) || KEPT_DIRS.iter().any(|dir| path.starts_with(dir))
}

/// A world file written (`Some`) or removed (`None`) since the page last took
/// the changes.
pub struct SavedChange {
    pub path: String,
    pub bytes: Option<Vec<u8>>,
}

thread_local! {
    /// World files written or removed (`false`) since the page last took the
    /// changes. Only the paths: a region file is megabytes and is written many
    /// times between two flushes, so its bytes are read once, when taken.
    static SAVED_CHANGES: RefCell<std::collections::HashMap<String, bool>> =
        RefCell::new(std::collections::HashMap::new());
}

fn record_saved_change(path: &str, written: bool) {
    SAVED_CHANGES.with_borrow_mut(|changes| {
        changes.insert(path.to_owned(), written);
    });
}

/// The world files changed since the last call, for the page to write to (or
/// delete from) IndexedDB. Taking them clears the queue.
pub fn take_saved_changes() -> Vec<SavedChange> {
    SAVED_CHANGES
        .with_borrow_mut(std::mem::take)
        .into_iter()
        .map(|(path, written)| {
            let bytes = written.then(|| horizon_files::read(&path).ok()).flatten();
            SavedChange { path, bytes }
        })
        .collect()
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

thread_local! {
    static INSTALLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Load the kept files into the tree, then keep them up to date as they change.
/// Once per instance: the launcher's calls before `run_game` come first, so
/// what it writes goes on top of what was kept, and is kept in turn.
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let Some(storage) = storage() else {
        log::warn!("Horizon web: no browser storage; the server list will not be kept");
        return;
    };
    let engine = base64::engine::general_purpose::STANDARD;
    let dirs: Vec<String> = KEPT_DIRS
        .iter()
        .map(|dir| format!("{PREFIX}{dir}"))
        .collect();
    let stored = (0..storage.length().unwrap_or(0))
        .filter_map(|i| storage.key(i).ok().flatten())
        .filter(|key| dirs.iter().any(|dir| key.starts_with(dir)));
    let paths: Vec<String> = KEPT
        .iter()
        .map(|path| (*path).to_owned())
        .chain(stored.map(|key| key[PREFIX.len()..].to_owned()))
        .collect();
    let files: Vec<(&str, Arc<[u8]>)> = paths
        .iter()
        .filter_map(|path| {
            let text = storage
                .get_item(&format!("{PREFIX}{path}"))
                .ok()
                .flatten()?;
            let bytes = engine.decode(text).ok()?;
            Some((path.as_str(), Arc::from(bytes)))
        })
        .collect();
    horizon_files::mount(Path::new("/"), files);
    horizon_files::set_change_hook(move |path, bytes| {
        let Some(path) = path.to_str() else {
            return;
        };
        // Worlds go to IndexedDB (the page flushes `take_saved_changes`);
        // the small kept files to `localStorage` here.
        if path.starts_with(SAVES) {
            record_saved_change(path, bytes.is_some());
            return;
        }
        // F2: the browser has no screenshots folder, so the finished PNG is downloaded.
        if let Some(name) = path.strip_prefix(SCREENSHOTS) {
            if let Some(png) = bytes.filter(|bytes| whole_png(bytes))
                && let Err(e) = download(name, png)
            {
                log::warn!("Horizon web: could not download {name}: {e:?}");
            }
            return;
        }
        if !kept(path) {
            return;
        }
        let key = format!("{PREFIX}{path}");
        let stored = match bytes {
            Some(bytes) => storage.set_item(&key, &engine.encode(bytes)).is_ok(),
            None => storage.remove_item(&key).is_ok(),
        };
        if !stored {
            log::warn!("Horizon web: could not store {path} in this browser");
        }
    });
    first_visit_options();
}

/// The distances a first visit starts with. Vanilla's 12 and 12 are too much for
/// a page, which generates, lights, meshes and ticks all of it on one thread.
const RENDER_DISTANCE: i32 = 8;
const SIMULATION_DISTANCE: i32 = 5;

/// Writes the options a page starts with when this browser has none yet; a
/// player's own `options.txt` is never touched.
fn first_visit_options() {
    let path = Path::new("/horizon/options.txt");
    if horizon_files::exists(path) {
        return;
    }
    let mut options = OptionsFile::default();
    options.set("renderDistance", V::Int(RENDER_DISTANCE));
    options.set("simulationDistance", V::Int(SIMULATION_DISTANCE));
    if let Err(e) = horizon_files::write(path, options.serialize().as_bytes()) {
        log::warn!("Horizon web: could not write the starting options: {e}");
    }
}

/// The name the player joins servers with (`localStorage`, `horizon.name`):
/// `requested` if it is a valid one (and then kept), else the kept name, else
/// a random one that is then kept. Valid: the game's own rule for an offline
/// name (`StringUtil.isValidPlayerName`, and not empty), which the launcher's
/// Profile page applies too.
pub fn player_name(requested: Option<&str>) -> String {
    let valid = horizon_client::offline_name::is_valid;
    let storage = storage();
    let stored = storage
        .as_ref()
        .and_then(|s| s.get_item("horizon.name").ok().flatten())
        .filter(|n| valid(n));
    let name = requested
        .filter(|n| valid(n))
        .map(str::to_owned)
        .or(stored.clone())
        .unwrap_or_else(|| {
            let seed = (js_sys::Math::random() * 4_294_967_296.0) as u64;
            horizon_client::offline_name::generate(seed)
        });
    if stored.as_deref() != Some(&name)
        && let Some(storage) = storage
    {
        let _ = storage.set_item("horizon.name", &name);
    }
    name
}

#[cfg(test)]
mod tests {
    use super::kept;

    #[test]
    fn what_the_game_writes_for_mods_is_kept() {
        // Where Game::native_data_dir, mod_list::FILE and Game::native_config_dir write.
        assert!(kept(
            "/horizon/horizon-mods/.horizon-mod-data/effect_timer/times"
        ));
        assert!(kept("/horizon/horizon-mods.txt"));
        assert!(kept("/horizon/hud-layout.txt"));
        assert!(kept("/horizon/config/chat_notify.json"));
        assert!(kept("/horizon/options.txt"));
        // Worlds go to IndexedDB, and unrelated files are not kept.
        assert!(!kept("/horizon/saves/World/level.dat"));
        assert!(!kept("/horizon/resourcepacks/pack.zip"));
    }
}
