// SPDX-License-Identifier: GPL-3.0-or-later
use rustix::fs::{renameat_with, RenameFlags, CWD};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::{symlink, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Instant,
};

pub fn rename_new(src: &Path, dst: &Path) -> io::Result<()> {
    renameat_with(CWD, src, CWD, dst, RenameFlags::NOREPLACE).map_err(Into::into)
}
pub fn child(dir: &Path, name: &str) -> io::Result<PathBuf> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(dir.join(name))
}
#[derive(Clone, Copy)]
pub enum Conflict {
    Skip,
    Keep,
    Replace,
    Cancel,
}
pub enum Event {
    Conflict(PathBuf, bool, mpsc::Sender<Conflict>),
    Progress(PathBuf, u64),
    Done(PathBuf),
    Skipped,
    Finished(Result<(), String>),
}
pub struct Job {
    pub moving: bool,
    pub rx: mpsc::Receiver<Event>,
    pub cancel: Arc<AtomicBool>,
}
struct Worker {
    roots: Vec<(PathBuf, String)>,
    tx: mpsc::Sender<Event>,
    cancel: Arc<AtomicBool>,
    posix_mode: bool,
    bytes: u64,
    last: Instant,
}
pub enum Task {
    Paste { dir: PathBuf, cut: bool },
    Trash,
    Erase,
}
#[cfg(test)]
pub fn start(files: Vec<PathBuf>, task: Task) -> Job {
    start_on(files, task, vec![])
}
pub fn start_on(files: Vec<PathBuf>, task: Task, roots: Vec<(PathBuf, String)>) -> Job {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut worker = Worker {
        roots,
        tx,
        cancel: cancel.clone(),
        posix_mode: true,
        bytes: 0,
        last: Instant::now(),
    };
    let moving = matches!(task, Task::Paste { cut: true, .. });
    thread::spawn(move || {
        let result = files.iter().try_for_each(|src| -> Result<(), String> {
            worker.check().map_err(|e| e.to_string())?;
            let _ = worker.tx.send(Event::Progress(src.clone(), worker.bytes));
            let done = match &task {
                Task::Paste { dir, cut } => worker.paste(src, dir, *cut).map_err(|e| e.to_string()),
                Task::Trash => trash::delete(src).map(|_| true).map_err(|e| e.to_string()),
                Task::Erase => fs::symlink_metadata(src)
                    .and_then(|m| {
                        if m.is_dir() {
                            fs::remove_dir_all(src)
                        } else {
                            fs::remove_file(src)
                        }
                    })
                    .map(|_| true)
                    .map_err(|e| e.to_string()),
            }
            .map_err(|e| format!("{}\n{e}", src.display()))?;
            let _ = worker.tx.send(if done {
                Event::Done(src.clone())
            } else {
                Event::Skipped
            });
            Ok(())
        });
        let _ = worker.tx.send(Event::Finished(result));
    });
    Job { rx, cancel, moving }
}
fn present(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn alternate(dst: &Path) -> io::Result<PathBuf> {
    let stem = dst.file_stem().unwrap_or_default();
    let ext = dst.extension();
    for n in 2.. {
        let mut name = stem.to_owned();
        name.push(format!(" ({n})"));
        if let Some(ext) = ext {
            name.push(".");
            name.push(ext);
        }
        let dest = dst.with_file_name(name);
        if !present(&dest)? {
            return Ok(dest);
        }
    }
    unreachable!()
}
#[derive(PartialEq, Eq)]
struct Stamp(u64, u64, u64, i64, i64, i64, i64);
fn stamp(m: &fs::Metadata) -> Stamp {
    Stamp(
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    )
}
struct Copied {
    path: PathBuf,
    stamp: Stamp,
    directory: bool,
}
impl Worker {
    fn remote(&self, path: &Path) -> Option<gio::File> {
        use gio::prelude::*;
        self.roots.iter().find_map(|(root, uri)| {
            let rel = path.strip_prefix(root).ok()?;
            Some(gio::File::for_uri(uri).resolve_relative_path(rel))
        })
    }
    fn copy_mtp(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        use gio::prelude::*;
        self.check()?;
        let m = fs::symlink_metadata(src)?;
        let target = self.remote(dst).unwrap_or_else(|| gio::File::for_path(dst));
        if m.is_dir() {
            target
                .make_directory(gio::Cancellable::NONE)
                .map_err(io::Error::other)?;
            for child in fs::read_dir(src)? {
                let child = child?;
                self.copy_mtp(&child.path(), &dst.join(child.file_name()))?;
            }
        } else if m.is_file() {
            let source = self.remote(src).unwrap_or_else(|| gio::File::for_path(src));
            let cancel = gio::Cancellable::new();
            source
                .copy(
                    &target,
                    gio::FileCopyFlags::NOFOLLOW_SYMLINKS
                        | gio::FileCopyFlags::TARGET_DEFAULT_PERMS,
                    Some(&cancel),
                    Some(&mut |n, _| {
                        if self.cancel.load(Ordering::Relaxed) {
                            cancel.cancel()
                        }
                        if self.last.elapsed().as_millis() >= 150 {
                            let _ = self
                                .tx
                                .send(Event::Progress(src.into(), self.bytes + n.max(0) as u64));
                            self.last = Instant::now();
                        }
                    }),
                )
                .map_err(io::Error::other)?;
            self.bytes += m.len();
        } else {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Ok(())
    }
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }
    fn paste(&mut self, src: &Path, dir: &Path, cut: bool) -> io::Result<bool> {
        let meta = fs::symlink_metadata(src)?;
        let dir = fs::canonicalize(dir)?;
        let mut dest = dir.join(src.file_name().ok_or(io::ErrorKind::InvalidInput)?);
        if meta.is_dir() && dir.starts_with(fs::canonicalize(src)?) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let remote_dest = self.remote(&dest).is_some();
        let remote = remote_dest || self.remote(src).is_some();
        if remote && cut {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut replace = false;
        if present(&dest)? {
            let target = fs::symlink_metadata(&dest)?;
            let same = (meta.dev(), meta.ino()) == (target.dev(), target.ino());
            if cut && same {
                return Ok(true);
            }
            let allowed = !remote && !same && !meta.is_dir() && !target.is_dir();
            let (tx, rx) = mpsc::channel();
            self.tx
                .send(Event::Conflict(dest.clone(), allowed, tx))
                .map_err(io::Error::other)?;
            match rx.recv().map_err(io::Error::other)? {
                Conflict::Skip => return Ok(false),
                Conflict::Cancel => return Err(io::ErrorKind::Interrupted.into()),
                Conflict::Replace if allowed => replace = true,
                Conflict::Keep => dest = alternate(&dest)?,
                _ => return Err(io::ErrorKind::InvalidInput.into()),
            }
        }
        self.check()?;
        // MTP has no POSIX staging directory, atomic replacement or chmod.
        if remote_dest {
            self.copy_mtp(src, &dest)?;
            return Ok(true);
        }
        let publish = |from: &Path| {
            if replace {
                fs::rename(from, &dest)
            } else {
                rename_new(from, &dest)
            }
        };
        if cut {
            match publish(src) {
                Ok(()) => return Ok(true),
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => return Err(e),
            }
        }
        // FAT and exFAT synthesize permissions from mount options.
        self.posix_mode =
            !rustix::fs::statfs(&dir).is_ok_and(|s| matches!(s.f_type as u32, 0x4d44 | 0x2011bab0));
        let stage = tempfile::Builder::new()
            .prefix(".alcard-files-")
            .tempdir_in(&dir)?;
        let payload = stage.path().join("item");
        let mut inventory = Vec::new();
        if remote {
            self.copy_mtp(src, &payload)?
        } else {
            self.copy(src, &payload, &mut inventory, cut)?
        }
        self.check()?;
        if cut {
            for item in &inventory {
                if stamp(&fs::symlink_metadata(&item.path)?) != item.stamp {
                    return Err(io::Error::other(format!(
                        "{}: source changed",
                        item.path.display()
                    )));
                }
            }
        }
        publish(&payload)?;
        if cut {
            for item in inventory {
                // Only remove the entries actually copied. New children keep their parent on the source.
                let m = fs::symlink_metadata(&item.path)?;
                if item.directory {
                    if (m.dev(), m.ino()) != (item.stamp.0, item.stamp.1) {
                        return Err(io::Error::other("source changed"));
                    }
                    fs::remove_dir(item.path)?;
                } else {
                    if stamp(&m) != item.stamp {
                        return Err(io::Error::other("source changed"));
                    }
                    fs::remove_file(item.path)?;
                }
            }
        }
        Ok(true)
    }
    fn copy(
        &mut self,
        src: &Path,
        dst: &Path,
        inventory: &mut Vec<Copied>,
        cut: bool,
    ) -> io::Result<()> {
        self.check()?;
        let m = fs::symlink_metadata(src)?;
        if m.file_type().is_symlink() {
            symlink(fs::read_link(src)?, dst)?;
        } else if m.is_dir() {
            fs::create_dir(dst)?;
            for entry in fs::read_dir(src)? {
                let entry = entry?;
                self.copy(&entry.path(), &dst.join(entry.file_name()), inventory, cut)?;
            }
            if self.posix_mode {
                fs::set_permissions(dst, fs::Permissions::from_mode(m.mode() & 0o777))?;
            }
        } else if m.is_file() {
            use std::os::unix::fs::OpenOptionsExt;
            let mut input = fs::OpenOptions::new()
                .read(true)
                .custom_flags(
                    rustix::fs::OFlags::NOFOLLOW.bits() as i32
                        | rustix::fs::OFlags::NONBLOCK.bits() as i32,
                )
                .open(src)?;
            if stamp(&input.metadata()?) != stamp(&m) {
                return Err(io::Error::other("source changed"));
            }
            let mut output = fs::File::create_new(dst)?;
            let mut buffer = vec![0; 128 * 1024];
            loop {
                self.check()?;
                let n = input.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                output.write_all(&buffer[..n])?;
                self.bytes += n as u64;
                if self.last.elapsed().as_millis() >= 150 {
                    let _ = self.tx.send(Event::Progress(src.to_owned(), self.bytes));
                    self.last = Instant::now();
                }
            }
            if self.posix_mode {
                output.set_permissions(fs::Permissions::from_mode(m.mode() & 0o777))?;
            }
            output.set_times(fs::FileTimes::new().set_modified(m.modified()?))?;
            output.sync_all()?;
        } else {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if stamp(&fs::symlink_metadata(src)?) != stamp(&m) {
            return Err(io::Error::other("source changed"));
        }
        if cut {
            inventory.push(Copied {
                path: src.to_owned(),
                stamp: stamp(&m),
                directory: m.is_dir(),
            });
        }
        Ok(())
    }
}
