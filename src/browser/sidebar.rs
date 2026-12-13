// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::storage::{Op, Outcome};
use std::time::Duration;

#[derive(Clone, PartialEq)]
pub enum Target {
    Folder(PathBuf),
    Favorite(PathBuf),
    Trash,
    Device(String),
}
pub struct Row {
    pub group: &'static str,
    pub name: String,
    pub target: Target,
}
pub enum Change {
    Add,
    Remove,
    Rename,
    Label(String),
    Move(bool),
}
pub enum Command {
    Bookmark(PathBuf, Change),
    Device(String, Op),
    ConfirmEject(String),
    Location(PathBuf),
}
pub struct Sidebar {
    pub open: bool,
    pub animation: Option<Instant>,
    pub index: usize,
    pub rows: Vec<Row>,
    pub file: PathBuf,
}
impl Default for Sidebar {
    fn default() -> Self {
        Self {
            open: false,
            animation: None,
            index: 0,
            rows: vec![],
            file: glib::user_config_dir().join("gtk-3.0/bookmarks"),
        }
    }
}
fn bookmark(line: &str) -> Option<(PathBuf, String)> {
    let (uri, label) = line.split_once(' ').unwrap_or((line, ""));
    if !uri.starts_with("file:///") {
        return None;
    }
    let path = gio::File::for_uri(uri).path()?;
    let name = if label.is_empty() {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    } else {
        label.to_owned()
    };
    Some((path, name))
}
impl Sidebar {
    pub fn current(&self) -> Option<&Row> {
        self.rows.get(self.index)
    }
    fn set(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.animation = Some(Instant::now());
        }
    }
    pub fn fraction(&self) -> f32 {
        let t = self
            .animation
            .map(|at| (at.elapsed().as_secs_f32() / 0.14).min(1.))
            .unwrap_or(1.);
        if self.open {
            1. - (1. - t).powi(2)
        } else {
            (1. - t).powi(2)
        }
    }
    fn read(&self) -> std::io::Result<String> {
        match fs::read_to_string(&self.file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            r => r,
        }
    }
    pub fn contains(&self, path: &Path) -> bool {
        self.read()
            .unwrap_or_default()
            .lines()
            .filter_map(bookmark)
            .any(|(p, _)| p == path)
    }
    fn update(&self, path: &Path, change: Change) -> Result {
        let text = self.read()?;
        let mut lines: Vec<_> = text.lines().map(String::from).collect();
        let uri = gio::File::for_path(path).uri();
        let indices: Vec<_> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, s)| bookmark(s).map(|(p, _)| (i, p)))
            .collect();
        let pos = indices.iter().position(|(_, p)| p == path);
        if let Some(pos) = pos {
            let i = indices[pos].0;
            match change {
                Change::Label(s) => {
                    lines[i] = format!("{} {}", uri, s.replace(['\n', '\r'], " ").trim())
                        .trim_end()
                        .into()
                }
                Change::Remove => {
                    lines.remove(i);
                }
                Change::Move(up) => {
                    if let Some((other, _)) = pos
                        .checked_add_signed(if up { -1 } else { 1 })
                        .and_then(|j| indices.get(j))
                    {
                        lines.swap(i, *other)
                    }
                }
                _ => return Ok(()),
            }
        } else if matches!(change, Change::Add) {
            lines.push(uri.into())
        } else {
            return Ok(());
        }
        let dir = self.file.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        for line in lines {
            writeln!(tmp, "{line}")?
        }
        tmp.as_file().sync_all()?;
        tmp.persist(&self.file)?;
        Ok(())
    }
}
impl Browser {
    fn rebuild_sidebar(&mut self) {
        use glib::UserDirectory::*;
        let l = self.locale;
        let s = &mut self.sidebar;
        let selected = s.current().map(|r| r.target.clone());
        let group = l.text("Places", "Места", "Lugares");
        let mut rows = vec![Row {
            group,
            name: l.text("Home", "Домой", "Inicio").into(),
            target: Target::Folder(self.home.clone()),
        }];
        for (key, name) in [
            (Downloads, "Downloads"),
            (Documents, "Documents"),
            (Pictures, "Pictures"),
            (Music, "Music"),
            (Videos, "Videos"),
            (Desktop, "Desktop"),
            (PublicShare, "Public"),
            (Templates, "Templates"),
        ] {
            let p = glib::user_special_dir(key).unwrap_or_else(|| self.home.join(name));
            if p.is_dir()
                && !rows
                    .iter()
                    .any(|r| matches!(&r.target,Target::Folder(f) if *f==p))
            {
                rows.push(Row {
                    group,
                    name: p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    target: Target::Folder(p),
                });
            }
        }
        rows.push(Row {
            group,
            name: l.text("Trash", "Корзина", "Papelera").into(),
            target: Target::Trash,
        });
        rows.push(Row {
            group,
            name: l
                .text(
                    "File system /",
                    "Файловая система /",
                    "Sistema de archivos /",
                )
                .into(),
            target: Target::Folder("/".into()),
        });
        for (p, name) in s.read().unwrap_or_default().lines().filter_map(bookmark) {
            rows.push(Row {
                group: l.text("Favorites", "Избранное", "Favoritos"),
                name,
                target: Target::Favorite(p),
            });
        }
        for d in &self.storage.media {
            let state = if d.mounted { "+" } else { "–" };
            let kind = if d.mtp.is_some() { "MTP" } else { "USB" };
            rows.push(Row {
                group: l.text("Devices", "Устройства", "Dispositivos"),
                name: format!("{state} {kind}  {}", d.name),
                target: Target::Device(d.id.clone()),
            });
        }
        s.index = rows
            .iter()
            .position(|r| Some(&r.target) == selected.as_ref())
            .unwrap_or(s.index.min(rows.len() - 1));
        s.rows = rows;
    }
    pub(super) fn open_sidebar(&mut self) {
        self.storage.refresh();
        self.rebuild_sidebar();
        self.sidebar.set(true);
    }
    pub(super) fn sidebar_input(&mut self, key: Key) -> Result {
        let s = &mut self.sidebar;
        let l = self.locale;
        let Some(row) = s.current() else {
            return Ok(());
        };
        let title = row.name.clone();
        let target = row.target.clone();
        match key {
            Key::Right | Key::Esc | Key::Soft(4) => s.set(false),
            Key::Soft(3) => self.open_sidebar(),
            Key::Enter | Key::Soft(0) => match target {
                Target::Device(id) => self.command(Command::Device(id, Op::Open))?,
                Target::Trash => self.act(Action::Trash)?,
                Target::Favorite(p) | Target::Folder(p) => self.open_place(p)?,
            },
            Key::Soft(2) => {
                if let Target::Device(id) = target {
                    if let Some(op) = self.storage.get(&id).and_then(|m| m.toggle()) {
                        self.command(Command::Device(id, op))?
                    }
                }
            }
            Key::Soft(1) => {
                let mut rows = Vec::new();
                let mut add = |name: &str, c| rows.push((name.to_owned(), Action::Side(c)));
                match target {
                    Target::Device(id) => {
                        let Some(d) = self.storage.get(&id) else {
                            return Ok(());
                        };
                        add(
                            l.text("Properties", "Свойства", "Propiedades"),
                            Command::Device(id.clone(), Op::Details),
                        );
                        if let Some(op) = d.toggle() {
                            add(
                                if op == Op::Mount {
                                    l.text("Mount", "Подключить", "Montar")
                                } else {
                                    l.text("Unmount", "Отключить", "Desmontar")
                                },
                                Command::Device(id.clone(), op),
                            )
                        }
                        if d.can_eject() {
                            add(
                                l.text(
                                    "Safely eject drive",
                                    "Безопасно извлечь диск",
                                    "Expulsar unidad",
                                ),
                                Command::ConfirmEject(id),
                            )
                        }
                    }
                    Target::Favorite(p) => {
                        for (name, change) in [
                            (
                                l.text(
                                    "Rename bookmark",
                                    "Переименовать закладку",
                                    "Renombrar favorito",
                                ),
                                Change::Rename,
                            ),
                            (l.text("Move up", "Поднять", "Subir"), Change::Move(true)),
                            (
                                l.text("Move down", "Опустить", "Bajar"),
                                Change::Move(false),
                            ),
                            (
                                l.text(
                                    "Remove from favorites",
                                    "Убрать из избранного",
                                    "Quitar de favoritos",
                                ),
                                Change::Remove,
                            ),
                        ] {
                            add(name, Command::Bookmark(p.clone(), change));
                        }
                        add(l.text("Location", "Путь", "Ruta"), Command::Location(p));
                    }
                    Target::Folder(p) => {
                        add(l.text("Location", "Путь", "Ruta"), Command::Location(p))
                    }
                    Target::Trash => return self.act(Action::Trash),
                }
                self.menu(&title, rows);
            }
            _ => navigate(&mut s.index, s.rows.len(), key),
        }
        Ok(())
    }
    fn open_place(&mut self, p: PathBuf) -> Result {
        self.act(Action::Go(p))?;
        self.sidebar.set(false);
        Ok(())
    }
    fn outcome(&mut self, result: std::result::Result<Outcome, String>) -> Result {
        match result? {
            Outcome::Info(text) => self.msg(text),
            Outcome::Open(p) => self.open_place(p)?,
            Outcome::Changed => self.rebuild_sidebar(),
        }
        Ok(())
    }
    pub(super) fn command(&mut self, c: Command) -> Result {
        match c {
            Command::Location(p) => self.msg(p.display().to_string()),
            Command::ConfirmEject(id) => {
                let name = self
                    .storage
                    .get(&id)
                    .map(|d| d.name.as_str())
                    .unwrap_or_default();
                self.dialog = Dialog::Confirm(
                    format!(
                        "{}\n{name}",
                        self.tr(
                            "Eject entire drive?",
                            "Извлечь весь диск?",
                            "¿Expulsar la unidad?"
                        )
                    ),
                    Action::Side(Command::Device(id, Op::Eject)),
                );
            }
            Command::Device(id, op) => {
                if let Some(out) = self.storage.start(&id, op, self.locale)? {
                    self.outcome(Ok(out))?
                }
            }
            Command::Bookmark(p, Change::Rename) => {
                if let Some(row) = self.sidebar.current() {
                    self.dialog = Dialog::Edit(Edit::Bookmark(p), TextInput::new(&row.name, 96))
                }
            }
            Command::Bookmark(p, change) => {
                self.sidebar.update(&p, change)?;
                self.rebuild_sidebar();
                self.status = self
                    .tr(
                        "Favorites updated",
                        "Избранное обновлено",
                        "Favoritos actualizados",
                    )
                    .into();
            }
        }
        Ok(())
    }
    pub(super) fn removed(&mut self, path: &Path) {
        let mut affected = false;
        if self
            .clip
            .as_ref()
            .is_some_and(|(files, _)| files.iter().any(|p| p.starts_with(path)))
        {
            self.clip = None;
            affected = true
        }
        for i in 0..2 {
            if self.listings[i]
                .as_ref()
                .is_some_and(|l| l.path.starts_with(path))
            {
                self.listings[i] = None;
                affected = true
            }
            if self.panes[i].dir.starts_with(path) {
                affected = true;
                self.panes[i] = Pane::new(self.home.clone());
                let _ = self.load(i, &self.home.clone());
            }
        }
        if affected {
            if let Some(j) = &self.job {
                j.cancel.store(true, Ordering::Relaxed)
            }
            self.reply = None;
            self.dialog = Dialog::List;
            self.status = self
                .tr(
                    "Device disconnected",
                    "Устройство отключено",
                    "Dispositivo desconectado",
                )
                .into();
        }
    }
    pub(super) fn poll_sidebar(&mut self) -> bool {
        let mut dirty = false;
        if let Some(at) = self.sidebar.animation {
            dirty = true;
            if at.elapsed() >= Duration::from_millis(140) {
                self.sidebar.animation = None
            }
        }
        if let Some(lost) = self.storage.changes() {
            for path in lost {
                self.removed(&path)
            }
            if self.sidebar.open {
                self.rebuild_sidebar()
            }
            dirty = true;
        }
        if let Some(result) = self.storage.result(self.locale) {
            if let Err(e) = self.outcome(result) {
                self.msg(e.to_string())
            }
            dirty = true;
        }
        dirty
    }
}
