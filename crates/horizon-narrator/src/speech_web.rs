//! The narrator's voice in the browser: the page's `speechSynthesis`
//! (`SpeechSynthesis.speak` with a `SpeechSynthesisUtterance`).
//!
//! The desktop backends open on a thread of their own so speaking never blocks
//! a frame. A wasm page has one thread and `speak` only queues the utterance,
//! so this calls it straight from the game's. The handle holds nothing: the
//! browser object is looked up on each call, which also keeps it `Send`.
//!
//! Browsers speak only after the page has had a click or key press. The
//! launcher's Play button is one, so the first screen's narration is heard; a
//! page opened straight into the game is silent until the first input.
use web_sys::{SpeechSynthesis, SpeechSynthesisUtterance};

/// The game's handle on the browser's speech.
pub(crate) struct Thread {
    silent: bool,
}

fn synthesis() -> Option<SpeechSynthesis> {
    web_sys::window()?.speech_synthesis().ok()
}

impl Thread {
    /// `silent` is `HORIZON_NO_AUDIO`: the narrator is active but says nothing.
    pub(crate) fn spawn(silent: bool) -> Thread {
        Thread { silent }
    }
}

impl super::Sink for Thread {
    fn say(&mut self, message: &str, interrupt: bool, volume: f32) {
        if self.silent {
            return;
        }
        let Some(speech) = synthesis() else {
            return;
        };
        if interrupt {
            speech.cancel();
        }
        let Ok(utterance) = SpeechSynthesisUtterance::new_with_text(message) else {
            return;
        };
        utterance.set_volume(volume.clamp(0.0, 1.0));
        speech.speak(&utterance);
    }
    fn clear(&mut self) {
        if let Some(speech) = synthesis() {
            speech.cancel();
        }
    }
    fn active(&mut self) -> bool {
        self.silent || synthesis().is_some()
    }
}
