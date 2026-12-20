// SPDX-License-Identifier: GPL-3.0-or-later
//! Restricted Files view for the session's XDG portal. The document portal
//! alone exports the chosen paths. This view never opens or writes a document.
use crate::{
    browser::Key,
    pane::{Entry, Pane, Sort},
};
use alcard_l10n::{tr, Locale};
use alcard_ui::dialog::TextInput;
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
mod paint;
#[cfg(test)]
mod tests;

// --portal-dialog-v1 uses JSON on inherited file descriptors. Paths are
// byte arrays because the portal permits non-UTF-8 filenames.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
enum Mode {
    Open,
    Directory,
    Save,
    SaveFiles,
}
#[derive(Deserialize)]
pub struct Request {
    app: String,
    title: String,
    mode: Mode,
    multiple: bool,
    folder: Vec<u8>,
    name: String,
    files: Vec<Vec<u8>>,
}
enum Screen {
    Browse,
    Filter(TextInput, String, Option<PathBuf>),
    Name,
    Replace(PathBuf),
    SaveSet(Vec<PathBuf>, usize),
}
pub struct Picker {
    request: Request,
    locale: Locale,
    pane: Pane,
    marked: BTreeSet<PathBuf>,
    screen: Screen,
    name: TextInput,
    error: String,
    pub exit: bool,
    pub selection: Option<Vec<Vec<u8>>>,
}
fn component(name: &OsStr) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.as_bytes().iter().any(|b| matches!(b, b'/' | 0))
}
fn visible(s: &OsStr) -> String {
    s.to_string_lossy()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                '�'
            } else {
                c
            }
        })
        .collect()
}
// SaveFiles returns unoccupied names without modifying the filesystem.
pub(super) fn save_names(folder: &Path, names: &[Vec<u8>]) -> io::Result<Vec<PathBuf>> {
    let mut selected = Vec::new();
    for raw in names {
        let original = Path::new(OsStr::from_bytes(raw));
        if !component(original.as_os_str()) {
            return Err(io::Error::other("Invalid basename"));
        }
        let mut path = folder.join(original);
        let mut n = 1;
        loop {
            match fs::symlink_metadata(&path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound && !selected.contains(&path) => break,
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut name = original.file_stem().unwrap_or_default().to_owned();
            name.push(format!(" ({n})"));
            if let Some(ext) = original.extension() {
                name.push(".");
                name.push(ext);
            }
            path = folder.join(name);
            n += 1;
        }
        selected.push(path);
    }
    Ok(selected)
}

impl Picker {
    pub fn new(mut request: Request, locale: Locale) -> io::Result<Self> {
        let folder = PathBuf::from(OsString::from_vec(std::mem::take(&mut request.folder)));
        request.multiple &= matches!(request.mode, Mode::Open | Mode::Directory);
        let mut p = Self {
            name: TextInput::new(&request.name, 255),
            request,
            locale,
            pane: Pane::new(folder.clone()),
            marked: BTreeSet::new(),
            screen: Screen::Browse,
            error: String::new(),
            exit: false,
            selection: None,
        };
        if let Err(err) = p.enter(&folder) {
            p.enter(&PathBuf::from(std::env::var_os("HOME").ok_or(err)?))?;
        }
        Ok(p)
    }
    fn enter(&mut self, path: &Path) -> io::Result<()> {
        let dir = path.canonicalize()?;
        let mut pane = Pane::new(dir.clone());
        pane.list(&dir, true, Sort::Name)?;
        let files = matches!(self.request.mode, Mode::Open | Mode::Save);
        pane.entries
            .retain(|e| e.folder || (files && e.path.is_file()));
        if dir.parent().is_some() {
            pane.entries.insert(
                0,
                Entry {
                    path: dir.join(".."),
                    name: "..".into(),
                    folder: true,
                    link: false,
                    size: 0,
                    date: None,
                },
            );
        }
        pane.filter(None);
        self.pane = pane;
        Ok(())
    }
    fn markable(&self) -> bool {
        self.request.multiple
            && self.pane.selected().is_some_and(|e| {
                e.name != ".." && e.folder == (self.request.mode == Mode::Directory)
            })
    }
    fn accept(&mut self) -> io::Result<Option<Vec<PathBuf>>> {
        if !self.marked.is_empty() {
            return Ok(Some(self.marked.iter().cloned().collect()));
        }
        match self.request.mode {
            Mode::Directory => return Ok(Some(vec![self.pane.dir.clone()])),
            Mode::Open => {
                return Ok(self
                    .pane
                    .selected_path()
                    .filter(|p| p.is_file())
                    .map(|p| vec![p]))
            }
            Mode::Save => self.screen = Screen::Name,
            Mode::SaveFiles => {
                self.screen = Screen::SaveSet(save_names(&self.pane.dir, &self.request.files)?, 0)
            }
        }
        Ok(None)
    }
    // Keep confirmation available even with a folder highlighted or no
    // matches after filtering. Right still opens a folder across selections.
    fn confirming(&self) -> bool {
        !self.marked.is_empty() || matches!(self.request.mode, Mode::Directory | Mode::SaveFiles)
    }
    fn browse(&mut self, key: Key) -> io::Result<Option<Vec<PathBuf>>> {
        let last = self.pane.visible.len().saturating_sub(1);
        match key {
            Key::Esc | Key::Soft(4) => self.cancel(),
            Key::Up => self.pane.index = self.pane.index.saturating_sub(1),
            Key::Down => self.pane.index = (self.pane.index + 1).min(last),
            Key::Home => self.pane.index = 0,
            Key::End => self.pane.index = last,
            Key::Left | Key::Erase => self.enter(&self.pane.dir.join(".."))?,
            Key::Soft(1) if self.markable() => {
                if let Some(path) = self.pane.selected_path() {
                    if !self.marked.remove(&path) {
                        self.marked.insert(path);
                    }
                }
            }
            Key::Enter | Key::Soft(0) if self.confirming() => return self.accept(),
            Key::Soft(2) if self.request.mode == Mode::Save => return self.accept(),
            Key::Soft(2) if self.confirming() => {
                if let Some(e) = self.pane.selected().filter(|e| e.folder) {
                    self.enter(&e.path.clone())?;
                }
            }
            Key::Soft(3) => {
                self.screen = Screen::Filter(
                    TextInput::new(&self.pane.query, 255),
                    self.pane.query.clone(),
                    self.pane.selected_path(),
                )
            }
            Key::Enter | Key::Soft(0) | Key::Right => {
                if let Some(e) = self.pane.selected() {
                    if e.folder {
                        self.enter(&e.path.clone())?;
                    } else if key != Key::Right {
                        if self.request.mode == Mode::Save {
                            self.name = TextInput::new(&e.name, 255);
                        }
                        return self.accept();
                    }
                }
            }
            _ => {}
        }
        Ok(None)
    }
    fn save(&mut self) -> io::Result<Option<Vec<PathBuf>>> {
        let name = self.name.value();
        if !component(name.as_ref()) || name.len() > 255 {
            return Err(io::Error::other(tr(self.locale, "fp.bad_name")));
        }
        let path = self.pane.dir.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {
                self.screen = Screen::Replace(path);
                Ok(None)
            }
            Ok(_) => Err(io::Error::other(tr(self.locale, "fp.bad_target"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Some(vec![path])),
            Err(e) => Err(e),
        }
    }
    pub fn editing(&self) -> bool {
        matches!(self.screen, Screen::Filter(..) | Screen::Name)
    }
    pub fn cancel(&mut self) {
        self.exit = true;
        self.selection = None;
    }
    fn step(&mut self, key: Key) -> io::Result<Option<Vec<PathBuf>>> {
        match &mut self.screen {
            Screen::Browse => return self.browse(key),
            Screen::Name => match key {
                Key::Esc => self.screen = Screen::Browse,
                Key::Enter => return self.save(),
                _ => edit(&mut self.name, key),
            },
            Screen::Filter(field, original, selected) => match key {
                Key::Esc => {
                    self.pane.query = original.clone();
                    self.pane.filter(selected.as_deref());
                    self.screen = Screen::Browse;
                }
                Key::Enter => self.screen = Screen::Browse,
                _ => {
                    edit(field, key);
                    self.pane.query = field.value().into();
                    self.pane.filter(selected.as_deref());
                }
            },
            Screen::Replace(path) => match key {
                Key::Enter | Key::Soft(0) => {
                    if !fs::symlink_metadata(&*path)?.is_file() {
                        return Err(io::Error::other(tr(self.locale, "fp.bad_target")));
                    }
                    return Ok(Some(vec![path.clone()]));
                }
                Key::Esc | Key::Soft(4) => self.screen = Screen::Name,
                _ => {}
            },
            Screen::SaveSet(paths, index) => match key {
                Key::Enter | Key::Soft(0) => {
                    let current = save_names(&self.pane.dir, &self.request.files)?;
                    if current == *paths {
                        return Ok(Some(current));
                    }
                    *paths = current;
                    return Err(io::Error::other(self.locale.text(
                        "Names changed. Review again",
                        "Имена изменились. Проверьте ещё раз",
                        "Los nombres cambiaron. Revise",
                    )));
                }
                Key::Esc | Key::Soft(4) => self.screen = Screen::Browse,
                Key::Down => *index = (*index + 1).min(paths.len().saturating_sub(1)),
                Key::Up => *index = index.saturating_sub(1),
                _ => {}
            },
        }
        Ok(None)
    }
    pub fn input(&mut self, key: Key) {
        self.error.clear();
        match self.step(key) {
            Ok(Some(paths)) => {
                let valid = paths.iter().all(|p| match self.request.mode {
                    Mode::Open => p.is_file(),
                    Mode::Directory => p.is_dir(),
                    _ => true,
                });
                if valid {
                    self.selection = Some(
                        paths
                            .into_iter()
                            .map(|p| p.into_os_string().into_vec())
                            .collect(),
                    );
                    self.exit = true;
                } else {
                    self.error = tr(self.locale, "fp.bad_target").into();
                    self.marked.retain(|p| p.exists());
                }
            }
            Ok(None) => {}
            Err(e) => self.error = e.to_string(),
        }
    }
}
fn edit(input: &mut TextInput, key: Key) {
    match key {
        Key::Text(c) if c != '/' => input.insert(&c.to_string()),
        Key::Left => input.left(),
        Key::Right => input.right(),
        Key::Home => input.home(),
        Key::End => input.end(),
        Key::Clear => input.clear(),
        Key::Erase => input.backspace(),
        Key::Delete => input.delete(),
        _ => false,
    };
}
