//! Resource file reads that work natively and in the browser.
//!
//! Natively this crate is `std::fs` itself: the functions and types are
//! re-exported, so code reading through it behaves exactly as before.
//!
//! On `wasm32-unknown-unknown` there is no filesystem (`std::fs` fails every
//! call). There the same names read files that the browser shell mounted in
//! memory with [`mount`] or [`mount_lazy`], from the player's verified resource
//! package. Those files are read-only. [`write`], [`remove_file`] and
//! [`rename`] change the in-memory tree (settings, the server list), and
//! [`set_change_hook`] lets the page keep such files in the browser's storage.
//! Directories are the parents of files.
//!
//! Use [`exists`], [`is_dir`] and [`is_file`] in place of `Path::exists`,
//! `Path::is_dir` and `Path::is_file`, which always ask the real filesystem.

use std::path::Path;

// Everything of std::fs, so code reading through this crate is unchanged natively;
// the functions below shadow the glob's names (`exists`).
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub use std::fs::*;

// Natively only its tests use it; the browser build exports it.
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
#[cfg_attr(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]
mod memory;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub use memory::{
    DirEntry, File, FileType, Metadata, OpenOptions, Permissions, ReadDir, Source, TryLockError,
    canonicalize, copy, create_dir, create_dir_all, hard_link, link_file, metadata, mount,
    mount_lazy, read, read_dir, read_link, read_to_string, remove_dir, remove_dir_all, remove_file,
    rename, set_change_hook, symlink_metadata, try_exists, write,
};

/// `Path::try_exists`, under the name the browser build exports it by.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn try_exists(path: impl AsRef<Path>) -> std::io::Result<bool> {
    path.as_ref().try_exists()
}

/// `Path::exists`, through the mounted files in the browser.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn exists(path: impl AsRef<Path>) -> bool {
    path.as_ref().exists()
}

/// `Path::is_dir`, through the mounted files in the browser.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_dir()
}

/// `Path::is_file`, through the mounted files in the browser.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn is_file(path: impl AsRef<Path>) -> bool {
    path.as_ref().is_file()
}

/// `Path::exists`, through the mounted files in the browser.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn exists(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok()
}

/// `Path::is_dir`, through the mounted files in the browser.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_dir())
}

/// `Path::is_file`, through the mounted files in the browser.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn is_file(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|m| m.is_file())
}

/// `std::env::current_dir`, which fails in the browser: there the game's
/// folder is `/horizon` in the in-memory tree.
pub fn current_dir() -> std::io::Result<std::path::PathBuf> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        std::env::current_dir()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        Ok(std::path::PathBuf::from("/horizon"))
    }
}

/// `std::env::temp_dir`, which panics in the browser: there `/tmp` in the
/// in-memory tree.
pub fn temp_dir() -> std::path::PathBuf {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        std::env::temp_dir()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        std::path::PathBuf::from("/tmp")
    }
}

/// How a page lets the player add files to a folder (its "Open Pack Folder"):
/// the hook is told the folder.
pub type UploadHook = fn(&Path);

static UPLOAD_HOOK: std::sync::OnceLock<UploadHook> = std::sync::OnceLock::new();
static UPLOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The page registers its file picker.
pub fn set_upload_hook(hook: UploadHook) {
    let _ = UPLOAD_HOOK.set(hook);
}

/// Ask the player to add files to `folder`, if the page can: true when it
/// asked, false when the folder is for the system's file manager to open.
pub fn request_upload(folder: &Path) -> bool {
    match UPLOAD_HOOK.get() {
        Some(hook) => {
            hook(folder);
            true
        }
        None => false,
    }
}

/// A file was added through the page's picker (see [`take_uploaded`]).
pub fn note_uploaded() {
    UPLOADED.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether files were added since the last call, so lists of them reload.
pub fn take_uploaded() -> bool {
    UPLOADED.swap(false, std::sync::atomic::Ordering::Relaxed)
}
