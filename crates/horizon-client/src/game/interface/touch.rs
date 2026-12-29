//! Touch controls (the browser's HTML overlay, `web/touch.js`).
//!
//! The overlay turns gestures into [`TouchCommand`]s; the page's wasm exports queue
//! them and `BrowserGame` hands them over once per frame. They reach the game by its
//! semantic input, not as made-up key events: the joystick is the analog move vector
//! the controller's left stick already is, a drag is mouse movement for the look code,
//! the buttons are the vanilla key mappings the controller acts as (`pad_action`),
//! Back is the controller's back, and a touch in a menu is a cursor move and a click.
//! Typed text is the one exception: every text screen reads a winit `KeyEvent`, which
//! cannot be built outside winit, so the page sends the soft keyboard's input as real
//! keyboard events on the canvas.

// game-module-visibility: pub
use super::{Game, Screen};
use horizon_client::{Result, gamepad, held::Source, hud::HudBatch};
use serde_json::json;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::ActiveEventLoop,
};
/// Stick travel (0..1 of the joystick's radius) at which the player sprints.
pub const SPRINT_AT: f32 = 0.95;
/// Smallest stick travel that counts as pushing (the controller's dead zone).
pub const DEAD_ZONE: f32 = 0.12;
/// CSS pixels of finger travel to mouse counts, before the sensitivity option.
pub const LOOK_GAIN: f64 = 1.6;
/// What the page can ask of the game.
#[derive(Clone, Debug, PartialEq)]
pub enum TouchCommand {
    /// Touch controls on or off, and their size in percent (live).
    Set { enabled: bool, scale: f32 },
    /// The joystick: x right, y up, each -1..1 of its radius.
    Move(f32, f32),
    /// A drag in CSS pixels (right is positive x, down is positive y).
    Look(f32, f32),
    /// A named button: `jump sneak sprint inventory chat drop perspective attack use`.
    Button(String, bool),
    /// Select a hotbar slot, 0 to 8.
    Hotbar(u8),
    /// Select the next (or previous) hotbar slot.
    HotbarStep(bool),
    /// Back: what Escape does (close the screen, open the game menu).
    Back,
    /// A finger over a menu, in canvas pixels (the renderer's): `phase` 0 down, 1 move,
    /// 2 up; `button` 0 left, 2 right.
    Pointer {
        x: f32,
        y: f32,
        phase: u8,
        button: u8,
    },
    /// A swipe on a menu's list, in CSS pixels (positive scrolls down).
    Scroll(f32),
}
/// What the overlay should show (`context`) and a snapshot for the page's tests.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TouchStatus {
    /// 0 playing, 1 a screen is open, 2 a screen takes typed text, 3 title or loading.
    pub context: u8,
    pub debug: String,
    /// The game's hotbar in canvas pixels (the renderer's), `[left, top, width, height]`
    /// (zeros before a renderer exists).
    pub hotbar: [f32; 4],
}
/// The touch controls' state; off until the page turns them on.
#[derive(Default)]
pub(super) struct TouchState {
    pub(super) enabled: bool,
    /// The overlay's size in percent.
    pub(super) scale: f32,
    /// `[left, forward]` after the dead zone; `None` while the stick rests.
    stick: Option<[f32; 2]>,
    /// The sprint key is held for the stick pushed to its edge.
    sprinting: bool,
    /// The overlay's Sneak and Sprint buttons hold their mapping (`[sneak, sprint]`).
    buttons: [bool; 2],
}
impl TouchState {
    /// Move the stick (x right, y up, raw 0..1 of the radius). Returns the sprint
    /// edge, if it changed: `Some(true)` pressed, `Some(false)` released.
    pub(super) fn set_stick(&mut self, x: f32, y: f32) -> Option<bool> {
        self.stick = gamepad::move_vector([x, y], DEAD_ZONE).map(keys_of);
        // Sprinting needs forward held, as with the keyboard (W with sprint).
        let forward = self.stick.is_some_and(|[_, forward]| forward > 0.0);
        let sprint = forward && x.hypot(y) >= SPRINT_AT;
        (sprint != std::mem::replace(&mut self.sprinting, sprint)).then_some(sprint)
    }
    pub(super) fn stick(&self) -> Option<[f32; 2]> {
        self.stick
    }
    /// Whether the overlay holds sneak (slot 0) or sprint (slot 1). Touch sets no
    /// keyboard modifier, so `heal_hold_latches` must not read the missing Shift or
    /// Control as the key having been let go.
    pub(super) fn holds(&self, slot: usize) -> bool {
        self.enabled
            && (self.buttons.get(slot).copied().unwrap_or(false) || (slot == 1 && self.sprinting))
    }
}
/// The keys a pushed stick stands for: its direction snapped to the nearest of the
/// eight a keyboard has (W, W+D, D...), as `[left, forward]` of -1, 0 or 1. The
/// joystick never walks at an in-between speed: past the dead zone it is the keys.
fn keys_of([left, forward]: [f32; 2]) -> [f32; 2] {
    let eighth = std::f32::consts::FRAC_PI_4;
    let sector = (forward.atan2(left) / eighth).round() as i32;
    match sector.rem_euclid(8) {
        0 => [1.0, 0.0],
        1 => [1.0, 1.0],
        2 => [0.0, 1.0],
        3 => [-1.0, 1.0],
        4 => [-1.0, 0.0],
        5 => [-1.0, -1.0],
        6 => [0.0, -1.0],
        _ => [1.0, -1.0],
    }
}
/// The vanilla mapping a button name stands for.
fn mapping(name: &str) -> Option<&'static str> {
    Some(match name {
        "jump" => "key.jump",
        "sneak" => "key.sneak",
        "sprint" => "key.sprint",
        "inventory" => "key.inventory",
        "chat" => "key.chat",
        "drop" => "key.drop",
        "perspective" => "key.togglePerspective",
        "attack" => "key.attack",
        "use" => "key.use",
        _ => return None,
    })
}
impl Game<'_> {
    /// The joystick as the move vector, while touch controls are on.
    pub(super) fn touch_move(&self) -> Option<[f32; 2]> {
        if self.touch.enabled && !self.pad_in_menu() {
            self.touch.stick()
        } else {
            None
        }
    }
    /// Touch controls are on: the view turns from the overlay's drags without the
    /// pointer being captured (a touch screen has no pointer lock).
    pub(super) fn touch_on(&self) -> bool {
        self.touch.enabled
    }
    /// A screen that takes typed text is open: the page raises the soft keyboard.
    fn touch_wants_text(&mut self) -> bool {
        if self.dialog_open() {
            return false;
        }
        if let Some(title) = self.title.as_mut() {
            return title.has_caret_field() || title.focused_field().is_some();
        }
        self.screen == Screen::Chat
            || self.sign_edit.is_some()
            || self.book.is_some()
            || (self.screen == Screen::Creative && self.creative_screen.tab().search)
            || self.recipe_search_focused()
            || self.mod_browser_typing()
            || self.station_typing()
    }
    /// What the overlay shows, and the snapshot of the player for tests.
    pub fn touch_status(&mut self) -> TouchStatus {
        let loading = self.title.is_some() || self.player.is_none();
        let context = if self.touch_wants_text() {
            2
        } else if loading {
            3
        } else if self.screen != Screen::Playing || self.sign_edit.is_some() || self.book.is_some()
        {
            1
        } else {
            0
        };
        let position = self.player.as_ref().map(|p| {
            [
                p.position.x as f32,
                p.position.y as f32,
                p.position.z as f32,
            ]
        });
        let debug = json!({
            "screen": self.screen_label(),
            "context": context,
            "position": position,
            "yaw": self.yaw,
            "pitch": self.pitch,
            "attacking": self.left,
            "using": self.right,
            "mining": self.mining.is_some(),
            "selected": self.selected,
            "sprinting": self.touch.sprinting,
            "touch": self.touch.enabled,
            "captured": self.captured,
            "cursor": [self.cursor.position.0, self.cursor.position.1],
            "focused": self.focused,
            "target": self.pick().map(|hit| hit.pos),
            "target_block": self.pick().map(|hit| {
                let [x, y, z] = hit.pos;
                (*self.res.facts().get(self.world.block(x, y, z)).name).to_owned()
            }),
            "target_above": self.pick().map(|hit| {
                let [x, y, z] = hit.pos;
                (*self.res.facts().get(self.world.block(x, y + 1, z)).name).to_owned()
            }),
            "held": self.held().map(|stack| json!({ "item": &*stack.item, "count": stack.count })),
            "carried": self.carried.as_ref().map(|stack| json!({ "item": &*stack.item, "count": stack.count })),
        })
        .to_string();
        // Hud.extractItemHotbar: 182x22 GUI pixels, centred, on the bottom edge.
        let hotbar = match self
            .renderer
            .as_ref()
            .map(|r| {
                HudBatch::new(
                    [r.config.width, r.config.height],
                    self.settings.gui_scale_inputs(),
                )
            })
        {
            Some(batch) => {
                let (scale, dpr) = (batch.scale, 1.0_f32);
                let (w, h) = (batch.width as i32, batch.height as i32);
                [
                    (w / 2 - 91) as f32 * scale / dpr,
                    (h - 22) as f32 * scale / dpr,
                    182.0 * scale / dpr,
                    22.0 * scale / dpr,
                ]
            }
            _ => [0.0; 4],
        };
        TouchStatus {
            context,
            debug,
            hotbar,
        }
    }
    /// Act on the commands the page queued since the last frame.
    pub fn touch_apply(
        &mut self,
        event_loop: &ActiveEventLoop,
        commands: Vec<TouchCommand>,
    ) -> Result<()> {
        for command in commands {
            self.touch_command(event_loop, command)?;
        }
        Ok(())
    }
    fn touch_command(&mut self, event_loop: &ActiveEventLoop, command: TouchCommand) -> Result<()> {
        match command {
            TouchCommand::Set { enabled, scale } => {
                if self.touch.enabled && !enabled {
                    self.touch_release()?;
                }
                if enabled != self.touch.enabled {
                    // Touch never locks the pointer: drop a lock the mouse took, and a
                    // grab that had none is not one for the mouse to keep.
                    if enabled {
                        if let Some(window) = &self.window {
                            let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                            window.set_cursor_visible(true);
                        }
                    } else {
                        self.captured = false;
                    }
                    self.capture_mode = None;
                }
                self.touch.enabled = enabled;
                self.touch.scale = scale;
            }
            _ if !self.touch.enabled => {}
            TouchCommand::Move(x, y) => {
                if let Some(down) = self.touch.set_stick(x, y)
                    && !self.pad_in_menu()
                {
                    self.pad_action("key.sprint", down)?;
                }
            }
            TouchCommand::Look(dx, dy) => {
                if self.screen == Screen::Playing && self.title.is_none() {
                    self.mouse.on_move(
                        0.0,
                        0.0,
                        f64::from(dx) * LOOK_GAIN,
                        f64::from(dy) * LOOK_GAIN,
                        true,
                        true,
                    );
                    self.last_input = web_time::Instant::now();
                }
            }
            // The overlay's sneak is a toggle of its own: it sends down to start and up
            // to stop. That is the held Shift key, not the controller's stick click
            // (`pad_action` flips on a press and ignores the release, so the second
            // tap did nothing) nor vanilla's Toggle Sneak (which flips on each press).
            TouchCommand::Button(name, down) if name == "sneak" => {
                self.touch.buttons[0] = down && !self.pad_in_menu();
                if !down || !self.pad_in_menu() {
                    self.touch_sneak(down)?;
                }
            }
            TouchCommand::Button(name, down) => {
                if name == "sprint" {
                    self.touch.buttons[1] = down && !self.pad_in_menu();
                }
                if let Some(action) = mapping(&name) {
                    // A press behind a screen does nothing but a release always
                    // lands, so nothing stays held when a screen opened in between.
                    if !down || !self.pad_in_menu() || name == "inventory" || name == "chat" {
                        self.pad_action(action, down)?;
                    }
                }
            }
            TouchCommand::Hotbar(slot) => {
                if self.screen == Screen::Playing && self.title.is_none() {
                    self.selected = usize::from(slot.min(8));
                }
            }
            TouchCommand::HotbarStep(forward) => {
                if self.screen == Screen::Playing && self.title.is_none() {
                    self.selected = gamepad::hotbar_step(self.selected, forward);
                }
            }
            TouchCommand::Back => self.pad_back()?,
            TouchCommand::Pointer {
                x,
                y,
                phase,
                button,
            } => self.touch_pointer(event_loop, x, y, phase, button),
            TouchCommand::Scroll(dy) => self.touch_scroll(event_loop, dy),
        }
        Ok(())
    }
    /// The overlay's sneak toggle: sneak while `on`, whatever the Toggle Sneak option.
    /// The option makes Shift a ToggleKeyMapping that flips on each press, so then a
    /// press (and its release) is sent only when the state has to change.
    fn touch_sneak(&mut self, on: bool) -> Result<()> {
        let key = winit::keyboard::KeyCode::ShiftLeft;
        if self.settings.toggle_crouch {
            if self.keys.raw(&key) != on {
                self.mapped_key(key, true, false, key, Source::Pad)?;
                self.mapped_key(key, false, false, key, Source::Pad)?;
            }
            Ok(())
        } else {
            self.mapped_key(key, on, false, key, Source::Pad)
        }
    }
    /// Let go of everything the fingers held (controls turned off, or a screen opened).
    fn touch_release(&mut self) -> Result<()> {
        self.touch.buttons = [false; 2];
        if self.touch.set_stick(0.0, 0.0).is_some() {
            self.pad_action("key.sprint", false)?;
        }
        for action in ["key.attack", "key.use", "key.jump"] {
            self.pad_action(action, false)?;
        }
        Ok(())
    }
    /// A finger over a screen is the mouse: a cursor move, and a press or release.
    fn touch_pointer(
        &mut self,
        event_loop: &ActiveEventLoop,
        x: f32,
        y: f32,
        phase: u8,
        button: u8,
    ) {
        // The overlay owns the touches while playing.
        if !self.pad_in_menu() {
            return;
        }
        let Some(window) = self.window.clone() else {
            return;
        };
        let id = window.id();
        let device_id = DeviceId::dummy();
        let button = if button == 2 {
            MouseButton::Right
        } else {
            MouseButton::Left
        };
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        self.window_event(
            event_loop,
            id,
            WindowEvent::CursorMoved {
                device_id,
                position,
            },
        );
        let state = match phase {
            0 => ElementState::Pressed,
            2 => ElementState::Released,
            _ => return,
        };
        self.window_event(
            event_loop,
            id,
            WindowEvent::MouseInput {
                device_id,
                state,
                button,
            },
        );
    }
    /// A swipe on a list: wheel lines, as a mouse wheel would give.
    fn touch_scroll(&mut self, event_loop: &ActiveEventLoop, dy: f32) {
        if !self.pad_in_menu() {
            return;
        }
        let Some(id) = self.window.as_ref().map(|w| w.id()) else {
            return;
        };
        self.window_event(
            event_loop,
            id,
            WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::LineDelta(0.0, -dy),
                phase: TouchPhase::Moved,
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stick_rests_inside_the_dead_zone() {
        let mut state = TouchState::default();
        assert_eq!(state.set_stick(0.05, 0.05), None);
        assert_eq!(state.stick(), None);
    }
    #[test]
    fn stick_gives_left_and_forward() {
        let mut state = TouchState::default();
        state.set_stick(0.0, 0.5);
        assert_eq!(state.stick(), Some([0.0, 1.0]));
        // Right is negative "left".
        state.set_stick(0.5, 0.0);
        assert_eq!(state.stick(), Some([-1.0, 0.0]));
    }
    #[test]
    fn stick_is_always_whole_keys() {
        let mut state = TouchState::default();
        // A small push past the dead zone is the full key, not a slow walk.
        state.set_stick(0.0, 0.2);
        assert_eq!(state.stick(), Some([0.0, 1.0]));
        // Up and to the right is W+D; a little right of up is still only W.
        state.set_stick(0.5, 0.5);
        assert_eq!(state.stick(), Some([-1.0, 1.0]));
        state.set_stick(0.15, 0.6);
        assert_eq!(state.stick(), Some([0.0, 1.0]));
        state.set_stick(-0.4, -0.4);
        assert_eq!(state.stick(), Some([1.0, -1.0]));
        state.set_stick(0.0, -0.7);
        assert_eq!(state.stick(), Some([0.0, -1.0]));
    }
    #[test]
    fn only_forward_sprints() {
        let mut state = TouchState::default();
        assert_eq!(state.set_stick(0.0, -1.0), None);
        assert_eq!(state.set_stick(1.0, 0.0), None);
        assert_eq!(state.set_stick(0.7, 0.72), Some(true));
    }
    #[test]
    fn sprint_edge_at_the_rim_only() {
        let mut state = TouchState::default();
        assert_eq!(state.set_stick(0.0, 0.9), None);
        assert_eq!(state.set_stick(0.0, 1.0), Some(true));
        assert_eq!(state.set_stick(0.0, 1.0), None);
        assert_eq!(state.set_stick(0.0, 0.5), Some(false));
        assert_eq!(state.set_stick(0.0, 1.0), Some(true));
        assert_eq!(state.set_stick(0.0, 0.0), Some(false));
    }
    #[test]
    fn buttons_are_the_vanilla_mappings() {
        for name in [
            "jump",
            "sneak",
            "sprint",
            "inventory",
            "chat",
            "drop",
            "perspective",
            "attack",
            "use",
        ] {
            let action = mapping(name).expect(name);
            assert!(
                horizon_client::keybinds::KeyBinds::default_of(action).len() > 4,
                "{action} has a default key"
            );
        }
        assert_eq!(mapping("fly"), None);
    }
    #[test]
    fn hotbar_wraps() {
        assert_eq!(gamepad::hotbar_step(8, true), 0);
        assert_eq!(gamepad::hotbar_step(0, false), 8);
    }
}
