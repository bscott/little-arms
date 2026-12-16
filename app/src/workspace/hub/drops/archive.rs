//! Rex needs file and byte totals before issuing an upload ticket. Inspect
//! first, then stream only the inspected files through a bounded queue.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

struct Entry {
    source: PathBuf,
    dest: PathBuf,
    meta: Metadata,
}

pub(super) struct Tree {
    pub name: String,
    pub bytes: u64,
    entries: Vec<Entry>,
}

const INVALID: &str = "Drop regular files or folders without symbolic links or special files.";
const UNREADABLE: &str = "Could not read the dropped file or folder.";

// Rex's fs API can replace names. Never give it the original basename.
// Keep the extension for tools that identify files by it.
fn unique_name(path: &Path) -> Result<String, &'static str> {
    let mut nonce = [0u8; 16];
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut nonce)).map_err(|_| UNREADABLE)?;
    let stem = path.file_stem().and_then(|x| x.to_str()).ok_or(INVALID)?;
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
    let ext = if ext.len() <= 32 { ext } else { "" };
    let mut length = stem.len().min(255 - 34 - ext.len());
    while !stem.is_char_boundary(length) { length -= 1; }
    let dot = if ext.is_empty() { "" } else { "." };
    Ok(format!("{}-{:032x}{dot}{ext}", &stem[..length], u128::from_ne_bytes(nonce)))
}

// Re-opening a path must never follow a link or upload another inode
// substituted after the directory walk. O_NONBLOCK also protects against a
// regular file being replaced with a pipe before the open.
fn checked_open(path: &Path, old: &Metadata) -> io::Result<File> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    let now = file.metadata()?;
    if (old.dev(), old.ino(), old.len(), old.ctime(), old.ctime_nsec()) !=
       (now.dev(), now.ino(), now.len(), now.ctime(), now.ctime_nsec()) {
        return Err(io::Error::other("Dropped file changed"));
    }
    Ok(file)
}

impl Tree {
    pub fn scan(path: String, alive: &mpsc::Sender<Vec<u8>>) -> Result<Self, &'static str> {
        let name = unique_name(Path::new(&path))?;
        let mut tree = Self { name: name.clone(), bytes: 0, entries: vec![] };
        let meta = fs::symlink_metadata(&path).map_err(|_| UNREADABLE)?;
        let mut pending = vec![(PathBuf::from(path), PathBuf::from(name), meta)];
        while let Some((source, dest, meta)) = pending.pop() {
            if alive.is_closed() { return Err("Cancelled"); }
            if meta.is_dir() {
                use std::os::fd::AsRawFd;
                let directory = checked_open(&source, &meta).map_err(|_| UNREADABLE)?;
                let dir = fs::read_dir(format!("/proc/self/fd/{}", directory.as_raw_fd())).map_err(|_| UNREADABLE)?;
                for child in dir {
                    if alive.is_closed() { return Err("Cancelled"); }
                    if tree.entries.len() + pending.len() >= 65_535 {
                        return Err("Drop fewer than 65,536 files and folders at once.");
                    }
                    let child = child.map_err(|_| UNREADABLE)?;
                    let file_name = child.file_name();
                    let name = file_name.to_str().ok_or(INVALID)?;
                    if name.contains('\\') || name.chars().any(char::is_control) {
                        return Err("The folder contains an unsupported filename.");
                    }
                    // Read metadata through the inspected directory, while
                    // it is still open. A renamed parent cannot substitute
                    // its replacement's children in our pending list.
                    let meta = child.metadata().map_err(|_| UNREADABLE)?;
                    pending.push((source.join(name), dest.join(name), meta));
                }
            } else if meta.is_file() {
                tree.bytes = tree.bytes.checked_add(meta.len()).ok_or("The dropped folder is too large.")?;
            } else {
                return Err(INVALID);
            }
            tree.entries.push(Entry { source, dest, meta });
        }
        Ok(tree)
    }

    pub fn count(&self) -> usize { self.entries.len() }

    pub fn write(self, tx: mpsc::Sender<Vec<u8>>, progress: impl FnMut(i32)) {
        let writer = Chunks { tx, progress, sent: 0, total: self.bytes, percent: 0 };
        let mut out = BufWriter::with_capacity(64 * 1024, writer);
        if self.encode(&mut out).is_ok() && out.flush().is_ok() {
            // Empty is the commit marker. A failed producer only drops tx.
            let _ = out.get_ref().tx.blocking_send(Vec::new());
        }
    }

    fn encode(self, out: impl Write) -> io::Result<()> {
        let mut tar = tar::Builder::new(out);
        for entry in self.entries {
            let mut header = tar::Header::new_ustar();
            let is_dir = entry.meta.is_dir();
            header.set_entry_type(if is_dir { tar::EntryType::Directory } else { tar::EntryType::Regular });
            header.set_mode(if is_dir || entry.meta.mode() & 0o100 != 0 { 0o700 } else { 0o600 });
            header.set_mtime(entry.meta.mtime().max(0) as u64);
            header.set_size(if is_dir { 0 } else { entry.meta.len() });
            if header.set_path(&entry.dest).is_err() {
                tar.append_pax_extensions([("path", entry.dest.as_os_str().as_encoded_bytes())])?;
                header.set_path("file")?;
            }
            header.set_cksum();
            if is_dir {
                tar.append(&header, io::empty())?;
            } else {
                let mut source = checked_open(&entry.source, &entry.meta)?.take(entry.meta.len());
                tar.append(&header, &mut source)?;
                if source.limit() != 0 { return Err(io::Error::other("Dropped file truncated")); }
            }
        }
        tar.finish()
    }
}

struct Chunks<F> {
    tx: mpsc::Sender<Vec<u8>>,
    progress: F,
    sent: u64,
    total: u64,
    percent: i32,
}

impl<F: FnMut(i32)> Write for Chunks<F> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() { return Ok(0); }
        let size = buf.len().min(64 * 1024);
        self.tx.blocking_send(buf[..size].to_vec()).map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.sent += size as u64;
        // The queue contains tar headers too. Never report completion until
        // the server has confirmed the commit.
        let percent = (self.sent.saturating_mul(100) / self.total.max(1)).min(99) as i32;
        if percent != self.percent {
            self.percent = percent;
            (self.progress)(percent);
        }
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(unique_name(Path::new("little-arms-drop")).unwrap());
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn preserves_folders_and_long_names_under_fresh_root() {
        let fixture = Fixture::new();
        let folder = fixture.0.join("new folder");
        fs::create_dir(&folder).unwrap();
        let file = "文".repeat(80);
        fs::write(folder.join(&file), b"some data").unwrap();
        let (tx, _rx) = mpsc::channel(1);
        let tree = Tree::scan(folder.display().to_string(), &tx).unwrap();
        let name = tree.name.clone();
        assert!(name.starts_with("new folder-"));
        assert_ne!(name, unique_name(&folder).unwrap());
        assert_eq!((tree.count(), tree.bytes), (2, 9));
        let mut data = vec![];
        tree.encode(&mut data).unwrap();
        let mut tar = tar::Archive::new(&data[..]);
        let mut entries = tar.entries().unwrap();
        assert!(entries.next().unwrap().unwrap().header().entry_type().is_dir());
        let mut entry = entries.next().unwrap().unwrap();
        assert_eq!(entry.path().unwrap().as_ref(), Path::new(&name).join(file));
        let mut contents = String::new();
        entry.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "some data");
        assert!(entries.next().is_none());
    }

    #[test]
    fn a_swapped_symlink_or_stopped_reader_never_sends_the_commit_marker() {
        let fixture = Fixture::new();
        let path = fixture.0.join("file.txt");
        fs::write(&path, b"before").unwrap();
        let (tx, mut rx) = mpsc::channel(4);
        let tree = Tree::scan(path.display().to_string(), &tx).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(fixture.0.join("other"), b"replacement").unwrap();
        std::os::unix::fs::symlink("other", &path).unwrap();
        assert!(Tree::scan(fixture.0.display().to_string(), &tx).is_err());
        tree.write(tx, |_| {});
        while let Some(bytes) = rx.blocking_recv() { assert!(!bytes.is_empty()); }
        let (tx, rx) = mpsc::channel(1);
        drop(rx);
        assert!(Tree::scan(fixture.0.display().to_string(), &tx).is_err());
    }
}
