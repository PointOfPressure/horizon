//! The browser's read-only file tree: mounted files and their parent folders.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Where lazily mounted files' bytes come from: the resource package kept
/// outside WebAssembly memory, so a large package is not copied whole.
pub trait Source {
    /// The bytes of the file mounted with `key`, checked as the source sees fit.
    fn read(&self, key: usize) -> io::Result<Arc<[u8]>>;
}

/// A mounted file's bytes, or where to read them.
#[derive(Clone)]
enum Data {
    Held(Arc<[u8]>),
    Lazy {
        source: Rc<dyn Source>,
        key: usize,
        len: u64,
    },
}

impl Data {
    fn len(&self) -> u64 {
        match self {
            Data::Held(bytes) => bytes.len() as u64,
            Data::Lazy { len, .. } => *len,
        }
    }
    fn bytes(&self) -> io::Result<Arc<[u8]>> {
        match self {
            Data::Held(bytes) => Ok(bytes.clone()),
            Data::Lazy { source, key, .. } => source.read(*key),
        }
    }
}

/// Mounted files and the folders above them, by normalized absolute path.
#[derive(Default)]
struct Store {
    files: HashMap<PathBuf, Data>,
    /// Each folder's children by name: true for a folder.
    dirs: HashMap<PathBuf, BTreeMap<OsString, bool>>,
}

/// `path` made absolute against `/` with `.` and `..` resolved: the browser
/// has no current folder.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    out
}

fn no_times() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "mounted resources have no file times",
    )
}

fn not_found(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("{} is not in the mounted resources", path.display()),
    )
}

impl Store {
    fn insert(&mut self, path: PathBuf, data: Data) {
        let mut child = path.clone();
        let mut is_dir = false;
        while let Some(parent) = child.parent() {
            let name = child.file_name().map(OsString::from).unwrap_or_default();
            let children = self.dirs.entry(parent.to_path_buf()).or_default();
            let known = children.insert(name, is_dir).is_some();
            if known && is_dir {
                break;
            }
            child = parent.to_path_buf();
            is_dir = true;
        }
        self.dirs.entry(PathBuf::from("/")).or_default();
        self.files.insert(path, data);
    }

    /// Forget a file and, in its folder's listing, its name.
    fn remove(&mut self, path: &Path) -> io::Result<Data> {
        let path = normalize(path);
        let data = self.files.remove(&path).ok_or_else(|| not_found(&path))?;
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Some(children) = self.dirs.get_mut(parent)
        {
            children.remove(name);
        }
        Ok(data)
    }

    /// Forget a folder: every file under it and the folders themselves.
    fn remove_dir_all(&mut self, path: &Path) -> io::Result<()> {
        let path = normalize(path);
        if !self.dirs.contains_key(&path) {
            return Err(not_found(&path));
        }
        self.files.retain(|file, _| !file.starts_with(&path));
        self.dirs.retain(|dir, _| !dir.starts_with(&path));
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Some(children) = self.dirs.get_mut(parent)
        {
            children.remove(name);
        }
        Ok(())
    }
    /// The file's data, to read once the store is no longer borrowed (a
    /// source must not find the store borrowed).
    fn data(&self, path: &Path) -> io::Result<Data> {
        self.files
            .get(&normalize(path))
            .cloned()
            .ok_or_else(|| not_found(path))
    }

    fn metadata(&self, path: &Path) -> io::Result<Metadata> {
        let path = normalize(path);
        if let Some(data) = self.files.get(&path) {
            return Ok(Metadata {
                dir: false,
                len: data.len(),
            });
        }
        if self.dirs.contains_key(&path) {
            return Ok(Metadata { dir: true, len: 0 });
        }
        Err(not_found(&path))
    }

    fn read_dir(&self, path: &Path) -> io::Result<ReadDir> {
        let path = normalize(path);
        let children = self.dirs.get(&path).ok_or_else(|| not_found(&path))?;
        let entries: Vec<_> = children
            .iter()
            .map(|(name, dir)| {
                let child = path.join(name);
                let len = if *dir {
                    0
                } else {
                    self.files.get(&child).map_or(0, Data::len)
                };
                Ok(DirEntry {
                    path: child,
                    name: name.clone(),
                    metadata: Metadata { dir: *dir, len },
                })
            })
            .collect();
        Ok(ReadDir(entries.into_iter()))
    }
}

// One thread in the browser build, and sources may hold JavaScript objects
// that cannot cross threads: the tree is the thread's own.
thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

fn with_store<T>(f: impl FnOnce(&Store) -> T) -> T {
    STORE.with_borrow(f)
}

/// The bytes of a mounted file.
fn bytes(path: &Path) -> io::Result<Arc<[u8]>> {
    with_store(|store| store.data(path))?.bytes()
}

/// Mount `files` (paths relative to `root`, `/`-separated) under `root`.
/// A later mount of the same path replaces the earlier file.
pub fn mount<P: AsRef<Path>>(root: &Path, files: impl IntoIterator<Item = (P, Arc<[u8]>)>) {
    STORE.with_borrow_mut(|store| {
        for (path, data) in files {
            store.insert(normalize(&root.join(path)), Data::Held(data));
        }
    });
}

/// Mount `files` (path relative to `root`, the source's key, length) under
/// `root`, read from `source` each time they are read.
pub fn mount_lazy<P: AsRef<Path>>(
    root: &Path,
    source: Rc<dyn Source>,
    files: impl IntoIterator<Item = (P, usize, u64)>,
) {
    STORE.with_borrow_mut(|store| {
        for (path, key, len) in files {
            store.insert(
                normalize(&root.join(path)),
                Data::Lazy {
                    source: source.clone(),
                    key,
                    len,
                },
            );
        }
    });
}

thread_local! {
    /// Called after every write, removal and rename, for keeping files in the
    /// browser's storage: (path, Some(new bytes) or None when gone).
    static ON_CHANGE: RefCell<Option<Box<dyn Fn(&Path, Option<&[u8]>)>>> =
        const { RefCell::new(None) };
}

/// Run `f` whenever a file is written, removed or renamed. Mounting does not
/// call it.
pub fn set_change_hook(f: impl Fn(&Path, Option<&[u8]>) + 'static) {
    ON_CHANGE.with_borrow_mut(|hook| *hook = Some(Box::new(f)));
}

fn changed(path: &Path, bytes: Option<&[u8]>) {
    ON_CHANGE.with_borrow(|hook| {
        if let Some(hook) = hook {
            hook(&normalize(path), bytes);
        }
    });
}

/// `std::fs::write`: the file now exists in memory (and the change hook runs).
pub fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let path = path.as_ref();
    let bytes: Arc<[u8]> = Arc::from(contents.as_ref());
    if with_store(|store| store.dirs.contains_key(&normalize(path))) {
        return Err(io::Error::other(format!("{} is a folder", path.display())));
    }
    STORE.with_borrow_mut(|store| store.insert(normalize(path), Data::Held(bytes.clone())));
    changed(path, Some(&bytes));
    Ok(())
}

/// `std::fs::remove_dir_all`.
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    // The files that go, so the change hook learns of each (deleting a world
    // has to reach the browser's storage).
    let removed = STORE.with_borrow(|store| {
        let dir = normalize(path);
        store
            .files
            .keys()
            .filter(|file| file.starts_with(&dir))
            .cloned()
            .collect::<Vec<_>>()
    });
    STORE.with_borrow_mut(|store| store.remove_dir_all(path))?;
    for file in removed {
        changed(&file, None);
    }
    Ok(())
}
/// Make `to` a second name for the file `from`: the bytes are not copied (a
/// lazily mounted file stays lazy). How a pack's overlay of the game's
/// resources shares the files the pack does not change.
pub fn link_file(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let data = with_store(|store| store.data(from.as_ref()))?;
    STORE.with_borrow_mut(|store| store.insert(normalize(to.as_ref()), data));
    Ok(())
}
/// `std::fs::remove_file`.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    STORE.with_borrow_mut(|store| store.remove(path))?;
    changed(path, None);
    Ok(())
}

/// `std::fs::rename` for files: `to` is replaced.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    let bytes = bytes(from)?;
    STORE.with_borrow_mut(|store| {
        store.remove(from)?;
        store.insert(normalize(to), Data::Held(bytes.clone()));
        Ok::<(), io::Error>(())
    })?;
    changed(from, None);
    changed(to, Some(&bytes));
    Ok(())
}

/// `std::fs::create_dir_all`: folders exist as far as files are in them, so
/// there is nothing to make.
pub fn create_dir_all(_path: impl AsRef<Path>) -> io::Result<()> {
    Ok(())
}

/// `std::fs::read`.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    Ok(bytes(path.as_ref())?.to_vec())
}

/// `std::fs::read_to_string`.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// `std::fs::read_dir`: the entries in byte order of their names.
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
    with_store(|store| store.read_dir(path.as_ref()))
}

/// `std::fs::metadata`.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    with_store(|store| store.metadata(path.as_ref()))
}

/// `std::fs::symlink_metadata`: mounted files have no links, so `metadata`.
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    metadata(path)
}
/// `std::fs::Metadata` of a mounted file or folder.
#[derive(Debug, Clone, Copy)]
pub struct Metadata {
    dir: bool,
    len: u64,
}

impl Metadata {
    pub fn permissions(&self) -> Permissions {
        Permissions
    }
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    pub fn is_file(&self) -> bool {
        !self.dir
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn file_type(&self) -> FileType {
        FileType { dir: self.dir }
    }
    /// Mounted files have no times: callers that need them (caches keyed by
    /// modification time) take their uncached path.
    pub fn modified(&self) -> io::Result<web_time::SystemTime> {
        Err(no_times())
    }
    /// See `modified`.
    pub fn created(&self) -> io::Result<web_time::SystemTime> {
        Err(no_times())
    }
    /// See `modified`.
    pub fn accessed(&self) -> io::Result<web_time::SystemTime> {
        Err(no_times())
    }
}

/// `std::fs::FileType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileType {
    dir: bool,
}

impl FileType {
    pub fn is_dir(&self) -> bool {
        self.dir
    }
    pub fn is_file(&self) -> bool {
        !self.dir
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}

/// `std::fs::Permissions`: the tree keeps none, so copying them does nothing.
#[derive(Debug, Clone, Copy)]
pub struct Permissions;

/// `std::fs::DirEntry`.
#[derive(Debug, Clone)]
pub struct DirEntry {
    path: PathBuf,
    name: OsString,
    metadata: Metadata,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_name(&self) -> OsString {
        self.name.clone()
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(self.metadata.file_type())
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(self.metadata)
    }
}

/// `std::fs::ReadDir`.
#[derive(Debug)]
pub struct ReadDir(std::vec::IntoIter<io::Result<DirEntry>>);

impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

/// `std::fs::File` of the tree: what it reads is the file's bytes when it was
/// opened; what it writes goes back to the tree (and the change hook) when it
/// is flushed, synced or dropped.
#[derive(Debug)]
pub struct File {
    inner: std::sync::Mutex<Inner>,
}

#[derive(Debug)]
enum Buf {
    Shared(Arc<[u8]>),
    Owned(Vec<u8>),
}

#[derive(Debug)]
struct Inner {
    data: Buf,
    position: u64,
    /// Where writes go back, for a file opened to write.
    path: Option<PathBuf>,
    dirty: bool,
    append: bool,
}

impl Inner {
    fn bytes(&self) -> &[u8] {
        match &self.data {
            Buf::Shared(bytes) => bytes,
            Buf::Owned(bytes) => bytes,
        }
    }
    fn owned(&mut self) -> &mut Vec<u8> {
        if let Buf::Shared(bytes) = &self.data {
            self.data = Buf::Owned(bytes.to_vec());
        }
        match &mut self.data {
            Buf::Owned(bytes) => bytes,
            Buf::Shared(_) => unreachable!(),
        }
    }
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let bytes = self.bytes();
        let at = (self.position as usize).min(bytes.len());
        let n = buf.len().min(bytes.len() - at);
        buf[..n].copy_from_slice(&bytes[at..at + n]);
        self.position += n as u64;
        Ok(n)
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.path.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the file was opened to read",
            ));
        }
        let append = self.append;
        let position = self.position as usize;
        let bytes = self.owned();
        let at = if append { bytes.len() } else { position };
        if bytes.len() < at + buf.len() {
            bytes.resize(at + buf.len(), 0);
        }
        bytes[at..at + buf.len()].copy_from_slice(buf);
        self.position = (at + buf.len()) as u64;
        self.dirty = true;
        Ok(buf.len())
    }
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let len = self.bytes().len() as i64;
        let to = match position {
            SeekFrom::Start(at) => at as i64,
            SeekFrom::End(by) => len + by,
            SeekFrom::Current(by) => self.position as i64 + by,
        };
        if to < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the file",
            ));
        }
        self.position = to as u64;
        Ok(self.position)
    }
    /// Put what was written in the tree.
    fn write_back(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        self.dirty = false;
        match &self.path {
            Some(path) => write(path.clone(), self.bytes()),
            None => Ok(()),
        }
    }
}

impl File {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path)
    }
    /// `std::fs::File::create`: an empty file to write.
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }
    /// `std::fs::File::create_new`.
    pub fn create_new(path: impl AsRef<Path>) -> io::Result<Self> {
        OpenOptions::new().write(true).create_new(true).open(path)
    }
    fn lock_inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(Metadata {
            dir: false,
            len: self.lock_inner().bytes().len() as u64,
        })
    }
    /// `std::fs::File::sync_all`: what was written is in the tree.
    pub fn sync_all(&self) -> io::Result<()> {
        self.lock_inner().write_back()
    }
    /// `std::fs::File::sync_data`.
    pub fn sync_data(&self) -> io::Result<()> {
        self.sync_all()
    }
    /// `std::fs::File::options`.
    pub fn options() -> OpenOptions {
        OpenOptions::new()
    }
    /// `std::fs::File::lock`: the page is the tree's only user, so every lock is had.
    pub fn lock(&self) -> io::Result<()> {
        Ok(())
    }
    /// `std::fs::File::lock_shared`.
    pub fn lock_shared(&self) -> io::Result<()> {
        Ok(())
    }
    /// `std::fs::File::try_lock`.
    pub fn try_lock(&self) -> Result<(), TryLockError> {
        Ok(())
    }
    /// `std::fs::File::try_lock_shared`.
    pub fn try_lock_shared(&self) -> Result<(), TryLockError> {
        Ok(())
    }
    /// `std::fs::File::unlock`.
    pub fn unlock(&self) -> io::Result<()> {
        Ok(())
    }
    /// `std::fs::File::set_modified`: the tree keeps no file times.
    pub fn set_modified(&self, _time: web_time::SystemTime) -> io::Result<()> {
        Ok(())
    }
    /// `std::fs::File::set_permissions`: the tree keeps none.
    pub fn set_permissions(&self, _permissions: Permissions) -> io::Result<()> {
        Ok(())
    }
    /// `std::fs::File::set_len`.
    pub fn set_len(&self, len: u64) -> io::Result<()> {
        let mut inner = self.lock_inner();
        inner.owned().resize(len as usize, 0);
        inner.dirty = true;
        Ok(())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _ = inner.write_back();
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.lock_inner().read(buf)
    }
}

impl Read for &File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.lock_inner().read(buf)
    }
}

impl BufRead for File {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let at = (inner.position as usize).min(inner.bytes().len());
        Ok(&inner.bytes()[at..])
    }
    fn consume(&mut self, amount: usize) {
        let inner = self
            .inner
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.position += amount as u64;
    }
}

impl Seek for File {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.lock_inner().seek(position)
    }
}

impl Seek for &File {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.lock_inner().seek(position)
    }
}

impl Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.lock_inner().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.lock_inner().write_back()
    }
}

impl Write for &File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.lock_inner().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.lock_inner().write_back()
    }
}

/// `std::fs::TryLockError`.
#[derive(Debug)]
pub enum TryLockError {
    Error(io::Error),
    WouldBlock,
}

/// `std::fs::read_link`: the tree has no links.
pub fn read_link(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{} is not a link", path.as_ref().display()),
    ))
}

/// `std::fs::OpenOptions` for the tree.
#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    read: bool,
    write: bool,
    append: bool,
    truncate: bool,
    create: bool,
    create_new: bool,
}

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn read(&mut self, on: bool) -> &mut Self {
        self.read = on;
        self
    }
    pub fn write(&mut self, on: bool) -> &mut Self {
        self.write = on;
        self
    }
    pub fn append(&mut self, on: bool) -> &mut Self {
        self.append = on;
        self
    }
    pub fn truncate(&mut self, on: bool) -> &mut Self {
        self.truncate = on;
        self
    }
    pub fn create(&mut self, on: bool) -> &mut Self {
        self.create = on;
        self
    }
    pub fn create_new(&mut self, on: bool) -> &mut Self {
        self.create_new = on;
        self
    }
    pub fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        let path = path.as_ref();
        let writes = self.write || self.append;
        let found = with_store(|store| store.data(path)).ok();
        if self.create_new && found.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", path.display()),
            ));
        }
        if found.is_none() && !(writes && (self.create || self.create_new)) {
            return Err(not_found(path));
        }
        if with_store(|store| store.dirs.contains_key(&normalize(path))) {
            return Err(io::Error::other(format!("{} is a folder", path.display())));
        }
        let data = match found {
            Some(data) if !(self.truncate && writes) => Buf::Shared(data.bytes()?),
            _ => Buf::Owned(Vec::new()),
        };
        let mut inner = Inner {
            data,
            position: 0,
            path: writes.then(|| path.to_path_buf()),
            dirty: false,
            append: self.append,
        };
        // The file exists once opened to write, as on a disk.
        if writes && (inner.bytes().is_empty()) {
            inner.dirty = true;
            inner.write_back()?;
        }
        Ok(File {
            inner: std::sync::Mutex::new(inner),
        })
    }
}

/// `std::fs::canonicalize`: the normalized absolute path of a file or folder
/// that is there.
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let path = path.as_ref();
    metadata(path)?;
    Ok(normalize(path))
}

/// `std::fs::copy`: the bytes copied.
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<u64> {
    let bytes = bytes(from.as_ref())?;
    write(to, &bytes)?;
    Ok(bytes.len() as u64)
}

/// `std::fs::create_dir`: as `create_dir_all`, folders exist through their files.
pub fn create_dir(_path: impl AsRef<Path>) -> io::Result<()> {
    Ok(())
}

/// `std::fs::remove_dir`: an empty folder is forgotten.
pub fn remove_dir(path: impl AsRef<Path>) -> io::Result<()> {
    remove_dir_all(path)
}

/// `std::fs::hard_link`: `link_file`, a second name for the same bytes.
pub fn hard_link(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    link_file(from, to)
}

/// `std::fs::exists`.
pub fn try_exists(path: impl AsRef<Path>) -> io::Result<bool> {
    Ok(metadata(path).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        let mut store = Store::default();
        for (path, bytes) in [
            ("/r/assets/minecraft/font/default.json", &b"{}"[..]),
            ("/r/assets/minecraft/textures/gui/a.png", b"png-a"),
            ("/r/assets/minecraft/textures/gui/b.png", b"png-b"),
            ("/r/assets/minecraft/textures/gui/sub/c.png", b"c"),
            ("/r/top.json", b"top"),
        ] {
            store.insert(normalize(Path::new(path)), Data::Held(Arc::from(bytes)));
        }
        store
    }

    #[test]
    fn normalize_resolves_dots_against_the_root() {
        assert_eq!(normalize(Path::new("a/./b/../c")), Path::new("/a/c"));
        assert_eq!(normalize(Path::new("/../x")), Path::new("/x"));
        assert_eq!(normalize(Path::new("/r//assets/")), Path::new("/r/assets"));
    }

    #[test]
    fn files_and_their_folders_are_found() {
        let store = store();
        let read = |path: &str| store.data(Path::new(path)).and_then(|d| d.bytes());
        assert_eq!(&*read("/r/top.json").unwrap(), b"top");
        assert_eq!(
            &*read("/r/assets/minecraft/textures/../font/default.json").unwrap(),
            b"{}"
        );
        assert_eq!(
            read("/r/missing").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        let file = store.metadata(Path::new("/r/top.json")).unwrap();
        assert!(file.is_file() && file.len() == 3);
        for dir in ["/", "/r", "/r/assets/minecraft/textures/gui/sub"] {
            assert!(store.metadata(Path::new(dir)).unwrap().is_dir(), "{dir}");
        }
        assert!(store.metadata(Path::new("/r/assets/none")).is_err());
        assert!(read("/r/assets").is_err());
    }

    #[test]
    fn read_dir_lists_children_in_name_order_with_kinds() {
        let store = store();
        let entries: Vec<_> = store
            .read_dir(Path::new("/r/assets/minecraft/textures/gui"))
            .unwrap()
            .map(Result::unwrap)
            .map(|e| {
                (
                    e.file_name().into_string().unwrap(),
                    e.file_type().unwrap().is_dir(),
                    e.metadata().unwrap().len(),
                    e.path(),
                )
            })
            .collect();
        assert_eq!(
            entries,
            [
                (
                    "a.png".into(),
                    false,
                    5,
                    PathBuf::from("/r/assets/minecraft/textures/gui/a.png")
                ),
                (
                    "b.png".into(),
                    false,
                    5,
                    PathBuf::from("/r/assets/minecraft/textures/gui/b.png")
                ),
                (
                    "sub".into(),
                    true,
                    0,
                    PathBuf::from("/r/assets/minecraft/textures/gui/sub")
                ),
            ]
        );
        let top: Vec<_> = store
            .read_dir(Path::new("/r"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(top, ["assets", "top.json"]);
        assert!(store.read_dir(Path::new("/r/top.json")).is_err());
    }

    #[test]
    fn mounted_files_read_through_the_global_functions() {
        mount(
            Path::new("/mount-test"),
            [("x/y.txt", Arc::<[u8]>::from(&b"hello"[..]))],
        );
        assert_eq!(read("/mount-test/x/y.txt").unwrap(), b"hello");
        assert_eq!(read_to_string("/mount-test/x/y.txt").unwrap(), "hello");
        assert!(metadata("/mount-test/x").unwrap().is_dir());
        let mut file = File::open("/mount-test/x/y.txt").unwrap();
        let mut head = [0; 3];
        file.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"hel");
        file.seek(SeekFrom::Start(4)).unwrap();
        let mut rest = String::new();
        file.read_to_string(&mut rest).unwrap();
        assert_eq!(rest, "o");
        assert!(metadata("/mount-test/x/y.txt").unwrap().modified().is_err());
    }

    /// Hands out the bytes of keys 0 and 1, counting reads; key 2 fails.
    struct Counting(std::cell::Cell<u32>);
    impl Source for Counting {
        fn read(&self, key: usize) -> io::Result<Arc<[u8]>> {
            self.0.set(self.0.get() + 1);
            match key {
                0 => Ok(Arc::from(&b"zero"[..])),
                1 => Ok(Arc::from(&b"one!"[..])),
                _ => Err(io::Error::new(io::ErrorKind::InvalidData, "bad entry")),
            }
        }
    }

    #[test]
    fn lazy_files_are_read_from_their_source_only_when_read() {
        let source = Rc::new(Counting(std::cell::Cell::new(0)));
        mount_lazy(
            Path::new("/lazy"),
            source.clone(),
            [("a/zero", 0, 4), ("a/one", 1, 4), ("a/bad", 2, 9)],
        );
        // Listings and sizes come from the index, without reading.
        let names: Vec<_> = read_dir("/lazy/a")
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["bad", "one", "zero"]);
        assert_eq!(metadata("/lazy/a/bad").unwrap().len(), 9);
        assert_eq!(source.0.get(), 0);
        assert_eq!(read("/lazy/a/one").unwrap(), b"one!");
        assert_eq!(read_to_string("/lazy/a/zero").unwrap(), "zero");
        assert_eq!(source.0.get(), 2);
        assert_eq!(
            read("/lazy/a/bad").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let mut file = File::open("/lazy/a/zero").unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!(text, "zero");
    }

    #[test]
    fn written_files_read_back_list_and_leave_with_remove_and_rename() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        set_change_hook(move |path, bytes| {
            log.borrow_mut()
                .push((path.to_owned(), bytes.map(<[u8]>::to_vec)));
        });
        assert_eq!(
            read("/w/a.txt").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        write("/w/a.txt", "first").unwrap();
        write("/w/a.txt", b"second").unwrap();
        assert_eq!(read_to_string("/w/a.txt").unwrap(), "second");
        assert!(metadata("/w").unwrap().is_dir());
        rename("/w/a.txt", "/w/sub/b.txt").unwrap();
        assert!(read("/w/a.txt").is_err());
        assert_eq!(read("/w/sub/b.txt").unwrap(), b"second");
        let names: Vec<_> = read_dir("/w")
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["sub"]);
        remove_file("/w/sub/b.txt").unwrap();
        assert_eq!(
            remove_file("/w/sub/b.txt").unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert_eq!(read_dir("/w/sub").unwrap().count(), 0);
        assert!(write("/w", "a file over a folder").is_err());
        create_dir_all("/w/anything/deep").unwrap();
        // A hook sees each change, and not a mount.
        mount(Path::new("/w"), [("m", Arc::<[u8]>::from(&b"m"[..]))]);
        let seen = seen.borrow();
        let paths: Vec<_> = seen
            .iter()
            .map(|(p, b)| (p.to_str().unwrap(), b.is_some()))
            .collect();
        assert_eq!(
            paths,
            [
                ("/w/a.txt", true),
                ("/w/a.txt", true),
                ("/w/a.txt", false),
                ("/w/sub/b.txt", true),
                ("/w/sub/b.txt", false),
            ]
        );
    }

    /// A file written through `File` and `OpenOptions` is in the tree once
    /// dropped, appends go to its end, and `canonicalize` finds it.
    #[test]
    fn files_written_through_handles_reach_the_tree() {
        let path = Path::new("/handles/log.txt");
        {
            let mut file = File::create(path).unwrap();
            file.write_all(b"one\n").unwrap();
        }
        {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            file.write_all(b"two\n").unwrap();
        }
        assert_eq!(read(path).unwrap(), b"one\ntwo\n");
        let mut text = String::new();
        let file = File::open(path).unwrap();
        (&file).read_to_string(&mut text).unwrap();
        assert_eq!(text, "one\ntwo\n");
        assert_eq!(canonicalize("/handles/../handles/log.txt").unwrap(), path);
        assert!(
            OpenOptions::new()
                .write(true)
                .open("/handles/missing")
                .is_err()
        );
        assert!(File::create_new(path).is_err());
        assert_eq!(copy(path, "/handles/copy.txt").unwrap(), 8);
    }
}
