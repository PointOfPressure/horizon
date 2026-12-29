//! `horizon-prepare web-pack`: the prepared resources as one `.hwp` package
//! for the browser client (`horizon-web-pack`).
//!
//! The package is private: it holds resources derived from the player's own
//! Minecraft. It never takes jars or class files, nor the exporters' class
//! folders, logs or local caches.
use crate::{pyjson::Value, read_json, Log};
use std::path::{Path, PathBuf};

/// The tool's version, as `main.rs` reports it.
const VERSION: &str = match option_env!("HORIZON_VERSION") {
    Some(version) if !version.is_empty() => version,
    _ => env!("CARGO_PKG_VERSION"),
};
/// Top-level folders of the prepared resources that hold compiled code.
const CODE_FOLDERS: [&str; 2] = ["classes", "client-classes"];
/// File names that are local state, not resources.
const LOCAL_FILES: [&str; 2] = ["horizon-sprites.cache", ".DS_Store"];
/// Extensions of files that are never packaged: code, logs and temporaries.
const SKIPPED_EXTENSIONS: [&str; 4] = ["class", "jar", "log", "tmp"];

/// What `web_pack` packages and where it writes.
pub struct WebPack<'a> {
    /// The checkout or release folder with research-lock.json.
    pub root: &'a Path,
    /// The prepared resources (default `<root>/.local/horizon-client/<version>`).
    pub resources: Option<&'a Path>,
    /// The package (default `<root>/.local/private-web/horizon-<version>.hwp`).
    pub out: Option<&'a Path>,
    /// Only paths equal to or under these (`assets/minecraft/textures`); all when empty.
    pub include: &'a [String],
    /// Never paths equal to or under these (`assets/minecraft/sounds`).
    pub exclude: &'a [String],
}

/// Whether `relative` is `prefix` or under it, by whole segments.
fn under(relative: &str, prefix: &str) -> bool {
    let prefix = prefix.trim_end_matches('/');
    relative == prefix || relative.starts_with(&format!("{prefix}/"))
}

/// Whether `relative` (`/`-separated) is a resource to package.
fn packaged(relative: &str, include: &[String], exclude: &[String]) -> bool {
    let mut segments = relative.split('/');
    let first = segments.next().unwrap_or_default();
    let name = relative.rsplit('/').next().unwrap_or_default();
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if CODE_FOLDERS.contains(&first)
        || LOCAL_FILES.contains(&name)
        || SKIPPED_EXTENSIONS.contains(&extension.as_str())
        || name.starts_with('.')
    {
        return false;
    }
    (include.is_empty() || include.iter().any(|prefix| under(relative, prefix)))
        && !exclude.iter().any(|prefix| under(relative, prefix))
}

/// Every file under `dir`, as (path relative to `base` with `/`, file path), sorted.
fn files(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_symlink() {
            // A link could lead out of the resources; the preparation makes none.
            continue;
        }
        if kind.is_dir() {
            files(base, &path, out)?;
            continue;
        }
        let relative = path
            .strip_prefix(base)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        out.push((relative, path));
    }
    Ok(())
}

fn field(json: &Value, key: &str, file: &Path) -> Result<String, String> {
    json.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "{} has no {key}: prepare the resources first",
                file.display()
            )
        })
}

/// Write the package; returns its path.
pub fn web_pack(options: &WebPack, log: Log) -> Result<PathBuf, String> {
    let root = std::path::absolute(options.root)
        .map_err(|e| format!("{}: {e}", options.root.display()))?;
    let lock = crate::artifacts::Lock::read(&root)?;
    if lock.version != horizon_core::VANILLA_VERSION {
        return Err(format!(
            "research-lock.json pins {}, this Horizon implements {}",
            lock.version,
            horizon_core::VANILLA_VERSION
        ));
    }
    let resources = match options.resources {
        Some(dir) => dir.to_path_buf(),
        None => root.join(".local/horizon-client").join(&lock.version),
    };
    let manifest_path = resources.join("horizon-resources.json");
    let prepared = read_json(&manifest_path)
        .map_err(|e| format!("{e}: prepare the resources first (horizon-prepare --prepare)"))?;
    let minecraft = field(&prepared, "minecraft", &manifest_path)?;
    if minecraft != lock.version {
        return Err(format!(
            "{} holds {minecraft} resources, not {}",
            resources.display(),
            lock.version
        ));
    }
    let header = horizon_web_pack::Header {
        game_version: lock.version.clone(),
        protocol: horizon_core::version::PROTOCOL_VERSION,
        source: horizon_web_pack::Source {
            client_sha256: field(&prepared, "client_sha256", &manifest_path)?,
            server_sha256: field(&prepared, "server_sha256", &manifest_path)?,
        },
        generator: format!("horizon-prepare {VERSION}"),
    };
    let mut all = Vec::new();
    files(&resources, &resources, &mut all)?;
    let chosen: Vec<_> = all
        .into_iter()
        .filter(|(relative, _)| packaged(relative, options.include, options.exclude))
        .collect();
    if chosen.is_empty() {
        return Err(format!(
            "no files to package under {} (check --include)",
            resources.display()
        ));
    }
    let out = match options.out {
        Some(path) => path.to_path_buf(),
        None => root
            .join(".local/private-web")
            .join(format!("horizon-{}.hwp", lock.version)),
    };
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    log(&format!(
        "Packaging {} files from {} (private: never publish the package)",
        chosen.len(),
        resources.display()
    ));
    // Written beside the target and renamed, so a failed run leaves no partial package.
    let temporary = out.with_extension(format!("hwp.{}.tmp", std::process::id()));
    let result = std::fs::File::create(&temporary)
        .map_err(|e| format!("{}: {e}", temporary.display()))
        .and_then(|file| {
            horizon_web_pack::write(std::io::BufWriter::new(file), &header, &chosen)
                .map_err(|e| e.to_string())
        });
    let summary = match result {
        Ok(summary) => summary,
        Err(e) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(e);
        }
    };
    std::fs::rename(&temporary, &out).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("{}: {e}", out.display())
    })?;
    log(&format!(
        "Wrote {} ({} entries, {:.1} MB)",
        out.display(),
        summary.entries,
        summary.package_bytes as f64 / 1e6
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::packaged;

    #[test]
    fn code_logs_and_caches_are_never_packaged() {
        let none: &[String] = &[];
        for kept in [
            "assets/minecraft/textures/gui/title/background/panorama_0.png",
            "items.json",
            "assets/minecraft/font/unifont.zip",
        ] {
            assert!(packaged(kept, none, none), "{kept}");
        }
        for skipped in [
            "classes/net/minecraft/A.class",
            "client-classes/x.json",
            "export.log",
            "horizon-sprites.cache",
            "a/b/server.JAR",
            "x/.DS_Store",
            "assets/minecraft/x.png.123.tmp",
        ] {
            assert!(!packaged(skipped, none, none), "{skipped}");
        }
    }

    #[test]
    fn include_and_exclude_prefixes_match_whole_segments() {
        let include = [
            "assets/minecraft/font".to_string(),
            "pack.mcmeta/".to_string(),
        ];
        assert!(packaged(
            "assets/minecraft/font/default.json",
            &include,
            &[]
        ));
        assert!(packaged("pack.mcmeta", &include, &[]));
        assert!(!packaged("assets/minecraft/fonts/x.json", &include, &[]));
        assert!(!packaged("assets/minecraft/textures/a.png", &include, &[]));
        let exclude = ["assets/minecraft/sounds".to_string()];
        assert!(!packaged("assets/minecraft/sounds/a.ogg", &[], &exclude));
        assert!(packaged("assets/minecraft/sounds.json", &[], &exclude));
        assert!(!packaged(
            "assets/minecraft/font/x.json",
            &include,
            &["assets".to_string()]
        ));
    }
}
