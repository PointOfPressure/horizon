//! Client helpers for mods that add interface sounds: a sound with no
//! position, the selected hotbar slot and the local player's name. API 403.
use super::Game;

impl Game<'_> {
    /// Plays sound event `sound` (`minecraft:ui.button.click`, or a mod's
    /// own from its `assets/<id>/sounds.json`) as the interface does
    /// (`SimpleSoundInstance.forUI`): relative to the listener, with no
    /// distance, on this client only. `volume` and `pitch` are clamped to
    /// 0..=1 and 0.5..=2 as vanilla clamps them. Nothing plays on a server.
    /// API 403.
    pub(super) fn native_play_ui_sound(&mut self, sound: &str, volume: f32, pitch: f32) {
        if !self.native_window() || !volume.is_finite() || !pitch.is_finite() {
            return;
        }
        self.audio
            .play(sound, None, volume.clamp(0.0, 1.0), pitch.clamp(0.5, 2.0));
    }
    /// The window player's selected hotbar slot, 0 to 8
    /// (`Inventory.getSelectedSlot`); None with no player in a world, and on
    /// a server (which has no player of its own). API 403.
    pub(super) fn native_selected_slot(&self) -> Option<usize> {
        (self.native_window() && self.player.is_some()).then_some(self.selected)
    }
    /// This client's player name: the signed-in account's, else the
    /// offline one. API 403.
    pub(super) fn native_local_player_name(&self) -> String {
        horizon_client::auth::current()
            .map_or_else(|| self.options.player_name(), |a| a.name.clone())
    }
}
