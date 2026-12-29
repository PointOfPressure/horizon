//! Horizon's own game in the page.
//!
//! The page owns the canvas and the event loop; the game itself is
//! `horizon_client::game::browser::BrowserGame`, the same `Game` the native
//! client runs. After the resource package is mounted, a task loads the game's
//! resources on the page's one thread (the page stops while it runs), opens
//! WebGPU on the canvas and then hands every window event to the game.

use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

use horizon_client::game::browser::BrowserGame;
use horizon_client_render::graphics::WebBackend;
use wasm_bindgen::prelude::*;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys},
    window::{Window, WindowId},
};

/// Where the resource package's files are mounted.
pub(crate) const RESOURCE_ROOT: &str = "/horizon/resources";

/// What the page reads back for its status line and the smoke test.
#[derive(Default)]
struct Report {
    state: &'static str,
    adapter: String,
    /// `webgpu` or `webgl`.
    backend: &'static str,
    /// What the resource package gave.
    resources: String,
    size: [u32; 2],
    frames: u32,
    error: Option<String>,
}

/// Wait `ms` milliseconds without blocking the page.
pub(crate) async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The running browser client, for the page's status line.
#[wasm_bindgen]
pub struct WebClient {
    report: Rc<RefCell<Report>>,
    /// The page asked the game to end (`quit`).
    quit: Rc<std::cell::Cell<bool>>,
    /// The window, to wake the event loop for `quit`.
    window: Rc<RefCell<Option<Arc<Window>>>>,
}

#[wasm_bindgen]
impl WebClient {
    /// `loading`, `running` or `error`.
    #[wasm_bindgen(getter)]
    pub fn state(&self) -> String {
        self.report.borrow().state.to_owned()
    }

    /// The graphics API in use.
    #[wasm_bindgen(getter)]
    pub fn adapter(&self) -> String {
        self.report.borrow().adapter.clone()
    }

    /// The graphics API in use: `webgpu` or `webgl`.
    #[wasm_bindgen(getter)]
    pub fn backend(&self) -> String {
        self.report.borrow().backend.to_owned()
    }
    /// Ask the game to end: it saves and leaves its world, closes its
    /// connection, then stops its event loop and calls the page's
    /// `horizonQuit(reason)`. The page drops the instance afterwards.
    pub fn quit(&self) {
        self.quit.set(true);
        // A loop that waits for events needs one to notice.
        if let Some(window) = self.window.borrow().as_ref() {
            window.request_redraw();
        }
    }

    /// What the resource package gave.
    #[wasm_bindgen(getter)]
    pub fn resources(&self) -> String {
        self.report.borrow().resources.clone()
    }

    /// Frames drawn.
    #[wasm_bindgen(getter)]
    pub fn frames(&self) -> u32 {
        self.report.borrow().frames
    }

    /// The size of the last frame, `width x height`.
    #[wasm_bindgen(getter)]
    pub fn size(&self) -> String {
        let [width, height] = self.report.borrow().size;
        format!("{width}x{height}")
    }

    /// Why the client stopped, when `state` is `error`.
    #[wasm_bindgen(getter)]
    pub fn error(&self) -> Option<String> {
        self.report.borrow().error.clone()
    }
}

#[wasm_bindgen]
extern "C" {
    /// The page's file picker (`bootstrap.js`): adds the chosen files to `folder`.
    #[wasm_bindgen(js_name = horizonPickFiles)]
    fn pick_files(folder: &str);
    /// The launcher's hook for the end of the game (`session.js`): `reason` is
    /// `quit` or `error`.
    #[wasm_bindgen(js_name = horizonQuit, catch)]
    fn page_quit(reason: &str) -> Result<(), JsValue>;
}

/// Tell the launcher the game ended; a page without the hook ignores it.
fn tell_page(reason: &str) {
    if let Err(error) = page_quit(reason) {
        log::debug!("Horizon web: no horizonQuit hook: {error:?}");
    }
}

/// Where the page's `path` is in the game's tree: a relative one (the launcher's
/// `resourcepacks/x.zip`) is in the game's folder, `/horizon`, which is where the
/// game looks (`horizon_files::current_dir`), not at the root.
pub(crate) fn game_path(path: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(path);
    if path.is_absolute() {
        path.to_owned()
    } else {
        horizon_files::current_dir()
            .unwrap_or_else(|_| "/horizon".into())
            .join(path)
    }
}

/// A file the player added (or one kept from an earlier visit) at `path`, in
/// the game's folders: resource packs, shader packs.
#[wasm_bindgen]
pub fn add_uploaded_file(path: &str, bytes: &[u8]) -> Result<(), JsValue> {
    let path = game_path(path);
    match compressed(&path, bytes) {
        Some(packed) => horizon_files::mount_lazy(
            std::path::Path::new("/"),
            std::rc::Rc::new(Compressed(packed)),
            [(&path, 0, bytes.len() as u64)],
        ),
        None => {
            horizon_files::write(&path, bytes).map_err(|e| JsValue::from_str(&e.to_string()))?
        }
    }
    horizon_files::note_uploaded();
    Ok(())
}

/// A game file held compressed: the downloaded files are a few hundred MB of JSON and NBT
/// (every language alone is 90 MB), which would otherwise fill the page's memory.
struct Compressed(Vec<u8>);

impl horizon_files::Source for Compressed {
    fn read(&self, _: usize) -> std::io::Result<std::sync::Arc<[u8]>> {
        lz4_flex::decompress_size_prepended(&self.0)
            .map(Into::into)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
    }
}

/// `bytes` compressed, when `path` is one of the downloaded game files (which are never
/// saved back) and compressing is worth it: pictures, sounds and zips already are.
fn compressed(path: &Path, bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 4096
        || !path.starts_with(RESOURCE_ROOT)
        || matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("png" | "ogg" | "zip")
        )
    {
        return None;
    }
    let mut packed = lz4_flex::compress_prepend_size(bytes);
    if packed.len() > bytes.len() / 4 * 3 {
        return None;
    }
    packed.shrink_to_fit();
    Some(packed)
}

/// Take away a file added with [`add_uploaded_file`].
#[wasm_bindgen]
pub fn remove_uploaded_file(path: &str) {
    let _ = horizon_files::remove_file(game_path(path));
    horizon_files::note_uploaded();
}

/// A world file kept from an earlier visit (`/horizon/saves/...`), put back in
/// the in-memory tree before the game starts. The page loads these from
/// IndexedDB; writing them does not record a change to save back.
#[wasm_bindgen]
pub fn add_saved_file(path: &str, bytes: &[u8]) -> Result<(), JsValue> {
    if !path.starts_with("/horizon/saves/") {
        return Err(JsValue::from_str(
            "a saved file must be under /horizon/saves/",
        ));
    }
    horizon_files::mount(
        std::path::Path::new("/"),
        [(
            path.trim_start_matches('/'),
            std::sync::Arc::<[u8]>::from(bytes),
        )],
    );
    Ok(())
}

/// The world files written or removed since the last call, for the page to
/// write to (or delete from) IndexedDB: a JS array of `[path, bytes]`, where
/// `bytes` is a `Uint8Array` for a write and `null` for a deletion. The page
/// polls this each frame and when the tab is hidden; what it has not flushed
/// is lost with the tab, as an unsaved world is on a native crash.
#[wasm_bindgen]
pub fn take_saved_changes() -> js_sys::Array {
    let out = js_sys::Array::new();
    for change in crate::persist::take_saved_changes() {
        let pair = js_sys::Array::new();
        pair.push(&JsValue::from_str(&change.path));
        match change.bytes {
            Some(bytes) => pair.push(&js_sys::Uint8Array::from(&bytes[..])),
            None => pair.push(&JsValue::NULL),
        };
        out.push(&pair);
    }
    out
}

/// Use the Horizon proxy at `url` (`ws://host:port`) to reach servers.
#[wasm_bindgen]
pub fn set_proxy(url: &str) {
    crate::net::set_proxy(url);
}

/// Turn on joining servers of older releases (experimental; off until the launcher says so).
#[wasm_bindgen]
pub fn set_older_servers(on: bool) {
    crate::net::set_older_servers(on);
}

/// The release the server about to be joined runs ("" is Auto: its status says).
#[wasm_bindgen]
pub fn set_server_version(name: &str) {
    crate::net::set_server_version(name);
}

/// Ping a server through the proxy and describe the result as JSON:
/// `{"ms": .., "status": {..}}`, or an error with the reason.
#[wasm_bindgen]
pub async fn ping_server(address: String) -> Result<String, JsValue> {
    let (status, ms) = crate::net::ping(&address, std::time::Duration::from_secs(10))
        .await
        .map_err(|e| JsValue::from_str(&e))?;
    Ok(serde_json::json!({ "ms": ms, "status": status }).to_string())
}

/// The game, once it has loaded; taken out while WebGPU opens.
type Slot = Rc<RefCell<Option<BrowserGame>>>;

struct GameApp {
    canvas: Option<web_sys::HtmlCanvasElement>,
    window: Option<Arc<Window>>,
    game: Slot,
    report: Rc<RefCell<Report>>,
    /// The server to join at start (`?join=`).
    join: Option<String>,
    /// The browser freed the mouse since the last frame.
    pointer_lost: Rc<std::cell::Cell<bool>>,
    /// The page asked the game to end.
    quit: Rc<std::cell::Cell<bool>>,
    /// Shared with the `WebClient`, to wake the loop.
    shared_window: Rc<RefCell<Option<Arc<Window>>>>,
    /// The quit was begun (the world is saving).
    quitting: bool,
    /// A text box has the focus, as last told to the page.
    text_wanted: bool,
    /// The `pointerlockchange` listener, removed when the game ends.
    pointer_listener: Option<(web_sys::Document, Closure<dyn FnMut()>)>,
    /// The canvas's `pointerdown` listener, removed when the game ends.
    relock_listener: Option<RelockListener>,
}

type RelockListener = (
    web_sys::HtmlCanvasElement,
    Closure<dyn FnMut(web_sys::PointerEvent)>,
);

/// Locks the pointer on a click while the game believes it already holds it.
/// Firefox refuses a lock asked for outside an input event, which is where the
/// game asks after a chat or inventory key, and nothing asks again.
fn relock_on_click(canvas: &web_sys::HtmlCanvasElement, game: Slot) -> Option<RelockListener> {
    let target = canvas.clone();
    let on_down =
        Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |event: web_sys::PointerEvent| {
            let wanted = event.pointer_type() == "mouse"
                && game
                    .try_borrow()
                    .is_ok_and(|game| game.as_ref().is_some_and(BrowserGame::wants_pointer_lock));
            let locked = target
                .owner_document()
                .is_some_and(|document| document.pointer_lock_element().is_some());
            if wanted && !locked {
                target.request_pointer_lock();
            }
        });
    canvas
        .add_event_listener_with_callback("pointerdown", on_down.as_ref().unchecked_ref())
        .ok()?;
    Some((canvas.clone(), on_down))
}

impl GameApp {
    /// Stop listening to the document: the page keeps nothing of the game.
    fn release_page(&mut self) {
        if let Some((canvas, closure)) = self.relock_listener.take() {
            let _ = canvas.remove_event_listener_with_callback(
                "pointerdown",
                closure.as_ref().unchecked_ref(),
            );
        }
        if let Some((document, closure)) = self.pointer_listener.take() {
            let _ = document.remove_event_listener_with_callback(
                "pointerlockchange",
                closure.as_ref().unchecked_ref(),
            );
        }
    }

    fn fail(report: &Rc<RefCell<Report>>, error: impl std::fmt::Display) {
        let message = error.to_string();
        log::error!("Horizon web: {message}");
        let mut report = report.borrow_mut();
        report.state = "error";
        report.error = Some(message);
    }
}

impl ApplicationHandler for GameApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = Window::default_attributes()
            .with_title("Horizon")
            .with_canvas(self.canvas.take())
            .with_prevent_default(true)
            .with_focusable(true);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                Self::fail(&self.report, format!("could not use the canvas: {error}"));
                return;
            }
        };
        self.window = Some(window.clone());
        *self.shared_window.borrow_mut() = Some(window.clone());
        let (slot, report, join) = (self.game.clone(), self.report.clone(), self.join.take());
        wasm_bindgen_futures::spawn_local(async move {
            // Let the page paint its status before the loaders hold it.
            sleep(150).await;
            let name = crate::persist::player_name(None);
            let started = web_time::Instant::now();
            crate::platform::install();
            let mut game = match BrowserGame::load(Path::new(RESOURCE_ROOT), &name, join) {
                Ok(game) => game,
                Err(error) => return Self::fail(&report, format!("loading the game: {error}")),
            };
            log::info!(
                "Horizon web: game resources loaded in {} ms",
                started.elapsed().as_millis()
            );
            let backend = match crate::backend::choose().await {
                Ok(backend) => backend,
                Err(error) => return Self::fail(&report, error),
            };
            if let Err(error) = game.attach_window(window.clone()).await {
                let hint = match backend {
                    WebBackend::WebGpu => " (add ?renderer=webgl to the address to use WebGL 2)",
                    WebBackend::WebGl => "",
                };
                return Self::fail(&report, format!("opening the graphics: {error}{hint}"));
            }
            {
                let mut report = report.borrow_mut();
                report.state = "running";
                let (api, label) = match backend {
                    WebBackend::WebGpu => ("webgpu", "WebGPU"),
                    WebBackend::WebGl => ("webgl", "WebGL 2 (compatibility)"),
                };
                report.backend = api;
                report.adapter = match game.adapter_info() {
                    Some((name, _)) if !name.is_empty() => format!("{label}: {name}"),
                    _ => label.to_owned(),
                };
            }
            *slot.borrow_mut() = Some(game);
            window.request_redraw();
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        let mut slot = self.game.borrow_mut();
        let Some(game) = slot.as_mut() else {
            if redraw {
                log::debug!("Horizon web: redraw while the game is out of its slot");
            }
            if redraw && let Some(window) = &self.window {
                window.request_redraw();
            }
            return;
        };
        game.window_event(event_loop, id, event);
        if let Some(error) = game.take_error() {
            drop(slot);
            Self::fail(&self.report, error);
            return;
        }
        drop(slot);
        if redraw {
            let mut report = self.report.borrow_mut();
            report.frames += 1;
            if let Some(window) = &self.window {
                let size = window.inner_size();
                report.size = [size.width, size.height];
                window.request_redraw();
            }
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(game) = self.game.borrow_mut().as_mut() {
            game.exiting(event_loop);
        }
        // Drop the game (its renderer and device) and the window (its canvas
        // listeners); the page removes the canvas.
        self.game.borrow_mut().take();
        self.window = None;
        self.shared_window.borrow_mut().take();
        self.release_page();
        let failed = self.report.borrow().state == "error";
        if !failed {
            self.report.borrow_mut().state = "quit";
        }
        tell_page(if failed { "error" } else { "quit" });
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if let Some(game) = self.game.borrow_mut().as_mut() {
            game.device_event(event_loop, id, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.quit.get() && !self.quitting {
            self.quitting = true;
            match self.game.borrow_mut().as_mut() {
                // Save the world and leave it, as closing the window does.
                Some(game) => game.request_quit(),
                // Still loading (or opening WebGPU): nothing to save.
                None => {
                    event_loop.exit();
                    return;
                }
            }
        }
        match self.game.borrow_mut().as_mut() {
            Some(game) => {
                if self.pointer_lost.take() {
                    game.pointer_lost();
                }
                game.about_to_wait(event_loop);
                if game.wants_text() != self.text_wanted {
                    self.text_wanted = !self.text_wanted;
                    let _ = crate::page::text_input(self.text_wanted);
                }
                // The touch overlay's commands, and what it should show next.
                let commands = crate::touch_api::take();
                if !commands.is_empty() {
                    game.touch_apply(event_loop, commands);
                }
                crate::touch_api::report(game.touch_status());
                // The game ends its event loop on an error (opening a world
                // failed): no more events come to report it.
                if let Some(error) = game.take_error() {
                    Self::fail(&self.report, error);
                }
            }
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
        // A resource pack change opens WebGPU on its textures: the game leaves
        // its slot while that is awaited.
        let waiting = self
            .game
            .borrow()
            .as_ref()
            .is_some_and(BrowserGame::pack_waiting);
        if waiting && let Some(mut game) = self.game.borrow_mut().take() {
            log::info!("Horizon web: finishing a staged pack change");
            let slot = self.game.clone();
            wasm_bindgen_futures::spawn_local(async move {
                game.finish_pack().await;
                *slot.borrow_mut() = Some(game);
            });
        }
    }
}

/// What the page's report says when the resources are loose files in [`RESOURCE_ROOT`] rather than a
/// package. Refuses an empty folder: there is nothing to load the game from.
fn loose_resources() -> Result<String, JsValue> {
    if !horizon_files::exists(format!("{RESOURCE_ROOT}/assets/minecraft")) {
        return Err(JsValue::from_str(
            "the game has no files: download them from Mojang on the Play page first",
        ));
    }
    if !horizon_files::exists(format!("{RESOURCE_ROOT}/horizon-resources.json")) {
        return Err(JsValue::from_str(
            "the game data package is missing: this build of the page came without it",
        ));
    }
    // The tables horizon-prepare makes with Java, made here by Horizon's own code where it can.
    let mut made = Vec::new();
    let mut make = |file: &'static str, bytes: &dyn Fn() -> Vec<u8>| -> Result<(), JsValue> {
        let path = format!("{RESOURCE_ROOT}/{file}");
        if !horizon_files::exists(&path) {
            horizon_files::write(&path, bytes())
                .map_err(|e| JsValue::from_str(&format!("{path}: {e}")))?;
            made.push(file);
        }
        Ok(())
    };
    make(horizon_block_facts::FILE, &horizon_block_facts::facts_json)?;
    make(
        horizon_block_facts::FLAGS_FILE,
        &horizon_block_facts::block_flags_json,
    )?;
    // The page puts in the models it read from the downloaded jar (`entity_models`); should that have failed,
    // the game starts with none (unknown layers are skipped) rather than not at all.
    make(horizon_entity_models::FILE, &|| b"{}".to_vec())?;
    Ok(if made.is_empty() {
        "files downloaded from Mojang".to_owned()
    } else {
        format!(
            "files downloaded from Mojang, {} made by Horizon",
            made.join(", ")
        )
    })
}

/// `entity-models.json` (the mob, chest, sign... models) read from the client jar the player downloaded from
/// Mojang, by running the jar's own model code in Horizon's interpreter (`horizon-entity-models`). The page calls
/// this once per downloaded jar and keeps the result (web/harness.js).
#[wasm_bindgen]
pub fn entity_models(jar: &[u8]) -> Result<Vec<u8>, JsValue> {
    let started = web_time::Instant::now();
    let models =
        horizon_entity_models::entity_models_json(jar).map_err(|e| JsValue::from_str(&e))?;
    log::info!(
        "Horizon web: {} entity model layers read from the client jar in {:.1} s{}",
        models.layers,
        started.elapsed().as_secs_f32(),
        if models.skipped.is_empty() {
            String::new()
        } else {
            format!(
                " ({} skipped: {})",
                models.skipped.len(),
                models.skipped.join("; ")
            )
        }
    );
    Ok(models.json)
}

/// Whether this build plays from the files downloaded from Mojang plus the game data package. A game built
/// before that (an older build with native mods in it) lacks this export, and the page does not use it.
#[wasm_bindgen]
pub fn loads_mojang_download() -> bool {
    true
}

/// Start the game on the canvas with id `canvas_id` and return at once; the
/// resources load in a task and `WebClient.state` follows it.
///
/// The game reads the files the page put in [`RESOURCE_ROOT`] (the ones downloaded from Mojang) and
/// `resources`, the game data package that ships with the page (`tools/web_data_pack.py`).
#[wasm_bindgen]
pub fn run_game(
    canvas_id: &str,
    resources: Option<js_sys::Uint8Array>,
    join: Option<String>,
) -> Result<WebClient, JsValue> {
    crate::console::install();
    crate::persist::install();
    crate::plugins::install();
    // Saving chunks runs in the frame here: LZ4 (one of vanilla's
    // `region-file-compression` choices) costs a fraction of deflate. Regions
    // written either way stay readable.
    horizon_world::compression::Compression::configure("lz4");
    horizon_client::net::set_ping_starter(|address, timeout, done| {
        wasm_bindgen_futures::spawn_local(async move {
            done(crate::net::ping(&address, timeout).await);
        });
    });
    horizon_client::net::set_web_connector(crate::connect::start);
    // Single player's server and its window share the page's thread: a read
    // on the memory connection runs the window's end (`crate::local`).
    horizon_protocol::connection::set_blocked_read_hook(crate::local::pump);
    horizon_files::set_upload_hook(|folder| pick_files(&folder.to_string_lossy()));
    horizon_client::profile::set_other_looks(crate::eagler::other_look);
    // The page has already put the files downloaded from Mojang in the folder one by one
    // (`add_uploaded_file`, web/harness.js). The package, when there is one, is Horizon's game data that
    // ships with the page (no Mojang file); it mounts beside them. Then what is still missing is made.
    let packaged = match resources {
        Some(bytes) => {
            let mounted = crate::package::mount(bytes, Path::new(RESOURCE_ROOT))
                .map_err(|e| JsValue::from_str(&format!("game data package: {e}")))?;
            Some(format!(
                "game data: {} files ({:.1} MB) verified",
                mounted.entries,
                mounted.bytes as f64 / 1e6
            ))
        }
        None => None,
    };
    let loose = loose_resources()?;
    let resources = match packaged {
        Some(packaged) => format!("{loose}; {packaged}"),
        None => loose,
    };
    let canvas = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id(canvas_id))
        .ok_or_else(|| JsValue::from_str(&format!("no element with id `{canvas_id}`")))?
        .dyn_into::<web_sys::HtmlCanvasElement>()
        .map_err(|_| JsValue::from_str(&format!("`{canvas_id}` is not a <canvas>")))?;
    // Escape frees a captured mouse without a key event: tell the game.
    let pointer_lost = Rc::new(std::cell::Cell::new(false));
    let mut pointer_listener = None;
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        let lost = pointer_lost.clone();
        let observed = document.clone();
        let on_change = Closure::<dyn FnMut()>::new(move || {
            if observed.pointer_lock_element().is_none() {
                lost.set(true);
            }
        });
        let _ = document.add_event_listener_with_callback(
            "pointerlockchange",
            on_change.as_ref().unchecked_ref(),
        );
        pointer_listener = Some((document, on_change));
    }
    let quit = Rc::new(std::cell::Cell::new(false));
    let shared_window = Rc::new(RefCell::new(None));
    let event_loop = EventLoop::new().map_err(|e| JsValue::from_str(&e.to_string()))?;
    let report = Rc::new(RefCell::new(Report {
        state: "loading",
        resources,
        ..Default::default()
    }));
    let game: Slot = Rc::default();
    let relock_listener = relock_on_click(&canvas, game.clone());
    event_loop.spawn_app(GameApp {
        canvas: Some(canvas),
        window: None,
        game,
        report: report.clone(),
        join,
        pointer_lost,
        quit: quit.clone(),
        shared_window: shared_window.clone(),
        quitting: false,
        text_wanted: false,
        pointer_listener,
        relock_listener,
    });
    Ok(WebClient {
        report,
        quit,
        window: shared_window,
    })
}
