//! The page's touch overlay (`web/touch.js`) talks to the game through these.
//!
//! Each export queues a command; the game takes them in its next frame
//! (`game_app`), so an export never touches the game from outside its event
//! loop. `touch_context` and `debug_state` read what the game last reported.
use horizon_client::game::touch::{TouchCommand, TouchStatus};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
thread_local! {
    static QUEUE: RefCell<Vec<TouchCommand>> = const { RefCell::new(Vec::new()) };
    static STATUS: RefCell<TouchStatus> = const { RefCell::new(TouchStatus { context: 3, debug: String::new(), hotbar: [0.0; 4] }) };
}
/// The commands waiting for the game.
pub(crate) fn take() -> Vec<TouchCommand> {
    QUEUE.with(|queue| std::mem::take(&mut *queue.borrow_mut()))
}
/// What the game reports after a frame.
pub(crate) fn report(status: TouchStatus) {
    STATUS.with(|cell| *cell.borrow_mut() = status);
}
fn push(command: TouchCommand) {
    QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        // A joystick sends many a frame: only the latest stick matters.
        if matches!(command, TouchCommand::Move(..))
            && let Some(last) = queue.last_mut()
            && matches!(last, TouchCommand::Move(..))
        {
            *last = command;
            return;
        }
        // The queue is drained every frame; a page that floods it while the game
        // loads is not allowed to grow it without end.
        if queue.len() < 4096 {
            queue.push(command);
        }
    });
}
/// Touch controls on or off, and their size in percent. Call it before
/// `run_game` for the boot value, and any time after for a live change.
#[wasm_bindgen]
pub fn set_touch(enabled: bool, scale: f32) {
    push(TouchCommand::Set {
        enabled,
        scale: scale.clamp(50.0, 150.0),
    });
}
/// The joystick: `x` right and `y` up, each -1..1 of its radius; `|v| >= 0.95` sprints.
#[wasm_bindgen]
pub fn touch_move(x: f32, y: f32) {
    if x.is_finite() && y.is_finite() {
        push(TouchCommand::Move(x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0)));
    }
}
/// A drag that turns the view, in CSS pixels (x right, y down).
#[wasm_bindgen]
pub fn touch_look(dx: f32, dy: f32) {
    if dx.is_finite() && dy.is_finite() {
        push(TouchCommand::Look(
            dx.clamp(-500.0, 500.0),
            dy.clamp(-500.0, 500.0),
        ));
    }
}
/// A button by name (`jump sneak sprint inventory chat drop perspective`), down or up.
#[wasm_bindgen]
pub fn touch_button(name: &str, down: bool) {
    push(TouchCommand::Button(name.to_owned(), down));
}
/// Use / place (the right mouse button) down or up.
#[wasm_bindgen]
pub fn touch_use(down: bool) {
    push(TouchCommand::Button("use".to_owned(), down));
}
/// Attack / mine (the left mouse button) down or up.
#[wasm_bindgen]
pub fn touch_attack(down: bool) {
    push(TouchCommand::Button("attack".to_owned(), down));
}
/// Select hotbar slot `slot` (0 to 8).
#[wasm_bindgen]
pub fn touch_hotbar(slot: u8) {
    push(TouchCommand::Hotbar(slot));
}
/// Select the next or previous hotbar slot.
#[wasm_bindgen]
pub fn touch_hotbar_step(forward: bool) {
    push(TouchCommand::HotbarStep(forward));
}
/// Back: what Escape does.
#[wasm_bindgen]
pub fn touch_back() {
    push(TouchCommand::Back);
}
/// A finger over a menu at canvas pixel (`x`, `y`): `phase` 0 down,
/// 1 move, 2 up; `button` 0 left click, 2 right click.
#[wasm_bindgen]
pub fn touch_pointer(x: f32, y: f32, phase: u8, button: u8) {
    if x.is_finite() && y.is_finite() {
        push(TouchCommand::Pointer {
            x,
            y,
            phase,
            button,
        });
    }
}
/// A swipe on a menu's list, in CSS pixels (positive scrolls down).
#[wasm_bindgen]
pub fn touch_scroll(dy: f32) {
    if dy.is_finite() {
        push(TouchCommand::Scroll(dy));
    }
}
/// What the overlay should show: 0 playing, 1 a screen is open, 2 a screen takes
/// typed text, 3 the title screen or loading.
#[wasm_bindgen]
pub fn touch_context() -> u8 {
    STATUS.with(|cell| cell.borrow().context)
}
/// The player and the game's input state as JSON, for the page's tests.
#[wasm_bindgen]
pub fn debug_state() -> String {
    STATUS.with(|cell| cell.borrow().debug.clone())
}
/// The game's hotbar in canvas pixels (multiply CSS pixels by `canvas.width / clientWidth`): `[left, top, width, height]`, so
/// the overlay's strip lies over it.
#[wasm_bindgen]
pub fn touch_hotbar_rect() -> Vec<f32> {
    STATUS.with(|cell| cell.borrow().hotbar.to_vec())
}
