//! Native modpacks. Three file kinds, all zips:
//!
//! - `.hnmod`: one native mod (docs/native-mods.md).
//! - `.hnmodpack`: a modpack. It holds `.hnmod` files, at the top or under `mods/`, and `horizon-native-pack.toml`, which names
//!   the pack and lists each mod with its SHA-256.
//! - `.hnmod.zip`: a plain zip of `.hnmod` and `.hnmodpack` files, to import many mods and modpacks in one go.
//!
//! Several modpacks are on at once. The mods of every installed pack together are what the game folder's
//! `horizon-native-mods/` holds, each written **once**: a mod two packs share is one file, and removing a pack removes only the
//! mods no other pack (or loose install) still wants. Which pack owns which mod is kept in `horizon-native-packs.txt` beside it.
//! Nothing here runs a mod: files are checked, copied and left to the launcher's build and trust notice.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Seek},
    path::Path,
};

/// The manifest's file name in a `.hnmodpack`.
pub const MANIFEST: &str = "horizon-native-pack.toml";
/// The manifest formats this build reads.
pub const FORMAT: u32 = 1;
/// The game folder's native mods, and the file recording which pack owns which mod.
pub const MODS_DIR: &str = "horizon-native-mods";
pub const STATE: &str = "horizon-native-packs.txt";
/// The owner recorded for a mod installed on its own (an `.hnmod`, or from a bundle outside any pack).
pub const LOOSE: &str = "-";
/// Bytes per mod and in all, unpacked.
const MAX_MOD: u64 = 64 << 20;
const MAX_PACK: u64 = 512 << 20;
const MODS_PREFIX: &str = "mods/";

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    /// `[a-z0-9_]{1,64}`.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// The Minecraft version it is for, if it names one.
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub mods: Vec<PackMod>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PackMod {
    /// The `.hnmod`'s path in the zip.
    pub file: String,
    pub sha256: String,
}

/// A mod in a pack: its id (the file's stem), its path in the zip and its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub file: String,
    pub size: u64,
}

/// A `.hnmodpack` as listed: its manifest (none for a plain bundle of mods) and its mods.
#[derive(Debug)]
pub struct NativePack {
    pub manifest: Option<Manifest>,
    pub mods: Vec<Entry>,
}

/// `[a-z0-9_]{1,64}`.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| format!("{MANIFEST}: {e}"))?;
        if m.format != FORMAT {
            return Err(format!(
                "{MANIFEST}: format {} is not supported (this build reads {FORMAT})",
                m.format
            ));
        }
        if !valid_id(&m.id) {
            return Err(format!(
                "{MANIFEST}: id {:?} must be 1 to 64 of a-z, 0-9 and _",
                m.id
            ));
        }
        if m.name.trim().is_empty() || m.version.trim().is_empty() {
            return Err(format!("{MANIFEST}: name and version are needed"));
        }
        for (i, pm) in m.mods.iter().enumerate() {
            mod_id(&pm.file)?;
            if pm.sha256.len() != 64 || !pm.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!(
                    "{MANIFEST}: {} needs a 64 digit hex sha256",
                    pm.file
                ));
            }
            if m.mods[..i].iter().any(|o| o.file == pm.file) {
                return Err(format!("{MANIFEST}: {} is listed twice", pm.file));
            }
        }
        Ok(m)
    }
}

/// The id of a `.hnmod` at `path` in a zip: plain, at the top or one `mods/` down, `<id>.hnmod`.
fn mod_id(path: &str) -> Result<String, String> {
    let name = path.strip_prefix(MODS_PREFIX).unwrap_or(path);
    let id = name
        .strip_suffix(".hnmod")
        .ok_or_else(|| format!("{path}: only .hnmod files belong here"))?;
    if name.contains('/') || name.contains('\\') || !valid_id(id) {
        return Err(format!(
            "{path}: a mod's file is <id>.hnmod, id of a-z, 0-9 and _"
        ));
    }
    Ok(id.to_owned())
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Reads an entry, counting the bytes really inflated, checking it is a zip and, if given, its hash.
fn read_entry<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    file: &str,
    sha: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut entry = zip.by_name(file).map_err(|e| format!("{file}: {e}"))?;
    let mut bytes = Vec::new();
    (&mut entry)
        .take(MAX_MOD + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{file}: {e}"))?;
    if bytes.len() as u64 > MAX_MOD {
        return Err(format!("{file} is over {} MiB", MAX_MOD >> 20));
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err(format!("{file}: not a zip, so not a native mod or pack"));
    }
    if let Some(sha) = sha
        && !hex(&bytes).eq_ignore_ascii_case(sha)
    {
        return Err(format!("{file}: sha256 does not match the manifest"));
    }
    Ok(bytes)
}

fn open(path: &Path) -> Result<zip::ZipArchive<horizon_files::File>, String> {
    let file = horizon_files::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    zip::ZipArchive::new(file).map_err(|e| format!("{}: {e}", path.display()))
}

/// A mod ready to install: its id and bytes.
type Checked = (String, Vec<u8>);

impl NativePack {
    /// Lists the `.hnmodpack` at `path`, checking names and sizes (not yet contents).
    pub fn read(path: &Path) -> Result<NativePack, String> {
        Self::read_zip(&mut open(path)?)
    }

    fn read_zip<R: Read + Seek>(zip: &mut zip::ZipArchive<R>) -> Result<NativePack, String> {
        let manifest = match zip.by_name(MANIFEST) {
            Ok(f) => {
                let mut text = String::new();
                f.take(1 << 20)
                    .read_to_string(&mut text)
                    .map_err(|e| format!("{MANIFEST}: {e}"))?;
                Some(Manifest::parse(&text)?)
            }
            Err(_) => None,
        };
        let mut found: Vec<Entry> = Vec::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i).map_err(|e| e.to_string())?;
            let name = entry.name().map_err(|e| e.to_string())?.into_owned();
            if name == MANIFEST || entry.is_dir() {
                continue;
            }
            let id = mod_id(&name)?;
            if entry.size() > MAX_MOD {
                return Err(format!("{name} is over {} MiB", MAX_MOD >> 20));
            }
            total += entry.size();
            if found.iter().any(|e| e.id == id) {
                return Err(format!("{name}: a second file for the mod {id}"));
            }
            found.push(Entry {
                id,
                file: name,
                size: entry.size(),
            });
        }
        if total > MAX_PACK {
            return Err(format!("the pack is over {} MiB", MAX_PACK >> 20));
        }
        if let Some(m) = &manifest {
            for pm in &m.mods {
                if !found.iter().any(|e| e.file == pm.file) {
                    return Err(format!(
                        "{MANIFEST}: {} is listed but not in the zip",
                        pm.file
                    ));
                }
            }
            if let Some(extra) = found
                .iter()
                .find(|e| !m.mods.iter().any(|pm| pm.file == e.file))
            {
                return Err(format!(
                    "{}: in the zip but not listed in {MANIFEST}",
                    extra.file
                ));
            }
        }
        found.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(NativePack {
            manifest,
            mods: found,
        })
    }

    /// Every mod of the pack, checked (a zip, within the size limit, its listed hash).
    fn checked<R: Read + Seek>(
        zip: &mut zip::ZipArchive<R>,
    ) -> Result<(NativePack, Vec<Checked>), String> {
        let pack = Self::read_zip(zip)?;
        let mut out = Vec::new();
        let mut total = 0u64;
        for e in &pack.mods {
            let sha = pack
                .manifest
                .as_ref()
                .and_then(|m| m.mods.iter().find(|pm| pm.file == e.file))
                .map(|pm| pm.sha256.as_str());
            let bytes = read_entry(zip, &e.file, sha)?;
            total += bytes.len() as u64;
            if total > MAX_PACK {
                return Err(format!("the pack is over {} MiB", MAX_PACK >> 20));
            }
            out.push((e.id.clone(), bytes));
        }
        Ok((pack, out))
    }
}

/// Who owns which mod: pack id → mod ids (`LOOSE` for mods installed on their own).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owners(pub BTreeMap<String, Vec<String>>);

impl Owners {
    pub fn parse(text: &str) -> Owners {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let Some((pack, mods)) = line.split_once('\t') else {
                continue;
            };
            let mods: Vec<String> = mods
                .split(',')
                .filter(|m| valid_id(m))
                .map(str::to_owned)
                .collect();
            if pack == LOOSE || valid_id(pack) {
                map.insert(pack.to_owned(), mods);
            }
        }
        Owners(map)
    }

    pub fn serialize(&self) -> String {
        self.0
            .iter()
            .map(|(p, m)| format!("{p}\t{}\n", m.join(",")))
            .collect()
    }

    /// Whether any owner but `except` wants the mod.
    fn wanted(&self, id: &str, except: &str) -> bool {
        self.0
            .iter()
            .any(|(p, m)| p != except && m.iter().any(|x| x == id))
    }

    /// The pack ids installed (not the loose owner).
    pub fn packs(&self) -> Vec<&str> {
        self.0
            .keys()
            .map(String::as_str)
            .filter(|p| *p != LOOSE)
            .collect()
    }
}

/// What an install did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Mods written to `horizon-native-mods/` now.
    pub written: Vec<String>,
    /// Mods already there (from another pack or on their own), so not written again.
    pub shared: Vec<String>,
    /// Shared mods whose file differs from the one already there: the first stays.
    pub conflicts: Vec<String>,
    /// Packs and loose mods installed from a bundle, by name.
    pub packs: Vec<String>,
}

fn load_owners(home: &Path) -> Owners {
    horizon_files::read_to_string(home.join(STATE))
        .map(|t| Owners::parse(&t))
        .unwrap_or_default()
}

fn save_owners(home: &Path, owners: &Owners) -> Result<(), String> {
    horizon_files::write(home.join(STATE), owners.serialize()).map_err(|e| format!("{STATE}: {e}"))
}

/// Writes checked mods for `owner`, each once: a file already in `horizon-native-mods/` is kept.
fn write_mods(
    home: &Path,
    owner: &str,
    mods: Vec<Checked>,
    report: &mut Report,
) -> Result<(), String> {
    let dir = home.join(MODS_DIR);
    horizon_files::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut fresh: Vec<std::path::PathBuf> = Vec::new();
    let mut ids = Vec::new();
    for (id, bytes) in &mods {
        let target = dir.join(format!("{id}.hnmod"));
        if horizon_files::exists(&target) {
            if horizon_files::read(&target)
                .map(|old| old != *bytes)
                .unwrap_or(false)
            {
                report.conflicts.push(id.clone());
            }
            report.shared.push(id.clone());
        } else {
            if let Err(e) = horizon_files::write(&target, bytes) {
                for t in &fresh {
                    let _ = horizon_files::remove_file(t);
                }
                return Err(format!("{}: {e}", target.display()));
            }
            fresh.push(target);
            report.written.push(id.clone());
        }
        ids.push(id.clone());
    }
    let mut owners = load_owners(home);
    let entry = owners.0.entry(owner.to_owned()).or_default();
    for id in ids {
        if !entry.contains(&id) {
            entry.push(id);
        }
    }
    entry.sort();
    save_owners(home, &owners)
}

/// Installs the `.hnmodpack` at `path` into the game folder `home`, on top of the packs already there: every mod is checked
/// first (nothing is written if one fails), mods another pack already installed are not written again.
pub fn install_pack(path: &Path, home: &Path) -> Result<Report, String> {
    install_pack_zip(
        &mut open(path)?,
        home,
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("pack"),
    )
}

fn install_pack_zip<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    home: &Path,
    fallback: &str,
) -> Result<Report, String> {
    let (pack, mods) = NativePack::checked(zip)?;
    let owner = match &pack.manifest {
        Some(m) => m.id.clone(),
        None => {
            let id: String = fallback
                .trim_end_matches(".hnmodpack")
                .to_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .take(64)
                .collect();
            if valid_id(&id) { id } else { "pack".to_owned() }
        }
    };
    let mut report = Report {
        packs: vec![owner.clone()],
        ..Report::default()
    };
    write_mods(home, &owner, mods, &mut report)?;
    Ok(report)
}

/// Installs one `.hnmod` on its own (owner `LOOSE`).
pub fn install_mod(path: &Path, home: &Path) -> Result<Report, String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let id = mod_id(name)?;
    let bytes = horizon_files::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX_MOD || !bytes.starts_with(b"PK\x03\x04") {
        return Err(format!(
            "{name}: not a native mod (a zip under {} MiB)",
            MAX_MOD >> 20
        ));
    }
    let mut report = Report {
        packs: vec![id.clone()],
        ..Report::default()
    };
    write_mods(home, LOOSE, vec![(id, bytes)], &mut report)?;
    Ok(report)
}

fn zip_of(bytes: Vec<u8>) -> Result<zip::ZipArchive<std::io::Cursor<Vec<u8>>>, String> {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())
}

/// Imports a `.hnmod.zip`: a plain zip of `.hnmod` and `.hnmodpack` files (anywhere in it, one folder deep at most). Each pack is
/// installed as a pack, each mod on its own; shared mods are written once. Everything in it is checked before anything is written.
pub fn install_bundle(path: &Path, home: &Path) -> Result<Report, String> {
    let mut outer = open(path)?;
    let mut items: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0u64;
    for i in 0..outer.len() {
        let (name, dir) = {
            let e = outer.by_index_raw(i).map_err(|e| e.to_string())?;
            (
                e.name().map_err(|e| e.to_string())?.into_owned(),
                e.is_dir(),
            )
        };
        if dir {
            continue;
        }
        let base = name.rsplit('/').next().unwrap_or(&name).to_owned();
        if name.contains("..")
            || name.matches('/').count() > 1
            || !(base.ends_with(".hnmod") || base.ends_with(".hnmodpack"))
        {
            return Err(format!(
                "{name}: a bundle holds only .hnmod and .hnmodpack files"
            ));
        }
        let bytes = read_entry(&mut outer, &name, None)?;
        total += bytes.len() as u64;
        if total > MAX_PACK * 2 {
            return Err("the bundle is too big".to_owned());
        }
        items.push((base, bytes));
    }
    // Check every item first, then write.
    enum Item {
        Pack(NativePack, Vec<Checked>, String),
        Mod(Checked),
    }
    let mut checked = Vec::new();
    for (base, bytes) in items {
        if base.ends_with(".hnmodpack") {
            let mut z = zip_of(bytes)?;
            let (pack, mods) = NativePack::checked(&mut z).map_err(|e| format!("{base}: {e}"))?;
            checked.push(Item::Pack(pack, mods, base));
        } else {
            checked.push(Item::Mod((mod_id(&base)?, bytes)));
        }
    }
    let mut report = Report::default();
    for item in checked {
        match item {
            Item::Pack(pack, mods, base) => {
                let owner = pack.manifest.as_ref().map_or_else(
                    || {
                        base.trim_end_matches(".hnmodpack")
                            .to_lowercase()
                            .replace(|c: char| !c.is_ascii_alphanumeric(), "_")
                    },
                    |m| m.id.clone(),
                );
                let owner = if valid_id(&owner) {
                    owner
                } else {
                    "pack".to_owned()
                };
                report.packs.push(owner.clone());
                write_mods(home, &owner, mods, &mut report)?;
            }
            Item::Mod((id, bytes)) => {
                report.packs.push(id.clone());
                write_mods(home, LOOSE, vec![(id, bytes)], &mut report)?;
            }
        }
    }
    Ok(report)
}

/// Switches a pack off: drops its record and deletes the mods nobody else (another pack, or a loose install) still wants.
/// Returns the mods deleted.
pub fn remove_pack(pack_id: &str, home: &Path) -> Result<Vec<String>, String> {
    let mut owners = load_owners(home);
    let Some(mods) = owners.0.remove(pack_id) else {
        return Err(format!("{pack_id}: not an installed pack"));
    };
    let mut deleted = Vec::new();
    for id in mods {
        if !owners.wanted(&id, pack_id) {
            let target = home.join(MODS_DIR).join(format!("{id}.hnmod"));
            if horizon_files::remove_file(&target).is_ok() {
                deleted.push(id);
            }
        }
    }
    save_owners(home, &owners)?;
    Ok(deleted)
}

/// The installed packs and their mods.
pub fn installed(home: &Path) -> Owners {
    load_owners(home)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    fn hnmod(tag: &str) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        z.start_file("manifest.toml", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(tag.as_bytes()).unwrap();
        z.finish().unwrap();
        out.into_inner()
    }

    fn zip_bytes(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        for (n, b) in files {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(b).unwrap();
        }
        z.finish().unwrap();
        out.into_inner()
    }

    fn manifest(id: &str, files: &[(&str, &[u8])]) -> String {
        let mut t = format!("format = 1\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\n");
        for (f, b) in files {
            t += &format!("[[mods]]\nfile = \"{f}\"\nsha256 = \"{}\"\n", hex(b));
        }
        t
    }

    /// A `.hnmodpack` with a manifest listing every file.
    fn modpack(id: &str, mods: &[(&str, &Vec<u8>)]) -> Vec<u8> {
        let listed: Vec<(&str, &[u8])> = mods.iter().map(|(n, b)| (*n, b.as_slice())).collect();
        let mut files = vec![(MANIFEST, manifest(id, &listed).into_bytes())];
        files.extend(mods.iter().map(|(n, b)| (*n, (*b).clone())));
        zip_bytes(&files)
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hnpack-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put(dir: &Path, name: &str, bytes: Vec<u8>) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn a_modpack_installs_each_mod_by_id_and_is_recorded() {
        let d = scratch("one");
        let (zoom, hud) = (hnmod("zoom"), hnmod("hud"));
        let p = put(
            &d,
            "starter.hnmodpack",
            modpack(
                "starter",
                &[("mods/zoom.hnmod", &zoom), ("mods/hud_x.hnmod", &hud)],
            ),
        );
        let listed = NativePack::read(&p).unwrap();
        assert_eq!(
            listed
                .mods
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            ["hud_x", "zoom"]
        );
        let home = d.join("game");
        let r = install_pack(&p, &home).unwrap();
        assert_eq!((r.written.len(), r.shared.len()), (2, 0));
        assert_eq!(
            std::fs::read(home.join(MODS_DIR).join("zoom.hnmod")).unwrap(),
            zoom
        );
        assert_eq!(installed(&home).0["starter"], ["hud_x", "zoom"]);
    }

    #[test]
    fn two_modpacks_at_once_write_a_shared_mod_once() {
        let d = scratch("two");
        let (zoom, hud, map) = (hnmod("zoom"), hnmod("hud"), hnmod("map"));
        let a = put(
            &d,
            "a.hnmodpack",
            modpack("pack_a", &[("zoom.hnmod", &zoom), ("hud_x.hnmod", &hud)]),
        );
        let b = put(
            &d,
            "b.hnmodpack",
            modpack("pack_b", &[("zoom.hnmod", &zoom), ("map.hnmod", &map)]),
        );
        let home = d.join("game");
        let ra = install_pack(&a, &home).unwrap();
        let rb = install_pack(&b, &home).unwrap();
        assert_eq!(ra.written, ["hud_x", "zoom"]);
        assert_eq!(
            (rb.written.as_slice(), rb.shared.as_slice()),
            (&["map".to_owned()][..], &["zoom".to_owned()][..]),
            "zoom is not written again"
        );
        assert!(rb.conflicts.is_empty());
        assert_eq!(
            std::fs::read_dir(home.join(MODS_DIR)).unwrap().count(),
            3,
            "three files for four listed mods"
        );
        assert_eq!(installed(&home).packs(), ["pack_a", "pack_b"]);
    }

    #[test]
    fn removing_a_pack_keeps_the_mods_another_pack_wants() {
        let d = scratch("remove");
        let (zoom, hud, map) = (hnmod("zoom"), hnmod("hud"), hnmod("map"));
        let a = put(
            &d,
            "a.hnmodpack",
            modpack("pack_a", &[("zoom.hnmod", &zoom), ("hud_x.hnmod", &hud)]),
        );
        let b = put(
            &d,
            "b.hnmodpack",
            modpack("pack_b", &[("zoom.hnmod", &zoom), ("map.hnmod", &map)]),
        );
        let home = d.join("game");
        install_pack(&a, &home).unwrap();
        install_pack(&b, &home).unwrap();
        assert_eq!(
            remove_pack("pack_a", &home).unwrap(),
            ["hud_x"],
            "zoom stays for pack_b"
        );
        assert!(
            home.join(MODS_DIR).join("zoom.hnmod").exists()
                && !home.join(MODS_DIR).join("hud_x.hnmod").exists()
        );
        assert_eq!(remove_pack("pack_b", &home).unwrap().len(), 2);
        assert!(remove_pack("pack_b", &home).is_err());
    }

    #[test]
    fn a_mod_installed_on_its_own_survives_removing_a_pack() {
        let d = scratch("loose");
        let zoom = hnmod("zoom");
        let loose = put(&d, "zoom.hnmod", zoom.clone());
        let p = put(
            &d,
            "a.hnmodpack",
            modpack("pack_a", &[("zoom.hnmod", &zoom)]),
        );
        let home = d.join("game");
        install_mod(&loose, &home).unwrap();
        let r = install_pack(&p, &home).unwrap();
        assert_eq!(r.shared, ["zoom"]);
        assert!(remove_pack("pack_a", &home).unwrap().is_empty());
        assert!(home.join(MODS_DIR).join("zoom.hnmod").exists());
    }

    #[test]
    fn a_different_file_for_an_installed_mod_keeps_the_first_and_says_so() {
        let d = scratch("conflict");
        let (v1, v2) = (hnmod("v1"), hnmod("v2"));
        let a = put(&d, "a.hnmodpack", modpack("pack_a", &[("zoom.hnmod", &v1)]));
        let b = put(&d, "b.hnmodpack", modpack("pack_b", &[("zoom.hnmod", &v2)]));
        let home = d.join("game");
        install_pack(&a, &home).unwrap();
        let r = install_pack(&b, &home).unwrap();
        assert_eq!(r.conflicts, ["zoom"]);
        assert_eq!(
            std::fs::read(home.join(MODS_DIR).join("zoom.hnmod")).unwrap(),
            v1,
            "written once: the first stays"
        );
    }

    #[test]
    fn a_hnmod_zip_imports_many_mods_and_modpacks_at_once() {
        let d = scratch("bundle");
        let (zoom, hud, map) = (hnmod("zoom"), hnmod("hud"), hnmod("map"));
        let pack = modpack("pack_a", &[("zoom.hnmod", &zoom), ("hud_x.hnmod", &hud)]);
        let bundle = put(
            &d,
            "everything.hnmod.zip",
            zip_bytes(&[
                ("packs/pack_a.hnmodpack", pack),
                ("zoom.hnmod", zoom.clone()),
                ("map.hnmod", map.clone()),
            ]),
        );
        let home = d.join("game");
        let r = install_bundle(&bundle, &home).unwrap();
        assert_eq!(r.packs, ["pack_a", "zoom", "map"]);
        assert_eq!(
            r.written,
            ["hud_x", "zoom", "map"],
            "zoom came with the pack and is not written again for the loose one"
        );
        assert_eq!(r.shared, ["zoom"]);
        assert_eq!(std::fs::read_dir(home.join(MODS_DIR)).unwrap().count(), 3);
    }

    #[test]
    fn a_wrong_hash_installs_nothing() {
        let d = scratch("hash");
        let (zoom, other) = (hnmod("zoom"), hnmod("other"));
        let bad = manifest(
            "p",
            &[("zoom.hnmod", &zoom), ("other.hnmod", b"not the file")],
        );
        let p = put(
            &d,
            "p.hnmodpack",
            zip_bytes(&[
                (MANIFEST, bad.into_bytes()),
                ("zoom.hnmod", zoom),
                ("other.hnmod", other),
            ]),
        );
        let home = d.join("game");
        let err = install_pack(&p, &home).unwrap_err();
        assert!(err.contains("sha256 does not match"), "{err}");
        assert!(
            !home.join(MODS_DIR).join("zoom.hnmod").exists(),
            "nothing written when one file fails"
        );
    }

    #[test]
    fn paths_that_escape_or_are_not_mods_are_refused() {
        let d = scratch("names");
        for name in [
            "../evil.hnmod",
            "mods/sub/x.hnmod",
            "Zoom.hnmod",
            "readme.txt",
            "mods/a b.hnmod",
        ] {
            let p = put(&d, "bad.hnmodpack", zip_bytes(&[(name, hnmod("a"))]));
            assert!(NativePack::read(&p).is_err(), "{name} should be refused");
        }
        let bundle = put(&d, "b.hnmod.zip", zip_bytes(&[("../x.hnmod", hnmod("a"))]));
        assert!(install_bundle(&bundle, &d.join("game")).is_err());
        let text = put(
            &d,
            "c.hnmod.zip",
            zip_bytes(&[("notes.txt", b"hi".to_vec())]),
        );
        assert!(install_bundle(&text, &d.join("game")).is_err());
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_not_a_mod() {
        let d = scratch("notzip");
        let p = put(
            &d,
            "p.hnmodpack",
            zip_bytes(&[("zoom.hnmod", b"hello".to_vec())]),
        );
        let err = install_pack(&p, &d.join("game")).unwrap_err();
        assert!(err.contains("not a zip"), "{err}");
        let not = put(&d, "zoom.hnmod", b"hello".to_vec());
        assert!(install_mod(&not, &d.join("game")).is_err());
    }

    #[test]
    fn the_manifest_and_the_zip_must_agree() {
        let d = scratch("agree");
        let a = hnmod("a");
        let missing = put(
            &d,
            "a.hnmodpack",
            zip_bytes(&[(MANIFEST, manifest("x", &[("zoom.hnmod", &a)]).into_bytes())]),
        );
        assert!(
            NativePack::read(&missing)
                .unwrap_err()
                .contains("not in the zip")
        );
        let unlisted = put(
            &d,
            "b.hnmodpack",
            zip_bytes(&[
                (MANIFEST, manifest("x", &[]).into_bytes()),
                ("zoom.hnmod", a),
            ]),
        );
        assert!(
            NativePack::read(&unlisted)
                .unwrap_err()
                .contains("not listed")
        );
        assert!(
            Manifest::parse("format = 2\nid = \"x\"\nname = \"X\"\nversion = \"1\"")
                .unwrap_err()
                .contains("format 2")
        );
        assert!(
            Manifest::parse("format = 1\nid = \"Bad Id\"\nname = \"X\"\nversion = \"1\"").is_err()
        );
    }

    #[test]
    fn the_owner_file_round_trips_and_ignores_junk() {
        let o = Owners::parse("pack_a\tzoom,hud_x\n-\tmap\nBad Pack\tzoom\nnonsense\n");
        assert_eq!(o.packs(), ["pack_a"]);
        assert_eq!(o.0["-"], ["map"]);
        assert_eq!(Owners::parse(&o.serialize()), o);
    }
}
