// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{
    pane::{size, Pane, Sort},
    transfer::{self, Conflict, Event, Job, Task},
};
use alcard_l10n::Locale;
use alcard_ui::dialog::TextInput;
use gio::{glib, prelude::*};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, mpsc},
    time::{Instant, SystemTime},
};
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Soft(usize),
    Up,
    Down,
    Left,
    Right,
    Text(char),
    Erase,
    Delete,
    Home,
    End,
    Clear,
    Enter,
    Esc,
}
mod sidebar;
pub use sidebar::Target;
use sidebar::{Change, Command, Sidebar};
pub enum Action {
    Side(Command),
    Share,
    Copy,
    Cut,
    Paste,
    New,
    Rename,
    Delete,
    Erase,
    Properties,
    Multi,
    MarkAll,
    Places,
    Go(PathBuf),
    OpenWith,
    Launch(gio::AppInfo, PathBuf),
    Store(PathBuf),
    Trash,
    Restore(trash::TrashItem),
    Run(Task, Vec<PathBuf>),
    Answer(Conflict),
    Refresh,
}
pub enum Edit {
    Bookmark(PathBuf),
    Search(String, Option<PathBuf>),
    New,
    Rename(PathBuf),
}
pub enum Dialog {
    List,
    Menu(String, Vec<(String, Action)>, usize),
    Confirm(String, Action),
    Edit(Edit, TextInput),
    Message(String, usize),
}
struct Listing {
    path: PathBuf,
    result: mpsc::Receiver<std::io::Result<Pane>>,
}
pub struct Browser {
    listings: [Option<Listing>; 2],
    pub sidebar: Sidebar,
    pub storage: crate::storage::Storage,
    pub panes: [Pane; 2],
    pub tab: usize,
    pub settings_index: usize,
    pub dialog: Dialog,
    pub locale: Locale,
    pub status: String,
    pub job: Option<Job>,
    pub share: Option<crate::share::Share>,
    pub exit: bool,
    pub hidden: bool,
    pub sort: Sort,
    pub clip: Option<(Vec<PathBuf>, bool)>,
    pub reply: Option<mpsc::Sender<Conflict>>,
    home: PathBuf,
    config: PathBuf,
    stamps: [Option<SystemTime>; 2],
    checked: Instant,
    completed: usize,
    skipped: usize,
}
impl Browser {
    pub fn new(home: PathBuf, initial: Option<&Path>, locale: Locale) -> Result<Self> {
        let config = glib::user_config_dir().join("alcard-files/preferences");
        let prefs = fs::read_to_string(&config).unwrap_or_default();
        let mut s = Self {
            listings: [None, None],
            sidebar: Sidebar::default(),
            storage: Default::default(),
            panes: [Pane::new(home.clone()), Pane::new(home.clone())],
            tab: 0,
            settings_index: 0,
            dialog: Dialog::List,
            locale,
            status: String::new(),
            job: None,
            share: None,
            exit: false,
            hidden: prefs.lines().any(|x| x == "hidden=true"),
            sort: if prefs.lines().any(|x| x == "sort=size") {
                Sort::Size
            } else if prefs.lines().any(|x| x == "sort=date") {
                Sort::Date
            } else {
                Sort::Name
            },
            clip: None,
            reply: None,
            home: home.clone(),
            config,
            stamps: [None, None],
            checked: Instant::now(),
            completed: 0,
            skipped: 0,
        };
        for i in 0..2 {
            s.load(
                i,
                if i == 0 {
                    initial.unwrap_or(&home)
                } else {
                    &home
                },
            )?;
        }
        Ok(s)
    }
    fn load(&mut self, i: usize, path: &Path) -> Result {
        self.listings[i] = None;
        if self.storage.remote(path) {
            let mut pane = self.panes[i].clone();
            let (hidden, sort) = (self.hidden, self.sort);
            let path = path.to_owned();
            let (tx, result) = mpsc::channel();
            self.listings[i] = Some(Listing {
                path: path.clone(),
                result,
            });
            std::thread::spawn(move || {
                let _ = tx.send(pane.list(&path, hidden, sort).map(|_| pane));
            });
            return Ok(());
        }
        self.panes[i].list(path, self.hidden, self.sort)?;
        self.stamps[i] = fs::metadata(path)?.modified().ok();
        Ok(())
    }
    pub fn loading(&self) -> bool {
        self.listings.iter().any(Option::is_some)
    }
    fn poll_listings(&mut self) -> bool {
        let mut dirty = false;
        for i in 0..2 {
            let Some(list) = &self.listings[i] else {
                continue;
            };
            match list.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => continue,
                Ok(Ok(pane)) => self.panes[i] = pane,
                Ok(Err(e)) => self.msg(format!("MTP · {e}")),
                Err(_) => self.msg(self.tr(
                    "Cannot read folder",
                    "Не удалось прочитать папку",
                    "Error al leer la carpeta",
                )),
            }
            self.listings[i] = None;
            dirty = true;
        }
        dirty
    }
    fn refresh(&mut self) -> Result {
        for i in 0..2 {
            let dir = self.panes[i].dir.clone();
            if let Err(e) = self.load(i, &dir) {
                self.panes[i].entries.clear();
                self.panes[i].visible.clear();
                self.panes[i].marks.clear();
                if self.tab == i {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    pub fn tr(&self, en: &'static str, ru: &'static str, es: &'static str) -> &'static str {
        self.locale.text(en, ru, es)
    }
    pub fn editing(&self) -> bool {
        matches!(self.dialog, Dialog::Edit(..)) || self.foreground().is_some_and(|s| s.editing())
    }
    pub fn foreground(&self) -> Option<&crate::share::Share> {
        self.share.as_ref().filter(|s| !s.hidden)
    }
    pub fn request_close(&mut self) {
        if self.job.is_some() {
            return;
        }
        if let Some(share) = &mut self.share {
            share.hidden = false;
        } else {
            self.exit = true;
        }
    }
    fn msg(&mut self, text: impl Into<String>) {
        self.dialog = Dialog::Message(text.into(), 0);
    }
    fn menu(&mut self, title: &str, rows: Vec<(String, Action)>) {
        self.dialog = Dialog::Menu(title.into(), rows, 0);
    }
    pub fn pane(&self) -> &Pane {
        &self.panes[self.tab.min(1)]
    }
    pub fn input(&mut self, key: Key) {
        if let Some(share) = self.share.as_mut().filter(|s| !s.hidden) {
            if share.input(key) {
                self.share = None;
            }
            return;
        }
        if let Err(e) = self.handle(key) {
            self.msg(e.to_string());
        }
    }
    fn handle(&mut self, key: Key) -> Result {
        let d = std::mem::replace(&mut self.dialog, Dialog::List);
        match d {
            Dialog::Edit(kind, mut input) => {
                match key {
                    Key::Esc => {
                        if let Edit::Search(old, selected) = kind {
                            let p = &mut self.panes[self.tab];
                            p.query = old;
                            p.filter(selected.as_deref());
                        }
                        return Ok(());
                    }
                    Key::Enter => {
                        let dir = &self.pane().dir;
                        match kind {
                            Edit::Search(..) => {}
                            Edit::Bookmark(p) => {
                                return self.command(Command::Bookmark(
                                    p,
                                    Change::Label(input.value().into()),
                                ))
                            }
                            Edit::New => fs::create_dir(transfer::child(dir, input.value())?)?,
                            Edit::Rename(path) => {
                                let dest = transfer::child(dir, input.value())?;
                                if dest != path {
                                    transfer::rename_new(&path, &dest)?;
                                }
                            }
                        }
                        self.refresh()?;
                        return Ok(());
                    }
                    Key::Text(c) => {
                        input.insert(&c.to_string());
                    }
                    Key::Left => {
                        input.left();
                    }
                    Key::Right => {
                        input.right();
                    }
                    Key::Home => {
                        input.home();
                    }
                    Key::End => {
                        input.end();
                    }
                    Key::Clear => {
                        input.clear();
                    }
                    Key::Delete => {
                        input.delete();
                    }
                    Key::Erase => {
                        input.backspace();
                    }
                    _ => {}
                }
                if let Edit::Search(_, selected) = &kind {
                    let p = &mut self.panes[self.tab];
                    p.query = input.value().into();
                    p.filter(selected.as_deref());
                }
                self.dialog = Dialog::Edit(kind, input);
            }
            Dialog::Menu(title, mut rows, mut index) => {
                match key {
                    Key::Enter | Key::Soft(0) if !rows.is_empty() => {
                        return self.act(rows.remove(index).1);
                    }
                    Key::Esc | Key::Soft(4) => {
                        if let Some(reply) = self.reply.take() {
                            let _ = reply.send(Conflict::Cancel);
                        }
                        return Ok(());
                    }
                    _ => navigate(&mut index, rows.len(), key),
                }
                self.dialog = Dialog::Menu(title, rows, index);
            }
            Dialog::Confirm(text, action) => match key {
                Key::Enter | Key::Soft(0) => self.act(action)?,
                Key::Esc | Key::Soft(4) => {}
                _ => self.dialog = Dialog::Confirm(text, action),
            },
            Dialog::Message(text, mut scroll) => match key {
                Key::Enter | Key::Esc | Key::Soft(0 | 4) => {}
                _ => {
                    navigate(&mut scroll, crate::render::lines(&text).len(), key);
                    self.dialog = Dialog::Message(text, scroll);
                }
            },
            Dialog::List if self.loading() => {
                if matches!(key, Key::Esc | Key::Soft(4)) {
                    self.listings = [None, None]
                }
            }
            Dialog::List if self.storage.busy() => {
                if matches!(key, Key::Esc | Key::Soft(4)) {
                    self.storage.cancel()
                }
            }
            Dialog::List if self.sidebar.open => return self.sidebar_input(key),
            Dialog::List if self.job.is_some() => {
                if matches!(key, Key::Esc | Key::Soft(4)) {
                    self.job
                        .as_ref()
                        .unwrap()
                        .cancel
                        .store(true, Ordering::Relaxed);
                }
            }
            Dialog::List => {
                if key == Key::Left && self.tab == 0 {
                    self.open_sidebar();
                    return Ok(());
                }
                if matches!(key, Key::Left | Key::Right) {
                    self.tab = (self.tab + if key == Key::Right { 1 } else { 2 }) % 3;
                    self.status.clear();
                    self.refresh()?;
                    return Ok(());
                }
                if self.tab == 2 {
                    match key {
                        Key::Enter | Key::Soft(0) => self.setting()?,
                        Key::Esc | Key::Soft(4) => self.tab = 0,
                        _ => navigate(&mut self.settings_index, 4, key),
                    }
                    return Ok(());
                }
                let p = &mut self.panes[self.tab];
                match key {
                    Key::Enter | Key::Soft(0) => self.open()?,
                    Key::Soft(1) if p.multi => {
                        if let Some(path) = p.selected_path() {
                            if !p.marks.remove(&path) {
                                p.marks.insert(path);
                            }
                        }
                    }
                    Key::Soft(1) => self.context(),
                    Key::Soft(2) if self.clip.is_some() => self.act(Action::Paste)?,
                    Key::Soft(2) => self.act(Action::Share)?,
                    Key::Soft(3) => {
                        self.dialog = Dialog::Edit(
                            Edit::Search(p.query.clone(), p.selected_path()),
                            TextInput::new(&p.query, 96),
                        )
                    }
                    Key::Esc | Key::Soft(4) => {
                        if p.multi {
                            p.multi = false;
                            p.marks.clear();
                        } else if let Some(parent) = p.dir.parent().map(Path::to_owned) {
                            let old = p.dir.clone();
                            self.load(self.tab, &parent)?;
                            self.panes[self.tab].filter(Some(&old));
                            self.status.clear();
                        } else {
                            self.request_close();
                        }
                    }
                    _ => navigate(&mut p.index, p.visible.len(), key),
                }
            }
        }
        Ok(())
    }
    fn open(&mut self) -> Result {
        if self.pane().multi {
            self.context();
            return Ok(());
        }
        let Some(entry) = self.pane().selected() else {
            return Ok(());
        };
        let path = entry.path.clone();
        if entry.folder {
            return self.act(Action::Go(path));
        }
        if flatpak(&path) {
            self.dialog = Dialog::Confirm(
                format!(
                    "{}\n{}",
                    self.tr(
                        "Open in Store?",
                        "Открыть в Магазине?",
                        "¿Abrir en la Tienda?"
                    ),
                    entry.name
                ),
                Action::Store(path),
            );
            return Ok(());
        }
        let file = gio::File::for_path(&path);
        if let Ok(app) = file.query_default_handler(gio::Cancellable::NONE) {
            app.launch(&[file], gio::AppLaunchContext::NONE)?;
        } else {
            self.act(Action::OpenWith)?;
        }
        Ok(())
    }
    fn context(&mut self) {
        let l = self.locale;
        let mut rows = Vec::new();
        let mut add = |en, ru, es, action| rows.push((l.text(en, ru, es).to_string(), action));
        let p = self.pane();
        let paths = p.targets();
        if paths.len() == 1 {
            add("Properties", "Свойства", "Propiedades", Action::Properties);
            if paths[0].is_dir() && !self.storage.remote(&paths[0]) {
                let cmd = |c| Action::Side(Command::Bookmark(paths[0].clone(), c));
                if self.sidebar.contains(&paths[0]) {
                    add(
                        "Remove from favorites",
                        "Убрать из избранного",
                        "Quitar de favoritos",
                        cmd(Change::Remove),
                    )
                } else {
                    add(
                        "Add to favorites",
                        "В избранное",
                        "Añadir a favoritos",
                        cmd(Change::Add),
                    )
                }
            }
            if paths[0].is_file() && !flatpak(&paths[0]) {
                add(
                    "Open with…",
                    "Открыть с помощью…",
                    "Abrir con…",
                    Action::OpenWith,
                );
            }
            if !self.storage.remote(&p.dir) {
                add("Rename", "Переименовать", "Renombrar", Action::Rename);
            }
        }
        if !paths.is_empty() {
            add("Copy", "Копировать", "Copiar", Action::Copy);
            if !self.storage.remote(&p.dir) {
                add("Cut", "Вырезать", "Cortar", Action::Cut);
                add(
                    "Move to Trash",
                    "В корзину",
                    "Enviar a la papelera",
                    Action::Delete,
                );
            }
            add(
                "Delete permanently…",
                "Удалить навсегда…",
                "Eliminar definitivamente…",
                Action::Erase,
            );
        }
        if self.share.is_some() {
            add(
                "Bluetooth transfer",
                "Передача Bluetooth",
                "Envío Bluetooth",
                Action::Share,
            );
        } else if !paths.is_empty() {
            add("Share…", "Поделиться…", "Compartir…", Action::Share);
        }
        add("New folder", "Создать папку", "Nueva carpeta", Action::New);
        if p.multi {
            add(
                "Select all visible",
                "Выбрать все видимые",
                "Seleccionar visibles",
                Action::MarkAll,
            );
            add(
                "Finish selection",
                "Закончить выбор",
                "Terminar selección",
                Action::Multi,
            );
        } else if !p.visible.is_empty() {
            add(
                "Select several",
                "Выбрать несколько",
                "Selección múltiple",
                Action::Multi,
            );
        }
        add("Places", "Места", "Lugares", Action::Places);
        add("Trash", "Корзина", "Papelera", Action::Trash);
        add("Refresh", "Обновить список", "Actualizar", Action::Refresh);
        self.menu(l.text("Actions", "Действия", "Acciones"), rows);
    }
    fn act(&mut self, action: Action) -> Result {
        let l = self.locale;
        let paths = self.pane().targets();
        let dir = self.pane().dir.clone();
        match action {
            Action::Share => {
                if let Some(existing) = &mut self.share {
                    existing.hidden = false;
                } else if !paths.is_empty() {
                    self.share = Some(crate::share::Share::new(paths));
                }
            }
            Action::Go(path) => {
                self.load(self.tab, &path)?;
                self.status.clear();
            }
            Action::Copy | Action::Cut => {
                if !paths.is_empty() {
                    self.status = format!(
                        "{}: {}",
                        l.text("Clipboard", "В буфере", "Portapapeles"),
                        paths.len()
                    );
                    self.clip = Some((paths, matches!(action, Action::Cut)));
                    let p = &mut self.panes[self.tab];
                    p.multi = false;
                    p.marks.clear();
                }
            }
            Action::Paste => {
                if let Some((files, cut)) = self.clip.clone() {
                    if cut
                        && (self.storage.remote(&dir)
                            || files.iter().any(|p| self.storage.remote(p)))
                    {
                        self.msg(l.text(
                            "MTP supports Copy only. Originals are kept.",
                            "Для MTP выберите «Копировать». Оригиналы сохранены.",
                            "Use Copiar con MTP. Se conservan los originales.",
                        ));
                    } else {
                        self.run(files, Task::Paste { dir, cut });
                    }
                }
            }
            Action::New => self.dialog = Dialog::Edit(Edit::New, TextInput::new("", 255)),
            Action::Rename => {
                if let Some(path) = paths.first() {
                    let text = TextInput::new(
                        &path.file_name().unwrap_or_default().to_string_lossy(),
                        255,
                    );
                    self.dialog = Dialog::Edit(Edit::Rename(path.clone()), text);
                }
            }
            Action::Multi => {
                let p = &mut self.panes[self.tab];
                p.multi = !p.multi;
                p.marks.clear();
            }
            Action::MarkAll => {
                let p = &mut self.panes[self.tab];
                p.marks
                    .extend(p.visible.iter().map(|&i| p.entries[i].path.clone()));
            }
            Action::Properties => {
                if let Some(path) = paths.first() {
                    let m = fs::symlink_metadata(path)?;
                    let file = gio::File::for_path(path);
                    let info = file.query_info(
                        "standard::content-type,time::modified",
                        gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                        gio::Cancellable::NONE,
                    )?;
                    let time = info
                        .modification_date_time()
                        .and_then(|t| t.to_local().ok())
                        .and_then(|t| t.format("%F %T").ok());
                    let mut text = format!(
                        "{}\n{}\n{}\n{}",
                        path.display(),
                        info.content_type().unwrap_or_default(),
                        size(m.len()),
                        time.unwrap_or_default()
                    );
                    if m.is_symlink() {
                        text.push_str(&format!("\n→ {}", fs::read_link(path)?.display()));
                    }
                    self.msg(text);
                }
            }
            Action::Delete | Action::Erase => {
                if !paths.is_empty() {
                    let permanent = matches!(action, Action::Erase);
                    let label = if permanent {
                        l.text(
                            "Delete permanently?",
                            "Удалить навсегда?",
                            "¿Eliminar definitivamente?",
                        )
                    } else {
                        l.text(
                            "Move to Trash?",
                            "Переместить в корзину?",
                            "¿Enviar a la papelera?",
                        )
                    };
                    let what = if paths.len() == 1 {
                        paths[0]
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        format!(
                            "{}: {}",
                            l.text("Items", "Объектов", "Elementos"),
                            paths.len()
                        )
                    };
                    self.dialog = Dialog::Confirm(
                        format!("{label}\n{what}"),
                        Action::Run(if permanent { Task::Erase } else { Task::Trash }, paths),
                    );
                }
            }
            Action::Run(task, files) => self.run(files, task),
            Action::Answer(answer) => {
                if let Some(tx) = self.reply.take() {
                    let _ = tx.send(answer);
                }
            }
            Action::OpenWith => {
                if let Some(path) = paths.first() {
                    let f = gio::File::for_path(path);
                    let info = f.query_info(
                        "standard::content-type",
                        gio::FileQueryInfoFlags::NONE,
                        gio::Cancellable::NONE,
                    )?;
                    let apps = gio::AppInfo::all_for_type(&info.content_type().unwrap_or_default());
                    let rows: Vec<_> = apps
                        .into_iter()
                        .filter(|a| a.should_show())
                        .map(|a| {
                            (
                                a.display_name().to_string(),
                                Action::Launch(a, path.clone()),
                            )
                        })
                        .collect();
                    if rows.is_empty() {
                        self.msg(l.text(
                            "No application for this file type",
                            "Для этого типа файла нет приложения",
                            "No hay aplicación para este tipo de archivo",
                        ));
                    } else {
                        self.menu(l.text("Open with", "Открыть с помощью", "Abrir con"), rows);
                    }
                }
            }
            Action::Launch(a, path) => {
                a.launch(&[gio::File::for_path(path)], gio::AppLaunchContext::NONE)?
            }
            Action::Store(path) => {
                if let Some(app) = gio::AppInfo::all()
                    .into_iter()
                    .find(|a| a.id().as_deref() == Some("alcard-store.desktop"))
                {
                    app.launch(&[gio::File::for_path(path)], gio::AppLaunchContext::NONE)?;
                } else {
                    self.msg(l.text(
                        "Store is not installed.",
                        "Магазин пока не установлен.",
                        "La Tienda no está instalada.",
                    ));
                }
            }
            Action::Places => self.open_sidebar(),
            Action::Side(c) => self.command(c)?,
            Action::Trash => {
                let mut items = trash::os_limited::list()?;
                items.sort_by_key(|i| i.name.clone());
                if items.is_empty() {
                    self.msg(l.text("Trash is empty", "Корзина пуста", "Papelera vacía"));
                } else {
                    self.menu(
                        l.text(
                            "Restore from Trash",
                            "Восстановить из корзины",
                            "Restaurar de la papelera",
                        ),
                        items
                            .into_iter()
                            .map(|i| (i.original_path().display().to_string(), Action::Restore(i)))
                            .collect(),
                    );
                }
            }
            Action::Restore(i) => {
                trash::os_limited::restore_all([i])?;
                self.refresh()?;
                self.status = l.text("Restored", "Восстановлено", "Restaurado").into();
            }
            Action::Refresh => self.refresh()?,
        }
        Ok(())
    }
    pub fn setting_labels(&self) -> Vec<String> {
        let l = self.locale;
        let sort = match self.sort {
            Sort::Name => l.text("Name", "Имя", "Nombre"),
            Sort::Size => l.text("Size", "Размер", "Tamaño"),
            Sort::Date => l.text("Date", "Дата", "Fecha"),
        };
        vec![
            format!("{} · {}", l.text("Sort", "Сортировка", "Orden"), sort),
            format!(
                "{} · {}",
                l.text("Hidden files", "Скрытые файлы", "Archivos ocultos"),
                if self.hidden {
                    l.text("On", "Вкл", "Sí")
                } else {
                    l.text("Off", "Выкл", "No")
                }
            ),
            l.text("Trash", "Корзина", "Papelera").into(),
            l.text("Refresh folders", "Обновить папки", "Actualizar carpetas")
                .into(),
        ]
    }
    fn setting(&mut self) -> Result {
        match self.settings_index {
            0 => {
                self.sort = match self.sort {
                    Sort::Name => Sort::Size,
                    Sort::Size => Sort::Date,
                    Sort::Date => Sort::Name,
                }
            }
            1 => self.hidden = !self.hidden,
            2 => return self.act(Action::Trash),
            _ => return self.refresh(),
        }
        let dir = self.config.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut f = tempfile::NamedTempFile::new_in(dir)?;
        writeln!(
            f,
            "hidden={}\nsort={}",
            self.hidden,
            match self.sort {
                Sort::Name => "name",
                Sort::Size => "size",
                Sort::Date => "date",
            }
        )?;
        f.persist(&self.config)?;
        self.refresh()
    }
    fn run(&mut self, paths: Vec<PathBuf>, task: Task) {
        self.completed = 0;
        self.skipped = 0;
        self.status = self.tr("Working…", "Выполняется…", "Procesando…").into();
        self.job = Some(transfer::start_on(paths, task, self.storage.mtp_roots()));
    }
    pub fn poll(&mut self) -> bool {
        let mut dirty = self.poll_sidebar();
        dirty |= self.poll_listings();
        dirty |= self.share.as_mut().is_some_and(|s| s.poll());
        while let Some(event) = self.job.as_ref().and_then(|j| j.rx.try_recv().ok()) {
            dirty = true;
            match event {
                Event::Progress(p, n) => {
                    self.status = format!(
                        "{} · {}",
                        size(n),
                        p.file_name().unwrap_or_default().to_string_lossy()
                    )
                }
                Event::Conflict(p, replace, tx) => {
                    let l = self.locale;
                    let mut rows = vec![
                        (
                            l.text("Skip", "Пропустить", "Omitir").into(),
                            Action::Answer(Conflict::Skip),
                        ),
                        (
                            l.text("Keep both", "Сохранить оба", "Conservar ambos")
                                .into(),
                            Action::Answer(Conflict::Keep),
                        ),
                    ];
                    if replace {
                        rows.push((
                            l.text("Replace", "Заменить", "Reemplazar").into(),
                            Action::Answer(Conflict::Replace),
                        ));
                    }
                    self.reply = Some(tx);
                    self.menu(
                        &format!(
                            "{}: {}",
                            l.text("Exists", "Существует", "Ya existe"),
                            p.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        rows,
                    );
                }
                Event::Skipped => self.skipped += 1,
                Event::Done(p) => {
                    self.completed += 1;
                    if let Some((paths, true)) = self
                        .clip
                        .as_mut()
                        .filter(|_| self.job.as_ref().is_some_and(|j| j.moving))
                    {
                        paths.retain(|x| *x != p);
                        if paths.is_empty() {
                            self.clip = None;
                        }
                    }
                }
                Event::Finished(result) => {
                    self.job = None;
                    self.reply = None;
                    self.dialog = Dialog::List;
                    self.status = format!(
                        "{}: {} · {}: {}",
                        self.tr("Done", "Готово", "Hecho"),
                        self.completed,
                        self.tr("Skipped", "Пропуск", "Omitidos"),
                        self.skipped
                    );
                    if let Err(e) = self.refresh() {
                        self.msg(e.to_string());
                    }
                    if let Err(e) = result {
                        self.msg(e);
                    }
                }
            }
        }
        if self.job.is_none()
            && !self.loading()
            && self.foreground().is_none()
            && self.tab < 2
            && matches!(self.dialog, Dialog::List)
            && !self.storage.remote(&self.pane().dir)
            && self.checked.elapsed().as_secs() >= 1
        {
            self.checked = Instant::now();
            let dir = self.pane().dir.clone();
            let stamp = fs::metadata(&dir).and_then(|m| m.modified()).ok();
            if stamp != self.stamps[self.tab] {
                if let Err(e) = self.refresh() {
                    self.stamps[self.tab] = stamp;
                    self.msg(e.to_string());
                }
                dirty = true;
            }
        }
        dirty
    }
}
pub fn flatpak(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["flatpak", "flatpakref", "flatpakrepo"]
            .iter()
            .any(|ext| e.eq_ignore_ascii_case(ext))
    })
}
pub(crate) fn navigate(index: &mut usize, count: usize, key: Key) {
    match key {
        Key::Up => *index = index.saturating_sub(1),
        Key::Down => *index = (*index + 1).min(count.saturating_sub(1)),
        Key::Home => *index = 0,
        Key::End => *index = count.saturating_sub(1),
        _ => {}
    }
}
#[cfg(test)]
mod tests;
