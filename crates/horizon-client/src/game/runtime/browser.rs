//! The game in a browser page.
//!
//! The page (`horizon-client-web`) owns the canvas, the event loop and the
//! async work the browser needs (opening WebGPU, the WebSocket to the proxy);
//! this module lets it run the same `Game` the native client runs. It loads
//! the resources from the mounted package on the page's one thread, starts the
//! game at its title screen, gives it a window and a renderer once the page
//! has them, and passes the window events on.

// game-module-visibility: pub
use crate::game::resource_load::load_resources;
use super::touch::{TouchCommand, TouchStatus};
use super::*;
use winit::event_loop::ActiveEventLoop;

#[cfg(target_arch = "wasm32")]
use {js_sys::Reflect, wasm_bindgen::JsCast, wasm_bindgen::JsValue};

/// Detects if the current browser is Firefox or Safari (which have more limited WebGPU support).
#[cfg(target_arch = "wasm32")]
fn is_firefox_or_safari() -> bool {
    let navigator = Reflect::get(&js_sys::global(), &"navigator".into()).ok();
    let user_agent = navigator
        .and_then(|n| Reflect::get(&n, &"userAgent".into()).ok())
        .and_then(|ua| ua.as_string())
        .unwrap_or_default()
        .to_ascii_lowercase();
    // Chrome, Edge and Opera all carry "Safari/537.36" in their user agent; only a
    // user agent with "safari" and none of the Chromium tokens is really Safari.
    let chromium = ["chrome", "chromium", "crios", "edg", "opr", "android"]
        .iter()
        .any(|t| user_agent.contains(t));
    user_agent.contains("firefox") || (user_agent.contains("safari") && !chromium)
}

/// For non-wasm targets, always return false (no compatibility mode needed).
#[cfg(not(target_arch = "wasm32"))]
fn is_firefox_or_safari() -> bool {
    false
}

/// The game, started for a page.
pub struct BrowserGame {
    game: Game<'static>,
}

impl Options {
    /// The options of a page: no command line, the game's resources where the
    /// page mounted them.
    fn browser(resources: PathBuf, player_name: String, window_size: [u32; 2]) -> Self {
        Self {
            resources,
            distance: 12,
            distance_override: None,
            seed: None,
            creative: false,
            test_terrain: false,
            frames: None,
            paced_by_split: false,
            split_guest: false,
            split_in_main_window: false,
            world_frames: None,
            screenshot_after: None,
            timeout: None,
            report: None,
            world: None,
            look: None,
            time: None,
            weather: None,
            dimension: None,
            no_pause: false,
            control: None,
            offscreen: false,
            headless: false,
            window_size,
            // The page's `?spikes=MS` (`set_spikes`): slow frames' spans in the console.
            spikes: horizon_client::spans::requested_spikes(),
            server: None,
            player_name: Some(player_name),
            dedicated: None,
            convert: None,
            prepare_caches: false,
            benchmark: None,
            benchmark_set: None,
            benchmark_profile: false,
            developer_single_player: false,
            no_experimental_warning: false,
            mods: mods::ModsState {
                overrides_dir: horizon_files::current_dir()
                    .unwrap_or_default()
                    .join(horizon_mod_package::mod_list::DIR),
                ..Default::default()
            },
            execution_role: execution_role::ExecutionRole::Client,
            fullscreen: false,
            // The page mounted the game folder as the working directory.
            game_dir: None,
            quick_play: None,
            session_file: None,
            session_stdin: false,
            pregen: false,
            transfers: None,
        }
    }
}

impl BrowserGame {
    /// Load the resources under `resources` and start the game at its title
    /// screen. Takes seconds: the page does not draw meanwhile.
    pub fn load(
        resources: &std::path::Path,
        player_name: &str,
        server: Option<String>,
    ) -> Result<Self> {
        let started = Instant::now();
        // What `entry::start` does natively, before any settings or text load.
        horizon_client::pad_glyph::install();
        crate::entry::register_engine_parts();
        let mut options =
            Options::browser(resources.to_path_buf(), player_name.to_owned(), [1280, 720]);
        options.server = server;
        horizon_client::spans::enable(options.spikes.is_some());
        let vanilla_root = options.resources.clone();
        if let Some(error) = missing_resources(&vanilla_root, horizon_hooks::engine::get_the_game())
        {
            return Err(error.into());
        }
        let settings = Settings::load(&Game::options_path());
        // The packs the page put in the game's folders and options.txt selected,
        // over the game's resources (a native launch does this in `run`).
        let mut mod_sources = options.mods.clone();
        mod_sources.capture_code_switches(&mods::code_mods_off(&settings.mods, &mod_sources.native));
        let root = super::packs::startup_root(
            &vanilla_root,
            &settings.resource_packs,
            &[],
            &mod_sources,
        )
        .or_else(|e| {
            log::warn!("Horizon: resource packs not applied: {e}");
            mods::content_root(&vanilla_root, &mod_sources)
        })?;
        let loaded = load_resources(
            root,
            super::pack_finders::data_packs(&mod_sources),
            None,
            &vanilla_root,
            &settings,
            started,
            false,
            mods::LoadRole::startup(options.execution_role),
            &Progress::new(),
            &mut |_, _| {},
        )?;
        let gui = loaded.gui.ok_or("missing menu bundle")?;
        options.resources = loaded.root.clone();
        let audio = Audio::new(&loaded.pack.source);
        // The game borrows its shared resources for the page's lifetime.
        let res: &'static Arc<Resources> = Box::leak(Box::new(loaded.resources));
        let game = start_game(
            res,
            loaded.pack,
            gui,
            options,
            loaded.pack_error,
            audio,
            vanilla_root,
            started,
            loaded.rest_loader,
            None,
            None,
            loaded.client_applies,
            loaded.entity_models,
        )?
        .ok_or("the game did not start")?;
        Ok(Self { game })
    }

    /// Give the game its window and open WebGPU on it (the renderer with the
    /// block textures). Hold no borrow of the game across the `await`: the
    /// page takes it out of its slot meanwhile.
    pub async fn attach_window(&mut self, window: Arc<Window>) -> Result<()> {
        let game = &mut self.game;
        game.fullscreen = horizon_client::window::FullscreenState::new(false);
        // Detect if we're on Firefox or Safari for compatibility mode
        let compat_mode = is_firefox_or_safari();
        let mut shader_pack = shader_packs::picked_pack_shape(&game.settings);
        shader_pack.draws_flat &= !compat_mode;
        let renderer = build_renderer_async(
            window.clone(),
            false,
            &game.pack,
            &game.gui,
            None,
            None,
            game.settings.horizon.effective_api(),
            game.settings.horizon.translucent_batching,
            game.settings.vsync,
            &game.settings.horizon,
            shader_pack,
            Default::default(),
            (
                game.settings.file.int("textureFiltering"),
                game.settings.file.int("maxAnisotropyBit"),
            ),
            compat_mode,
        )
        .await?;
        game.renderer = Some(renderer);
        game.world_renderer_ready = true;
        game.window = Some(window);
        game.apply_settings();
        game.previous = Instant::now();
        Ok(())
    }

    /// The adapter the renderer opened on: its name and the graphics API.
    pub fn adapter_info(&self) -> Option<(String, String)> {
        let info = self.game.renderer.as_ref()?.adapter_info();
        Some((info.name, format!("{:?}", info.backend)))
    }

    /// A new renderer is waited for: a resource pack change is staged, or the settings
    /// call for another frame.
    pub fn pack_waiting(&self) -> bool {
        self.game.staged_pack.is_some() || self.game.rebuild_waiting
    }

    /// Finish a staged pack change: open the renderer on its textures, then
    /// switch over. Hold no borrow of the game across the `await`.
    pub async fn finish_pack(&mut self) {
        let Some(mut staged) = self.game.staged_pack.take() else {
            if self.game.rebuild_waiting
                && let Err(error) = self.game.rebuild_renderer_async().await
            {
                log::warn!("Horizon: the renderer could not be made again: {error}");
            }
            return;
        };
        log::info!("Horizon: staged pack change: opening the renderer");
        let result = match self.game.build_staged_renderer_async(&mut staged).await {
            Ok(renderer) => self.game.commit_staged_pack(staged, renderer),
            Err(error) => Err(error),
        };
        log::info!("Horizon: staged pack change: done ({})", result.is_ok());
        if let Err(error) = result {
            log::warn!("Horizon: resource reload failed: {error}");
            let from_title = self.game.title.is_some();
            self.game
                .open_options_at(from_title, horizon_client::options_ui::Page::Packs);
            self.game.ui.options.resource_error = Some(error.to_string());
        }
    }

    pub fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.game.window_event(event_loop, id, event);
    }

    pub fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.game.device_event(event_loop, id, event);
    }

    pub fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Packs the player added through the page's picker show in the lists.
        if horizon_files::take_uploaded() {
            self.game.refresh_pack_lists();
            self.game.settings.shader_packs =
                horizon_client::shader_pack_list::scan(&Game::shader_packs_dir());
        }
        #[cfg(target_arch = "wasm32")]
        horizon_client::streaming::begin_web_frame(self.game.screen == Screen::Playing);
        self.game.about_to_wait(event_loop);
    }
    /// Act on what the page's touch overlay queued (see `game/touch.rs`).
    pub fn touch_apply(&mut self, event_loop: &ActiveEventLoop, commands: Vec<TouchCommand>) {
        if let Err(error) = self.game.touch_apply(event_loop, commands) {
            log::warn!("Horizon: touch input: {error}");
        }
    }
    /// What the overlay should show, and the debug snapshot.
    pub fn touch_status(&mut self) -> TouchStatus {
        self.game.touch_status()
    }

    /// Whether a text box has the focus: the page opens an input method for it.
    pub fn wants_text(&self) -> bool {
        self.game.ime_allowed
    }

    /// Whether the game holds the mouse as far as it knows. The browser may have
    /// refused the lock: it does so later, and `set_cursor_grab` has already
    /// said yes by then.
    pub fn wants_pointer_lock(&self) -> bool {
        self.game.captured
    }

    /// The browser freed the mouse, as Escape does while it is captured (the
    /// page gets no key for it): the game menu opens, as the key would.
    pub fn pointer_lost(&mut self) {
        let game = &mut self.game;
        if game.screen == Screen::Playing && game.captured && game.title.is_none() {
            game.keys.clear();
            game.screen = Screen::Paused;
            game.pause_menu = true;
            game.capture(false);
        }
    }

    /// The page wants the game to end: save and leave the world as closing
    /// the window does; the event loop exits when the save is done.
    pub fn request_quit(&mut self) {
        if let Err(error) = self.game.begin_closing_save(true) {
            self.game.error = Some(error.into());
        }
    }
    /// The event loop is ending: save (a world left open) and close.
    pub fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        winit::application::ApplicationHandler::exiting(&mut self.game, event_loop);
    }
    /// Why the game stopped, once it has.
    pub fn take_error(&mut self) -> Option<String> {
        self.game.error.take().map(|e| e.to_string())
    }
}
