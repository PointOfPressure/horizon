//! `.hwp` version 1: the browser client's resource package.
//!
//! An `.hwp` file holds a player's own prepared Horizon resources
//! (`horizon-prepare`'s output, derived from their Minecraft installation) so
//! the browser client can read them without a filesystem. It is private: it
//! carries Mojang-derived assets and must never be published. Jars and class
//! files are never allowed in it.
//!
//! Layout (integers little-endian):
//!
//! ```text
//! 0      8 bytes   MAGIC
//! 8      u32       format version (1)
//! 12     u32       manifest length M
//! 16     M bytes   manifest, UTF-8 JSON (`Manifest`)
//! 16+M   ...       entry bytes, in index order, back to back
//! end-32 32 bytes  SHA-256 of every byte before it
//! ```
//!
//! The index is sorted by path, byte-wise and without duplicates, and entry
//! offsets are contiguous from 0, so one set of files always gives the same
//! package. Every entry carries its own SHA-256, checked when it is read.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;

/// The first eight bytes, PNG-style: a text-mode transfer or truncation to
/// seven bits changes them.
pub const MAGIC: [u8; 8] = *b"HWPK\r\n\x1a\n";
pub const VERSION: u32 = 1;
/// `Manifest::format`.
pub const FORMAT: &str = "horizon-web-pack";

const HEADER: usize = 16;
const TRAILER: usize = 32;
/// The manifest's largest size.
pub const MAX_MANIFEST: usize = 64 << 20;
/// The most entries a package may have.
pub const MAX_ENTRIES: usize = 200_000;
/// The longest entry path, in bytes.
pub const MAX_PATH: usize = 512;
/// The largest entry.
pub const MAX_ENTRY: u64 = 512 << 20;
/// The largest sum of entry sizes.
pub const MAX_TOTAL: u64 = 4 << 30;
/// Extensions a package must never hold: Mojang's code stays out of it.
const FORBIDDEN_EXTENSIONS: [&str; 2] = [".class", ".jar"];

/// Why a package was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn error(message: impl Into<String>) -> Error {
    Error(message.into())
}

/// The game files the resources were prepared from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Source {
    /// SHA-256 of the client jar (`horizon-resources.json`'s `client_sha256`).
    pub client_sha256: String,
    /// SHA-256 of the server jar the exporters ran on.
    pub server_sha256: String,
}

/// How an entry's bytes are stored. Version 1 stores them as they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    Stored,
}

/// One file of the package.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Relative to the resource folder, `/`-separated (`assets/minecraft/...`).
    pub path: String,
    /// From the start of the entry bytes.
    pub offset: u64,
    pub length: u64,
    pub codec: Codec,
    /// Lowercase hex SHA-256 of the entry's bytes.
    pub sha256: String,
}

/// What a package says about itself.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// `FORMAT`.
    pub format: String,
    /// `VERSION`, as in the header.
    pub version: u32,
    /// Always true: the package holds Mojang-derived resources.
    pub private: bool,
    /// The Java Edition version the resources are for (`26.4.1`).
    pub game_version: String,
    /// Its wire protocol (779).
    pub protocol: i32,
    pub source: Source,
    /// The tool and source revision that wrote the package.
    pub generator: String,
    pub entries: Vec<Entry>,
}

/// Header fields for `write`.
#[derive(Debug, Clone)]
pub struct Header {
    pub game_version: String,
    pub protocol: i32,
    pub source: Source,
    pub generator: String,
}

/// Whether `path` is a canonical entry path: relative, `/`-separated, no
/// empty, `.` or `..` segment, no backslash, colon or control character, not
/// longer than `MAX_PATH`, and not a jar or class file.
pub fn check_path(path: &str) -> Result<(), Error> {
    if path.is_empty() || path.len() > MAX_PATH {
        return Err(error(format!(
            "entry path of {} bytes (1 to {MAX_PATH} allowed)",
            path.len()
        )));
    }
    if path
        .chars()
        .any(|c| c.is_control() || c == '\\' || c == ':')
    {
        return Err(error(format!(
            "entry path {path:?} has a forbidden character"
        )));
    }
    if path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(error(format!("entry path {path:?} is not canonical")));
    }
    let lower = path.to_ascii_lowercase();
    if FORBIDDEN_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
        return Err(error(format!(
            "entry {path:?} is a jar or class file, which a package must not hold"
        )));
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The first bytes of a package to read before its manifest: magic, version
/// and the manifest's length.
pub const PREFIX: usize = HEADER;

/// The bytes `Index::parse` needs: the header and the manifest, given the
/// package's first `PREFIX` bytes.
pub fn index_len(prefix: &[u8]) -> Result<usize, Error> {
    if prefix.len() < HEADER {
        return Err(error("too short to be a Horizon resource package"));
    }
    if prefix[..8] != MAGIC {
        return Err(error("not a Horizon resource package (.hwp)"));
    }
    let version = u32::from_le_bytes(prefix[8..12].try_into().expect("4 bytes"));
    if version != VERSION {
        return Err(error(format!(
            "package format version {version}; this build reads version {VERSION}"
        )));
    }
    let manifest_len = u32::from_le_bytes(prefix[12..16].try_into().expect("4 bytes")) as usize;
    if manifest_len > MAX_MANIFEST {
        return Err(error(format!(
            "manifest length {manifest_len} out of range"
        )));
    }
    Ok(HEADER + manifest_len)
}

/// A package's checked index, for reading its entries wherever its bytes are
/// (in memory, or a browser `Blob`). It does not check the whole-file
/// checksum: stream the package through `Checksum` for that.
#[derive(Debug, Clone)]
pub struct Index {
    manifest: Manifest,
    /// Where the entry bytes start in the package.
    data_start: u64,
}

impl Index {
    /// Check the header and manifest (the package's first `index_len` bytes)
    /// of a package `package_len` bytes long.
    pub fn parse(head: &[u8], package_len: u64) -> Result<Self, Error> {
        let index_len = index_len(head)?;
        if head.len() < index_len || (index_len + TRAILER) as u64 > package_len {
            return Err(error("too short to be a Horizon resource package"));
        }
        let manifest: Manifest = serde_json::from_slice(&head[HEADER..index_len])
            .map_err(|e| error(format!("manifest: {e}")))?;
        if manifest.format != FORMAT || manifest.version != VERSION {
            return Err(error(format!(
                "manifest says {} version {}",
                manifest.format, manifest.version
            )));
        }
        if !manifest.private {
            return Err(error("manifest lacks the private-content marker"));
        }
        if manifest.entries.len() > MAX_ENTRIES {
            return Err(error(format!(
                "{} entries ({MAX_ENTRIES} allowed)",
                manifest.entries.len()
            )));
        }
        let data_len = package_len - (index_len + TRAILER) as u64;
        let mut next = 0u64;
        let mut previous: Option<&str> = None;
        for entry in &manifest.entries {
            check_path(&entry.path)?;
            if previous.is_some_and(|p| p.as_bytes() >= entry.path.as_bytes()) {
                return Err(error(format!(
                    "entry {:?} is out of order or repeated",
                    entry.path
                )));
            }
            previous = Some(&entry.path);
            if entry.offset != next {
                return Err(error(format!("entry {:?} is not contiguous", entry.path)));
            }
            if entry.length > MAX_ENTRY {
                return Err(error(format!(
                    "entry {:?} is {} bytes ({MAX_ENTRY} allowed)",
                    entry.path, entry.length
                )));
            }
            if entry.sha256.len() != 64
                || !entry
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(error(format!(
                    "entry {:?} has a malformed hash",
                    entry.path
                )));
            }
            next = next
                .checked_add(entry.length)
                .filter(|total| *total <= MAX_TOTAL)
                .ok_or_else(|| error(format!("entries larger than {MAX_TOTAL} bytes")))?;
        }
        if next != data_len {
            return Err(error(format!(
                "entries cover {next} bytes, the package holds {data_len}"
            )));
        }
        Ok(Self {
            manifest,
            data_start: index_len as u64,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The index of `path`, if the package has it.
    pub fn find(&self, path: &str) -> Option<usize> {
        self.manifest
            .entries
            .binary_search_by(|entry| entry.path.as_bytes().cmp(path.as_bytes()))
            .ok()
    }

    /// Where entry `index`'s bytes are in the package: (offset, length).
    pub fn range(&self, index: usize) -> Option<(u64, u64)> {
        let entry = self.manifest.entries.get(index)?;
        Some((self.data_start + entry.offset, entry.length))
    }

    /// Whether `bytes` are entry `index`'s, by its hash.
    pub fn check(&self, index: usize, bytes: &[u8]) -> Result<(), Error> {
        let entry = self
            .manifest
            .entries
            .get(index)
            .ok_or_else(|| error(format!("no entry {index}")))?;
        if bytes.len() as u64 != entry.length || hex(&Sha256::digest(bytes)) != entry.sha256 {
            return Err(error(format!("entry {:?} fails its hash", entry.path)));
        }
        Ok(())
    }
}

/// The whole-file checksum, fed the package in order in any number of pieces.
#[derive(Default)]
pub struct Checksum {
    hash: Sha256,
    /// The last `TRAILER` bytes seen, which are the trailer once all is fed.
    tail: Vec<u8>,
}

impl Checksum {
    /// Everything but the last `TRAILER` bytes fed so far is hashed; those
    /// wait in `tail`, as they may turn out to be the trailer.
    pub fn update(&mut self, bytes: &[u8]) {
        if bytes.len() >= TRAILER {
            self.hash.update(&self.tail);
            let (body, last) = bytes.split_at(bytes.len() - TRAILER);
            self.hash.update(body);
            self.tail.clear();
            self.tail.extend_from_slice(last);
        } else {
            self.tail.extend_from_slice(bytes);
            if self.tail.len() > TRAILER {
                let extra = self.tail.len() - TRAILER;
                self.hash.update(&self.tail[..extra]);
                self.tail.drain(..extra);
            }
        }
    }

    /// Whether the package's trailer matches everything before it.
    pub fn finish(self) -> Result<(), Error> {
        if self.tail.len() == TRAILER && self.hash.finalize().as_slice() == self.tail {
            Ok(())
        } else {
            Err(error(
                "package checksum mismatch: the file is damaged or incomplete",
            ))
        }
    }
}

/// A parsed package over its bytes. `parse` checked the structure and the
/// whole-file checksum; `read` checks each entry's own hash.
#[derive(Debug)]
pub struct Package<'a> {
    index: Index,
    bytes: &'a [u8],
}

impl<'a> Package<'a> {
    /// Check and index a whole package.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let index = Index::parse(bytes, bytes.len() as u64)?;
        let mut checksum = Checksum::default();
        checksum.update(bytes);
        checksum.finish()?;
        Ok(Self { index, bytes })
    }

    pub fn manifest(&self) -> &Manifest {
        self.index.manifest()
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    /// The index of `path`, if the package has it.
    pub fn find(&self, path: &str) -> Option<usize> {
        self.index.find(path)
    }

    /// Entry `index`'s bytes, after checking them against its hash.
    pub fn read(&self, index: usize) -> Result<&'a [u8], Error> {
        let (offset, length) = self
            .index
            .range(index)
            .ok_or_else(|| error(format!("no entry {index}")))?;
        let bytes = &self.bytes[offset as usize..(offset + length) as usize];
        self.index.check(index, bytes)?;
        Ok(bytes)
    }
}

/// Totals of a written package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    pub entries: usize,
    /// Sum of entry sizes.
    pub content_bytes: u64,
    /// The whole package.
    pub package_bytes: u64,
}

/// Hashes what passes through to `out`.
struct Hashing<W> {
    out: W,
    hash: Sha256,
    written: u64,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.out.write(buf)?;
        self.hash.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn io_error(path: &std::path::Path, e: std::io::Error) -> Error {
    error(format!("{}: {e}", path.display()))
}

/// SHA-256 and length of a file, streamed.
fn hash_file(path: &std::path::Path) -> Result<([u8; 32], u64), Error> {
    let mut file = std::fs::File::open(path).map_err(|e| io_error(path, e))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut length = 0u64;
    loop {
        let n = file.read(&mut buffer).map_err(|e| io_error(path, e))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        length += n as u64;
    }
    Ok((hash.finalize().into(), length))
}

/// Write a package of `files` (entry path, file on disk) to `out`.
///
/// The files are hashed first, so the manifest precedes their bytes, then
/// streamed; a file that changes between the two passes fails the write.
pub fn write<W: Write>(
    out: W,
    header: &Header,
    files: &[(String, PathBuf)],
) -> Result<Summary, Error> {
    if files.len() > MAX_ENTRIES {
        return Err(error(format!(
            "{} files ({MAX_ENTRIES} allowed)",
            files.len()
        )));
    }
    let mut files: Vec<&(String, PathBuf)> = files.iter().collect();
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut entries = Vec::with_capacity(files.len());
    let mut offset = 0u64;
    for pair in files.windows(2) {
        if pair[0].0 == pair[1].0 {
            return Err(error(format!("entry {:?} is given twice", pair[0].0)));
        }
    }
    for (path, file) in &files {
        check_path(path)?;
        let (sha256, length) = hash_file(file)?;
        if length > MAX_ENTRY {
            return Err(error(format!(
                "{} is {length} bytes ({MAX_ENTRY} allowed)",
                file.display()
            )));
        }
        entries.push(Entry {
            path: path.clone(),
            offset,
            length,
            codec: Codec::Stored,
            sha256: hex(&sha256),
        });
        offset = offset
            .checked_add(length)
            .filter(|total| *total <= MAX_TOTAL)
            .ok_or_else(|| error(format!("files larger than {MAX_TOTAL} bytes")))?;
    }
    let manifest = Manifest {
        format: FORMAT.to_owned(),
        version: VERSION,
        private: true,
        game_version: header.game_version.clone(),
        protocol: header.protocol,
        source: header.source.clone(),
        generator: header.generator.clone(),
        entries,
    };
    let manifest_bytes =
        serde_json::to_vec(&manifest).map_err(|e| error(format!("manifest: {e}")))?;
    if manifest_bytes.len() > MAX_MANIFEST {
        return Err(error("manifest too large"));
    }
    let mut out = Hashing {
        out,
        hash: Sha256::new(),
        written: 0,
    };
    let write_error = |e: std::io::Error| error(format!("writing the package: {e}"));
    out.write_all(&MAGIC).map_err(write_error)?;
    out.write_all(&VERSION.to_le_bytes()).map_err(write_error)?;
    out.write_all(&(manifest_bytes.len() as u32).to_le_bytes())
        .map_err(write_error)?;
    out.write_all(&manifest_bytes).map_err(write_error)?;
    let mut buffer = vec![0; 1 << 16];
    for ((_, file), entry) in files.iter().zip(&manifest.entries) {
        let mut source = std::fs::File::open(file).map_err(|e| io_error(file, e))?;
        let mut hash = Sha256::new();
        let mut length = 0u64;
        loop {
            let n = source.read(&mut buffer).map_err(|e| io_error(file, e))?;
            if n == 0 {
                break;
            }
            hash.update(&buffer[..n]);
            length += n as u64;
            out.write_all(&buffer[..n]).map_err(write_error)?;
        }
        if length != entry.length || hex(&hash.finalize()) != entry.sha256 {
            return Err(error(format!(
                "{} changed while it was packaged",
                file.display()
            )));
        }
    }
    let checksum = out.hash.clone().finalize();
    let mut out_inner = out.out;
    out_inner.write_all(&checksum).map_err(write_error)?;
    out_inner.flush().map_err(write_error)?;
    Ok(Summary {
        entries: manifest.entries.len(),
        content_bytes: offset,
        package_bytes: out.written + TRAILER as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        Header {
            game_version: "26.4.1".into(),
            protocol: 779,
            source: Source {
                client_sha256: "0".repeat(64),
                server_sha256: "1".repeat(64),
            },
            generator: "test".into(),
        }
    }

    /// A temporary folder of synthetic files (no game data).
    struct Fixture(PathBuf);
    impl Fixture {
        fn new(name: &str, files: &[(&str, &[u8])]) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("horizon-web-pack-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            for (path, bytes) in files {
                let file = dir.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, bytes).unwrap();
            }
            Self(dir)
        }
        fn list(&self, paths: &[&str]) -> Vec<(String, PathBuf)> {
            paths
                .iter()
                .map(|p| (p.to_string(), self.0.join(p)))
                .collect()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn package(name: &str) -> Vec<u8> {
        let fixture = Fixture::new(
            name,
            &[
                ("b/two.json", b"{\"two\":2}"),
                ("a/one.txt", b"one"),
                ("empty", b""),
            ],
        );
        let mut out = Vec::new();
        let summary = write(
            &mut out,
            &header(),
            &fixture.list(&["b/two.json", "a/one.txt", "empty"]),
        )
        .unwrap();
        assert_eq!(summary.entries, 3);
        assert_eq!(summary.content_bytes, 12);
        assert_eq!(summary.package_bytes, out.len() as u64);
        out
    }

    /// Recompute the trailer after editing a package's body.
    fn reseal(bytes: &mut [u8]) {
        let end = bytes.len() - TRAILER;
        let checksum = Sha256::digest(&bytes[..end]);
        bytes[end..].copy_from_slice(&checksum);
    }

    #[test]
    fn round_trip_sorts_and_reads_every_entry() {
        let bytes = package("round-trip");
        let package = Package::parse(&bytes).unwrap();
        let paths: Vec<_> = package
            .manifest()
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(paths, ["a/one.txt", "b/two.json", "empty"]);
        assert_eq!(
            package.read(package.find("a/one.txt").unwrap()).unwrap(),
            b"one"
        );
        assert_eq!(
            package.read(package.find("b/two.json").unwrap()).unwrap(),
            b"{\"two\":2}"
        );
        assert_eq!(package.read(package.find("empty").unwrap()).unwrap(), b"");
        assert_eq!(package.find("a"), None);
        assert!(package.manifest().private);
        assert_eq!(package.manifest().protocol, 779);
    }

    #[test]
    fn the_same_files_give_the_same_bytes() {
        assert_eq!(package("same-1"), package("same-2"));
    }

    #[test]
    fn damage_anywhere_fails_the_checksum() {
        let bytes = package("damage");
        for at in [0, 9, 20, bytes.len() / 2, bytes.len() - 40, bytes.len() - 1] {
            let mut damaged = bytes.clone();
            damaged[at] ^= 0x40;
            assert!(Package::parse(&damaged).is_err(), "byte {at}");
        }
        for len in [0, 15, 47, bytes.len() - 1] {
            assert!(Package::parse(&bytes[..len]).is_err(), "length {len}");
        }
    }

    #[test]
    fn a_resealed_edit_of_an_entry_fails_its_own_hash() {
        let mut bytes = package("entry-hash");
        // The last entry byte before the trailer belongs to b/two.json
        // ("empty" is empty and sorts last).
        let at = bytes.len() - TRAILER - 1;
        bytes[at] ^= 1;
        reseal(&mut bytes);
        let package = Package::parse(&bytes).unwrap();
        let index = package.find("b/two.json").unwrap();
        assert!(
            package
                .read(index)
                .unwrap_err()
                .0
                .contains("fails its hash")
        );
        assert!(package.read(package.find("a/one.txt").unwrap()).is_ok());
    }

    #[test]
    fn manifests_that_break_the_rules_are_rejected() {
        let bytes = package("manifest-rules");
        let manifest_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let original: Manifest = serde_json::from_slice(&bytes[16..16 + manifest_len]).unwrap();
        let rebuild = |edit: &dyn Fn(&mut Manifest)| {
            let mut manifest = original.clone();
            edit(&mut manifest);
            let json = serde_json::to_vec(&manifest).unwrap();
            let mut out = bytes[..12].to_vec();
            out.extend((json.len() as u32).to_le_bytes());
            out.extend(json);
            out.extend(&bytes[16 + manifest_len..]);
            reseal(&mut out);
            Package::parse(&out).map(|_| ())
        };
        assert_eq!(rebuild(&|_| {}), Ok(()));
        assert!(rebuild(&|m| m.private = false).is_err());
        assert!(rebuild(&|m| m.format = "zip".into()).is_err());
        assert!(rebuild(&|m| m.entries.swap(0, 1)).is_err());
        assert!(rebuild(&|m| m.entries[1].path = "../one.txt".into()).is_err());
        assert!(rebuild(&|m| m.entries[0].path = "a/One.class".into()).is_err());
        assert!(rebuild(&|m| m.entries[1].offset += 1).is_err());
        assert!(rebuild(&|m| m.entries[2].length = 1).is_err());
        assert!(rebuild(&|m| m.entries[0].sha256 = "x".repeat(64)).is_err());
    }

    #[test]
    fn the_checksum_streams_in_any_pieces() {
        let bytes = package("chunks");
        for size in [1, 7, 31, 32, 33, 64, 4096] {
            let mut checksum = Checksum::default();
            for piece in bytes.chunks(size) {
                checksum.update(piece);
            }
            assert_eq!(checksum.finish(), Ok(()), "pieces of {size}");
        }
        let mut damaged = bytes.clone();
        damaged[30] ^= 1;
        let mut checksum = Checksum::default();
        for piece in damaged.chunks(5) {
            checksum.update(piece);
        }
        assert!(checksum.finish().is_err());
        let mut short = Checksum::default();
        short.update(&bytes[..10]);
        assert!(short.finish().is_err());
    }

    #[test]
    fn the_index_reads_entries_from_their_ranges() {
        let bytes = package("index-only");
        let head = &bytes[..index_len(&bytes[..PREFIX]).unwrap()];
        let index = Index::parse(head, bytes.len() as u64).unwrap();
        let entry = index.find("b/two.json").unwrap();
        let (offset, length) = index.range(entry).unwrap();
        let data = &bytes[offset as usize..(offset + length) as usize];
        assert_eq!(data, b"{\"two\":2}");
        assert_eq!(index.check(entry, data), Ok(()));
        assert!(index.check(entry, b"{\"two\":3}").is_err());
        assert!(Index::parse(head, bytes.len() as u64 + 1).is_err());
        assert!(Index::parse(&head[..head.len() - 1], bytes.len() as u64).is_err());
    }

    #[test]
    fn paths_must_be_canonical_and_never_code() {
        for good in [
            "a",
            "assets/minecraft/textures/gui/title/background/panorama_0.png",
        ] {
            assert_eq!(check_path(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "/abs",
            "trailing/",
            "a//b",
            "./a",
            "a/../b",
            "a\\b",
            "c:/x",
            "nul\0",
            "client.jar",
            "classes/net/X.CLASS",
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
        assert!(check_path(&"a".repeat(MAX_PATH + 1)).is_err());
    }

    #[test]
    fn the_writer_refuses_code_and_repeats() {
        let fixture = Fixture::new("writer-refuses", &[("x.class", b"cafe"), ("y", b"y")]);
        let mut out = Vec::new();
        assert!(write(&mut out, &header(), &fixture.list(&["x.class"])).is_err());
        assert!(write(&mut out, &header(), &fixture.list(&["y", "y"])).is_err());
    }
}
