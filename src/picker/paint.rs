// SPDX-License-Identifier: GPL-3.0-or-later
use super::{visible, Mode, Picker, Screen};
use crate::render::{clip, entry_icon, lines, rows, tail};
use alcard_l10n::tr;
use alcard_ui::{chrome, font, theme::Theme};
use tiny_skia::Pixmap;

impl Picker {
    pub(super) fn labels(&self) -> [&'static str; 5] {
        let l = self.locale;
        let back = l.text("Back", "Назад", "Volver");
        let save = l.text("Save", "Сохр.", "Guard.");
        let choose = l.text("Select", "Выбор", "Elegir");
        let open = l.text("Open", "Откр.", "Abrir");
        let mark = if !self.markable() {
            ""
        } else if self
            .pane
            .selected()
            .is_some_and(|e| self.marked.contains(&e.path))
        {
            l.text("Unmark", "Снять", "Quitar")
        } else {
            l.text("Mark", "Отмет.", "Marcar")
        };
        match self.screen {
            Screen::Name | Screen::Filter(..) => ["Enter", "", "", "", "Esc"],
            Screen::Replace(_) => [l.text("Yes", "Да", "Sí"), "", "", "", back],
            Screen::SaveSet(..) => [save, "", "", "", back],
            Screen::Browse => [
                match self.request.mode {
                    _ if !self.marked.is_empty() => choose,
                    Mode::Directory => l.text("Here", "Здесь", "Aquí"),
                    Mode::SaveFiles => save,
                    _ => match self.pane.selected() {
                        Some(e) if !e.folder && self.request.mode == Mode::Save => {
                            l.text("Use", "Взять", "Usar")
                        }
                        Some(_) => open,
                        None => "",
                    },
                },
                mark,
                if self.request.mode == Mode::Save {
                    l.text("Name", "Имя", "Nombre")
                } else if self.confirming() && self.pane.selected().is_some_and(|e| e.folder) {
                    open
                } else {
                    ""
                },
                l.text("Search", "Поиск", "Buscar"),
                l.text("Cancel", "Отмена", "Canc."),
            ],
        }
    }
    pub fn paint(&self, img: &mut Pixmap, t: &Theme) {
        let l = self.locale;
        let p = &self.pane;
        let text = |s: &str| visible(s.as_ref());
        let action = match self.request.mode {
            Mode::Open => l.text("Open file", "Открыть файл", "Abrir archivo"),
            Mode::Directory => l.text("Choose folder", "Выбор папки", "Elegir carpeta"),
            Mode::Save => l.text("Save as", "Сохранить как", "Guardar como"),
            Mode::SaveFiles => l.text("Save files", "Сохранить файлы", "Guardar archivos"),
        };
        img.fill(chrome::rgb(t.background));
        chrome::bar(img, (0, 0, 320, 17), t);
        font::text(img, 6, 4, action, t.text, 16);
        let app = tail(&text(&self.request.app), 21);
        font::text(
            img,
            314 - 8 * app.chars().count() as i32,
            4,
            &app,
            t.accent,
            21,
        );
        font::text(
            img,
            6,
            20,
            &tail(&visible(p.dir.as_os_str()), 38),
            t.muted,
            38,
        );
        let mut status = text(&self.request.title.chars().take(40).collect::<String>());
        match &self.screen {
            Screen::Replace(path) => {
                chrome::panel(img, (3, 32, 314, 102), t.surface, t.accent);
                font::centered(img, 160, 38, tr(l, "fp.overwrite"), t.text, 37);
                let name = visible(path.file_name().unwrap_or_default());
                for (i, line) in lines(&name).iter().take(7).enumerate() {
                    font::text(img, 8, 53 + 11 * i as i32, line, t.accent, 38);
                }
                status.clear();
            }
            Screen::SaveSet(names, index) => {
                rows(img, t, names.len(), *index, 119, |img, i, y| {
                    let name = visible(names[i].file_name().unwrap_or_default());
                    font::text(img, 6, y, &tail(&name, 38), t.text, 38);
                });
                status = format!("{} / {}", index + 1, names.len());
            }
            _ => {
                rows(img, t, p.visible.len(), p.index, 119, |img, i, y| {
                    let e = &p.entries[p.visible[i]];
                    let x = if self.request.multiple { 18 } else { 5 };
                    if self.marked.contains(&e.path) {
                        font::text(img, 5, y, "+", t.accent, 1);
                    }
                    entry_icon(img, t, x, y, e.folder);
                    let limit = ((316 - x - 17) / 8) as usize;
                    font::text(img, x + 17, y, &clip(&text(&e.name), limit), t.text, limit);
                });
                if p.visible.is_empty() {
                    font::centered(
                        img,
                        160,
                        66,
                        l.text("No matches", "Нет совпадений", "Sin resultados"),
                        t.muted,
                        38,
                    );
                }
                if !p.query.is_empty() {
                    status = format!("{}  {}", p.visible.len(), p.query);
                }
                if !self.marked.is_empty() {
                    status = format!(
                        "{}  {}",
                        l.text("Selected", "Выбрано", "Marcados"),
                        self.marked.len()
                    );
                }
            }
        }
        let field = match &self.screen {
            Screen::Filter(field, ..) => Some((l.text("Search", "Поиск", "Buscar"), field)),
            Screen::Name => Some((l.text("Name", "Имя", "Nombre"), &self.name)),
            _ => None,
        };
        if let Some((prompt, input)) = field {
            chrome::panel(img, (2, 119, 316, 16), t.surface, t.accent);
            let left = 16 + 8 * prompt.chars().count() as i32;
            let view = input.viewport(((310 - left) / 8) as usize);
            font::text(img, 6, 122, prompt, t.muted, 8);
            font::text(img, left, 122, &text(&view.text), t.text, 38);
            chrome::rounded(
                img,
                (left + view.cursor as i32 * 8, 122, 1, 10),
                0,
                t.accent,
            );
        } else {
            font::text(img, 6, 122, &clip(&status, 38), t.muted, 38);
        }
        if !self.error.is_empty() {
            chrome::bar(img, (0, 17, 320, 14), t);
            font::text(img, 6, 20, &clip(&text(&self.error), 38), t.accent, 38);
        }
        chrome::bar(img, (0, 136, 320, 16), t);
        for (i, k) in self.labels().iter().enumerate() {
            font::centered(img, 32 + i as i32 * 64, 140, k, t.text, 7);
        }
    }
}
