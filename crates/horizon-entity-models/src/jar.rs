//! The client jar's entries, read on demand: the central directory is indexed once, an entry is inflated when
//! asked for. Stored and deflated entries, no zip64, no encryption (Mojang's jars have none of those).
use std::collections::HashMap;

pub struct Jar<'a> {
    /// Further jars (Mojang's libraries) asked in order when this one has no such entry.
    more: Vec<Jar<'a>>,
    bytes: &'a [u8],
    /// name -> (local header offset, method, compressed size, size)
    entries: HashMap<String, (usize, u16, usize, usize)>,
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "the jar ends early".to_owned())
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "the jar ends early".to_owned())
}

impl<'a> Jar<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        let floor = bytes.len().saturating_sub(22 + 65_535);
        let end = (floor..=bytes.len().saturating_sub(22))
            .rev()
            .find(|&i| bytes[i..].starts_with(&[0x50, 0x4b, 0x05, 0x06]))
            .ok_or("not a zip file")?;
        let count = usize::from(u16_at(bytes, end + 10)?);
        let mut at = u32_at(bytes, end + 16)? as usize;
        let mut entries = HashMap::with_capacity(count);
        for _ in 0..count {
            if u32_at(bytes, at)? != 0x0201_4b50 {
                return Err("damaged zip directory".into());
            }
            let method = u16_at(bytes, at + 10)?;
            let compressed = u32_at(bytes, at + 20)? as usize;
            let size = u32_at(bytes, at + 24)? as usize;
            let name_len = usize::from(u16_at(bytes, at + 28)?);
            let extra = usize::from(u16_at(bytes, at + 30)?);
            let comment = usize::from(u16_at(bytes, at + 32)?);
            let local = u32_at(bytes, at + 42)? as usize;
            let name = bytes
                .get(at + 46..at + 46 + name_len)
                .ok_or("the jar ends early")?;
            entries.insert(
                String::from_utf8_lossy(name).into_owned(),
                (local, method, compressed, size),
            );
            at += 46 + name_len + extra + comment;
        }
        Ok(Self {
            more: Vec::new(),
            bytes,
            entries,
        })
    }

    /// The client jar with Mojang's library jars behind it.
    pub fn open_many(main: &'a [u8], libraries: &[&'a [u8]]) -> Result<Self, String> {
        let mut jar = Self::open(main)?;
        for lib in libraries {
            jar.more.push(Self::open(lib)?);
        }
        Ok(jar)
    }

    /// The bytes of `name`, or None when the jar has no such entry.
    pub fn read(&self, name: &str) -> Option<Result<Vec<u8>, String>> {
        let Some(&(local, method, compressed, size)) = self.entries.get(name) else {
            return self.more.iter().find_map(|j| j.read(name));
        };
        Some((|| {
            if u32_at(self.bytes, local)? != 0x0403_4b50 {
                return Err(format!("{name}: damaged zip entry"));
            }
            let start = local
                + 30
                + usize::from(u16_at(self.bytes, local + 26)?)
                + usize::from(u16_at(self.bytes, local + 28)?);
            let data = self
                .bytes
                .get(start..start + compressed)
                .ok_or_else(|| format!("{name}: the jar ends early"))?;
            let out = match method {
                0 => data.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, size)
                    .map_err(|e| format!("{name}: {e:?}"))?,
                other => return Err(format!("{name}: zip method {other}")),
            };
            if out.len() != size {
                return Err(format!("{name}: damaged zip entry"));
            }
            Ok(out)
        })())
    }
}
