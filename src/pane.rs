// SPDX-License-Identifier: GPL-3.0-or-later
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Size,
    Date,
}
#[derive(Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
    pub link: bool,
    pub size: u64,
    pub date: Option<SystemTime>,
}
#[derive(Clone)]
pub struct Pane {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub visible: Vec<usize>,
    pub index: usize,
    pub query: String,
    pub marks: BTreeSet<PathBuf>,
    pub multi: bool,
}
impl Pane {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            entries: vec![],
            visible: vec![],
            index: 0,
            query: String::new(),
            marks: BTreeSet::new(),
            multi: false,
        }
    }
    pub fn list(&mut self, dir: &Path, hidden: bool, sort: Sort) -> io::Result<()> {
        let mut entries = Vec::new();
        for item in fs::read_dir(dir)? {
            let item = item?;
            let name = item.file_name().to_string_lossy().into_owned();
            if !hidden && name.starts_with('.') {
                continue;
            }
            let m = match fs::symlink_metadata(item.path()) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let link = m.is_symlink();
            entries.push(Entry {
                path: item.path(),
                name,
                folder: m.is_dir() || link && item.path().is_dir(),
                link,
                size: m.len(),
                date: m.modified().ok(),
            });
        }
        entries.sort_by_cached_key(|e| {
            (
                !e.folder,
                if sort == Sort::Size {
                    std::cmp::Reverse(e.size)
                } else {
                    std::cmp::Reverse(0)
                },
                if sort == Sort::Date {
                    std::cmp::Reverse(e.date)
                } else {
                    std::cmp::Reverse(None)
                },
                e.name.to_lowercase(),
                e.path.clone(),
            )
        });
        let selected = if self.dir == dir {
            self.selected_path()
        } else {
            self.query.clear();
            self.marks.clear();
            self.multi = false;
            None
        };
        self.dir = dir.to_owned();
        self.entries = entries;
        self.marks
            .retain(|p| self.entries.iter().any(|e| &e.path == p));
        self.filter(selected.as_deref());
        Ok(())
    }
    pub fn selected(&self) -> Option<&Entry> {
        self.visible.get(self.index).map(|i| &self.entries[*i])
    }
    pub fn selected_path(&self) -> Option<PathBuf> {
        self.selected().map(|e| e.path.clone())
    }
    pub fn filter(&mut self, prefer: Option<&Path>) {
        let query = self.query.to_lowercase();
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        self.index = self
            .visible
            .iter()
            .position(|i| Some(self.entries[*i].path.as_path()) == prefer)
            .unwrap_or(0);
    }
    pub fn targets(&self) -> Vec<PathBuf> {
        if self.multi {
            self.marks.iter().cloned().collect()
        } else {
            self.selected_path().into_iter().collect()
        }
    }
}
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    for (n, u) in [(1_u64 << 30, "GiB"), (1 << 20, "MiB"), (1024, "KiB")] {
        if bytes >= n {
            return format!("{:.1} {u}", bytes as f64 / n as f64);
        }
    }
    unreachable!()
}
