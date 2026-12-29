//! The player's resource package, kept as the page's `Uint8Array` and read
//! one entry at a time, so a full package is never copied whole into
//! WebAssembly memory.
//!
//! Mounting checks the header, the manifest and the whole-file checksum
//! (streamed in pieces); each entry is checked against its own hash every time
//! it is read.

use std::{io, path::Path, rc::Rc, sync::Arc};

use horizon_web_pack::{Checksum, Index, PREFIX};
use js_sys::Uint8Array;

/// The piece size for streaming the checksum.
const PIECE: u32 = 8 << 20;

/// A verified package's entries, read from the page's bytes.
struct PackageSource {
    bytes: Uint8Array,
    index: Index,
}

impl PackageSource {
    fn slice(&self, offset: u64, length: u64) -> Vec<u8> {
        self.bytes
            .subarray(offset as u32, (offset + length) as u32)
            .to_vec()
    }
}

impl horizon_files::Source for PackageSource {
    fn read(&self, key: usize) -> io::Result<Arc<[u8]>> {
        let (offset, length) = self
            .index
            .range(key)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such entry"))?;
        let bytes = self.slice(offset, length);
        self.index
            .check(key, &bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Ok(Arc::from(bytes))
    }
}

/// A mounted package.
pub struct Mounted {
    pub entries: usize,
    pub bytes: u64,
}

/// Check `bytes` as a resource package for this build and mount its entries
/// under `root`, to be read from `bytes` when the game reads them.
pub fn mount(bytes: Uint8Array, root: &Path) -> Result<Mounted, String> {
    let len = u64::from(bytes.length());
    if len < PREFIX as u64 {
        return Err("too short to be a Horizon resource package".into());
    }
    let prefix = bytes.subarray(0, PREFIX as u32).to_vec();
    let head_len = horizon_web_pack::index_len(&prefix).map_err(|e| e.to_string())?;
    if head_len as u64 > len {
        return Err("the package ends inside its manifest".into());
    }
    let head = bytes.subarray(0, head_len as u32).to_vec();
    let index = Index::parse(&head, len).map_err(|e| e.to_string())?;
    let manifest = index.manifest();
    if manifest.game_version != horizon_core::VANILLA_VERSION
        || manifest.protocol != horizon_protocol::PROTOCOL_VERSION
    {
        return Err(format!(
            "the package is for {} (protocol {}); this build is {} (protocol {})",
            manifest.game_version,
            manifest.protocol,
            horizon_core::VANILLA_VERSION,
            horizon_protocol::PROTOCOL_VERSION
        ));
    }
    let mut checksum = Checksum::default();
    let mut at = 0u32;
    while u64::from(at) < len {
        let end = (u64::from(at) + u64::from(PIECE)).min(len) as u32;
        checksum.update(&bytes.subarray(at, end).to_vec());
        at = end;
    }
    checksum.finish().map_err(|e| e.to_string())?;
    let files: Vec<(String, usize, u64)> = manifest
        .entries
        .iter()
        .enumerate()
        .map(|(key, entry)| (entry.path.clone(), key, entry.length))
        .collect();
    let mounted = Mounted {
        entries: files.len(),
        bytes: files.iter().map(|(_, _, length)| length).sum(),
    };
    let source = Rc::new(PackageSource { bytes, index });
    horizon_files::mount_lazy(root, source, files);
    Ok(mounted)
}
