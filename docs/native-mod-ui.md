# Keybinds, screens and GUI for native mods

What a native mod can use to put something on the screen or on a key. Each name below is a hook point or helper in
`crates/horizon-client/src/game/native_hooks.rs`, documented by its `API N` paragraph in [native-mods.md](native-mods.md).

## Keybinds

| To... | Use |
|---|---|
| Add a key to Controls | list it in the mod's `native_mods` entry (`keys`: id, label, default key). The player rebinds it there; it is stored as `key.<mod id>.<name>`. |
| Know which key the player chose | `native_mod_key(mod_id, name, default)`; its label: `native_mod_key_label` (API 400) |
| React when a key goes down or up | the `native_key` hook (every key, with its name and `pressed`), or `native_input_key` for the full window event (API 121) |
| Take a click or key away from the game | the cancellable `native_interaction_key` (attack, use, pick block, API 138), `native_screen_key_pressed_pre` (API 104) |
| Ask whether a key is held now | `native_key_held(key)`, `native_modifiers()` (API 400); vanilla mappings: `native_mapping(name)` |
| Show a key's name | `native_key_label(key)` (API 400) |

A mod that grabs a key should say which one in its README, and should use a key nothing else uses by default.

## Screens

- `native_mod_screen_open` / `native_mod_screen_close` (API 111) give a mod a screen of its own, with the screen render, mouse
  and key hooks (API 78, 80, 93, 104, 123) so it can draw and handle input.
- `native_screen_render_post` (API 78) draws over any open screen; `native_screen_opening`, `native_screen_init_post` and
  `native_screen_closing` (API 365 to 367) watch screens come and go.
- A mod screen's buttons, tooltips and item icons: API 20 (`native_screen_click`, `native_screen_tooltip`, `native_menu_button`).

## Drawing

All of these draw into the frame's HUD batch and use GUI pixels:

| Helper | Draws |
|---|---|
| `native_fill(batch, rect, argb)` | a rectangle |
| `native_text(batch, text, at, rgb, shadow)`, `native_text_scaled(.., scale, ..)` (API 400), `native_text_width(text)` | text |
| `native_sprite(batch, name, src, dst)` | part of a sprite (a mod's own image: `native_mod_image`, API 355) |
| `native_nine_slice(batch, sprite, rect, argb)` (API 400) | a panel or icon the way its sprite is meant to stretch |
| `native_button(batch, rect, label, active, hovered)` (API 400) | the vanilla button, so a mod screen matches the game |
| `native_item`, `native_item_stack` (API 313), `native_item_stack_count` (API 400) | an item, a stack with its decorations, a stack with your own count text |
| `native_cursor()` | the cursor in GUI pixels |
| `native_toast(title, message, title_rgb)` (API 401) | a toast notification, top right |
| HUD layers: `native_gui_layer_pre`, `native_gui_layer_post` (API 139) | draw around vanilla's own HUD layers |
| Tooltips: `native_tooltip` (API 12), `native_tooltip_component` + `_draw` (API 68), `native_tooltip_color` (API 368) | lines, a drawn component, box colours |

Keep the work in a frame small: build your layout from numbers computed in a pure function you can test, then call the
helpers. Read [porting-mods-with-ai.md](porting-mods-with-ai.md) for the whole workflow.
