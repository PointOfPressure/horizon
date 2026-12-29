//! The hooks the native `main` installs before the game starts, for the page, which has no `main`.
//!
//! The game's definitions keep their names as static strings, which the mod vocabulary leaves to
//! the platform to store. Without this, data such as 26.4's sulfur cube archetypes is refused and
//! no world opens. A page loads no code mods, so there are no resources to hand across.
use mod_api::wire::{self, WireError};
use std::{collections::HashSet, sync::Mutex};

/// Far above what vanilla's definitions name; bounds what a data pack can make the page keep.
const MAX_STRINGS: usize = 65_536;
const MAX_BYTES: usize = 1_024;

fn intern(value: &str) -> Result<&'static str, WireError> {
    static STRINGS: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    if value.len() > MAX_BYTES {
        return Err(WireError::Invalid("static string too long"));
    }
    let mut guard = STRINGS.lock().unwrap_or_else(|e| e.into_inner());
    let strings = guard.get_or_insert_with(HashSet::new);
    if let Some(&kept) = strings.get(value) {
        return Ok(kept);
    }
    if strings.len() >= MAX_STRINGS {
        return Err(WireError::Invalid("too many static strings"));
    }
    let kept: &'static str = Box::leak(value.to_owned().into_boxed_str());
    strings.insert(kept);
    Ok(kept)
}

// Horizon's menu look, as the native game gets it from `horizon-game`, which a
// page can't link (it hosts native mods).
#[path = "../../horizon-game/src/look.rs"]
mod look;

/// The parts of `horizon-official` that run in a page: its other parts need
/// threads, sockets or a desktop, and linking it would link the native game.
/// Before the game starts, which seals the lists.
fn register_horizon_parts() {
    use horizon_platform::{hooks, mod_links, pages, settings};
    // The outside links of the Mods screen's built-in entries.
    static LINKS: [mod_links::Links; 2] = [
        mod_links::Links {
            id: "minecraft",
            license: None,
            homepage: Some(horizon_addresses::MINECRAFT_WEBSITE),
            issues: Some(horizon_addresses::MINECRAFT_ISSUES),
        },
        mod_links::Links {
            id: "horizon",
            license: Some(horizon_addresses::LICENSE),
            homepage: Some(horizon_addresses::WEBSITE),
            issues: Some(horizon_addresses::ISSUES),
        },
    ];
    // The player's own name over their head in third person (docs/extras.md).
    let name_tag = [
        hooks::register(&horizon_name_tag::HOOKS),
        settings::register(&horizon_name_tag::SETTING),
        pages::register(&horizon_name_tag::SECTION),
    ];
    for result in name_tag
        .into_iter()
        .chain(LINKS.iter().map(mod_links::register))
    {
        if let Err(e) = result {
            log::warn!("Horizon: an in-game part did not register: {e}");
        }
    }
}

/// Installs the hooks; calling it again does nothing.
pub(crate) fn install() {
    horizon_client_render::audio::set_stream_fetch(|path| {
        crate::page::want_sound(path).unwrap_or(true)
    });
    horizon_client::clipboard::set_page_clipboard(horizon_client::clipboard::PageClipboard {
        read: || crate::page::clipboard_read().ok().flatten(),
        write: |text| {
            let _ = crate::page::clipboard_write(text);
        },
    });
    let _ = wire::install_resource_access(wire::ResourceAccess {
        intern,
        store: |_| Err(WireError::Invalid("no resource context")),
        load: |_, _| Err(WireError::Invalid("no resource context")),
        refused: |_| {},
    });
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        look::give_menus();
        register_horizon_parts();
    });
}
