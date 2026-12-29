//! The browser port's client helpers for native mods: keybind readers, GUI drawing helpers and mod
//! toasts (APIs 400 and 401). Interface sounds are in `native_ui_sounds.rs`.
use super::*;
use horizon_client::{keybinds, text::Text};

/// The modifier keys held (`native_modifiers`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl Game<'_> {
    /// Whether a key or mouse button is down now: `key` is a key name as Controls stores it (`key.keyboard.left.shift`,
    /// `key.keyboard.z`, `key.mouse.left`). The modifier keys read the live modifier state, so they are right in a menu too.
    /// API 400.
    #[allow(dead_code)]
    pub(super) fn native_key_held(&mut self, key: &str) -> bool {
        match key {
            "key.keyboard.left.shift" | "key.keyboard.right.shift" => self.has_shift_down(),
            "key.keyboard.left.control" | "key.keyboard.right.control" => self.has_control_down(),
            "key.keyboard.left.alt" | "key.keyboard.right.alt" => self.modifiers.alt_key(),
            "key.keyboard.left.win" | "key.keyboard.right.win" => self.modifiers.super_key(),
            "key.mouse.left" => self.mouse_held()[0] || self.left,
            "key.mouse.right" => self.mouse_held()[1] || self.right,
            _ => keybinds::key_code(key).is_some_and(|code| self.keys.raw(&code)),
        }
    }
    /// A key's name as Controls shows it (`Left Shift`, `Z`, `Left Button`), translated. API 400.
    #[allow(dead_code)]
    pub(super) fn native_key_label(&self, key: &str) -> String {
        keybinds::display_name(key).plain()
    }
    /// The modifier keys held now. API 400.
    #[allow(dead_code)]
    pub(super) fn native_modifiers(&self) -> NativeModifiers {
        NativeModifiers {
            shift: self.has_shift_down(),
            control: self.has_control_down(),
            alt: self.modifiers.alt_key(),
            super_key: self.modifiers.super_key(),
        }
    }
    /// The label of the key the player chose for a mod's key `name` (else `default`), as Controls shows it. API 400.
    #[allow(dead_code)]
    pub(super) fn native_mod_key_label(&self, mod_id: &str, name: &str, default: &str) -> String {
        let (key, _) = self.settings.mods.binding(mod_id, name, (default, 0));
        self.native_key_label(&key)
    }
    /// A GUI sprite drawn as its `gui.scaling` says over `rect` (`x, y, w, h`): a nine-sliced panel, a stretched icon.
    /// `sprite` is a path under `gui/sprites/` (`widget/button`, `container/bundle/slot_background`) or a mod's own atlas
    /// slot (`horizon/...`); `argb` tints it (`0xFFFFFFFF` is none). False when the sprite is unknown. API 400.
    #[allow(dead_code)]
    pub(super) fn native_nine_slice(
        &self,
        batch: &mut HudBatch,
        sprite: &str,
        rect: [f32; 4],
        argb: u32,
    ) -> bool {
        let name = if sprite.starts_with("horizon/") || sprite.starts_with("gui/sprites/") {
            sprite.to_owned()
        } else {
            "gui/sprites/".to_owned() + sprite
        };
        if !self.gui.atlas.sprites.contains_key(&name) {
            return false;
        }
        let [a, r, g, b] = argb.to_be_bytes();
        horizon_client::ui::nine_slice(
            batch,
            &self.gui.atlas,
            &name,
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            rgba(r, g, b, a),
        );
        true
    }
    /// A vanilla button over `rect` with `label` centred: its disabled, normal or highlighted sprite and label colour, the
    /// way the game's own screens draw one, so a mod's screen matches. The mod decides `hovered` (it knows the cursor,
    /// `native_cursor`) and `active`. API 400.
    #[allow(dead_code)]
    pub(super) fn native_button(
        &self,
        batch: &mut HudBatch,
        rect: [f32; 4],
        label: &str,
        active: bool,
        hovered: bool,
    ) {
        horizon_client::ui::button(
            batch,
            &self.gui.atlas,
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            &Text::literal(label),
            active,
            hovered,
        );
    }
    /// Draw a stack and its decorations with `count_text` in place of its count (empty hides it), at `at`, 16 GUI pixels
    /// square. `native_item_stack` is this without a count. False for an unknown or empty stack. API 400.
    #[allow(dead_code)]
    pub(super) fn native_item_stack_count(
        &self,
        batch: &mut HudBatch,
        stack: &ItemStack,
        at: [f32; 2],
        count_text: &str,
    ) -> bool {
        if &*stack.item == "minecraft:air"
            || stack.count == 0
            || self.res.items().get(&stack.item).is_none()
        {
            return false;
        }
        self.draw_item_model(batch, stack, at[0], at[1]);
        self.draw_item_decorations(batch, stack, at[0], at[1], Some(count_text.to_owned()));
        true
    }
}
