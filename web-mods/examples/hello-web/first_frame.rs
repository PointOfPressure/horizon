// The first tick: one line in the log (the browser's console on the web).
fn hello_web_first_frame(game: &mut crate::game::Game<'_>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SAID: AtomicBool = AtomicBool::new(false);
    let _ = game;
    if !SAID.swap(true, Ordering::Relaxed) {
        log::info!("hello_web: native mod running in the game");
    }
}
