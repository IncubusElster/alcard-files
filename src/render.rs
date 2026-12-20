// SPDX-License-Identifier: GPL-3.0-or-later
use crate::browser::{Browser, Dialog, Edit};
use crate::pane::size;
use alcard_ui::{chrome, font, theme::Theme};
use tiny_skia::Pixmap;
pub fn lines(text: &str) -> Vec<String> {
    text.split('\n')
        .flat_map(|line| {
            let chars: Vec<_> = line.chars().collect();
            if chars.is_empty() {
                vec![String::new()]
            } else {
                chars.chunks(38).map(|s| s.iter().collect()).collect()
            }
        })
        .collect()
}
pub(crate) fn tail(text: &str, n: usize) -> String {
    let len = text.chars().count();
    if len <= n {
        text.into()
    } else {
        format!("…{}", text.chars().skip(len - n + 1).collect::<String>())
    }
}
pub(crate) fn clip(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        text.into()
    } else {
        format!(
            "{}…",
            text.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    }
}
pub(crate) fn rows<F>(
    image: &mut Pixmap,
    t: &Theme,
    count: usize,
    index: usize,
    bottom: i32,
    mut draw: F,
) where
    F: FnMut(&mut Pixmap, usize, i32),
{
    let visible = ((bottom - 32) / 13).max(1) as usize;
    let start = (index + 1).saturating_sub(visible);
    for i in start..count.min(start + visible) {
        let y = 32 + ((i - start) * 13) as i32;
        if i == index {
            chrome::selection(image, (2, y, 316, 13), t);
        }
        draw(image, i, y + 2);
    }
}
pub fn paint(image: &mut Pixmap, b: &Browser, t: &Theme) {
    let l = b.locale;
    if let Some(share) = b.foreground() {
        return share.paint(image, l, t);
    }
    image.fill(chrome::rgb(t.background));
    chrome::bar(image, (0, 0, 320, 17), t);
    let tabs = [
        l.text("Panel 1", "Панель 1", "Panel 1"),
        l.text("Panel 2", "Панель 2", "Panel 2"),
        l.text("Settings", "Настройки", "Ajustes"),
    ];
    for (i, label) in tabs.iter().enumerate() {
        let x = i as i32 * 106;
        if i == b.tab {
            chrome::selection(image, (x + 1, 1, 104, 15), t);
        }
        font::centered(image, x + 53, 4, label, t.text, 12);
    }
    let mut keys = [""; 5];
    let mut status = b.status.clone();
    if b.loading() {
        status = l.text("Reading MTP…", "Чтение MTP…", "Leyendo MTP…").into()
    }
    if let Some(share) = b
        .share
        .as_ref()
        .filter(|_| b.job.is_none() && matches!(b.dialog, Dialog::List))
    {
        status = share.compact(l);
    }
    let footer = 136;
    let t_open = l.text("Open", "Открыть", "Abrir");
    let back = l.text("Back", "Назад", "Atrás");
    let mut title = if b.tab < 2 {
        tail(&b.pane().dir.to_string_lossy(), 38)
    } else {
        tabs[2].into()
    };
    let editing = b.editing();
    let body_end = if editing || !status.is_empty() {
        footer - 16
    } else {
        footer
    };
    match &b.dialog {
        Dialog::Menu(name, actions, idx) => {
            title = clip(name, 39);
            rows(image, t, actions.len(), *idx, body_end, |img, i, y| {
                font::text(img, 6, y, &actions[i].0, t.text, 38)
            });
            keys[0] = l.text("Select", "Выбор", "Elegir");
            keys[4] = back;
        }
        Dialog::Confirm(text, _) | Dialog::Message(text, _) => {
            let scroll = match b.dialog {
                Dialog::Message(_, s) => s,
                _ => 0,
            };
            let all = lines(text);
            let visible = 7;
            let start = scroll.min(all.len().saturating_sub(visible));
            for (i, line) in all.iter().skip(start).take(visible).enumerate() {
                font::text(image, 6, 37 + i as i32 * 13, line, t.text, 38);
            }
            status.clear();
            keys[0] = if matches!(b.dialog, Dialog::Confirm(..)) {
                l.text("Confirm", "Да", "Aceptar")
            } else {
                "OK"
            };
            keys[4] = back;
        }
        _ => {
            if b.tab == 2 {
                let labels = b.setting_labels();
                rows(
                    image,
                    t,
                    labels.len(),
                    b.settings_index,
                    body_end,
                    |img, i, y| font::text(img, 6, y, &labels[i], t.text, 38),
                );
                keys[0] = l.text("Select", "Выбор", "Elegir");
                keys[4] = back;
            } else {
                let p = b.pane();
                if !p.query.is_empty() {
                    title = tail(&format!("{} · {}", p.dir.display(), p.query), 38);
                }
                rows(image, t, p.visible.len(), p.index, body_end, |img, i, y| {
                    let e = &p.entries[p.visible[i]];
                    if p.multi {
                        font::text(
                            img,
                            5,
                            y,
                            if p.marks.contains(&e.path) { "+" } else { "·" },
                            t.accent,
                            1,
                        );
                    }
                    let x = if p.multi { 18 } else { 5 };
                    entry_icon(img, t, x, y, e.folder);
                    if e.link {
                        font::text(img, x + 6, y + 2, "↗", t.text, 1);
                    }
                    let info = if e.folder {
                        String::new()
                    } else {
                        size(e.size)
                    };
                    let right = 315 - info.len() as i32 * 8;
                    let limit = ((right - x - 22) / 8).max(1) as usize;
                    font::text(img, x + 17, y, &clip(&e.name, limit), t.text, limit);
                    font::text(img, right, y, &info, t.muted, 12);
                });
                if p.visible.is_empty() {
                    font::text(
                        image,
                        7,
                        42,
                        if p.query.is_empty() {
                            l.text("Empty folder", "Папка пуста", "Carpeta vacía")
                        } else {
                            l.text("No matches", "Нет совпадений", "Sin resultados")
                        },
                        t.muted,
                        38,
                    );
                }
                keys = [
                    if p.multi {
                        l.text("Actions", "Меню", "Menú")
                    } else if p.selected().is_some() {
                        t_open
                    } else {
                        ""
                    },
                    if p.multi {
                        l.text("Mark", "Отмет.", "Marcar")
                    } else {
                        l.text("Menu", "Меню", "Menú")
                    },
                    if b.clip.is_some() {
                        l.text("Paste", "Встав.", "Pegar")
                    } else if b.share.is_some() {
                        "BT"
                    } else if (p.multi && !p.marks.is_empty())
                        || (!p.multi && p.selected().is_some())
                    {
                        l.text("Share", "Подел.", "Enviar")
                    } else {
                        ""
                    },
                    l.text("Search", "Поиск", "Buscar"),
                    if p.dir.parent().is_none() && !p.multi {
                        l.text("Exit", "Выход", "Salir")
                    } else {
                        back
                    },
                ];
                if p.multi && b.share.is_none() {
                    status = format!(
                        "{}: {}",
                        l.text("Selected", "Выбрано", "Marcados"),
                        p.marks.len()
                    );
                }
            }
            if let Dialog::Edit(kind, field) = &b.dialog {
                status.clear();
                let prompt = match kind {
                    Edit::Search(..) => l.text("Search", "Поиск", "Buscar"),
                    Edit::Bookmark(_) | Edit::Rename(_) => l.text("Name", "Имя", "Nombre"),
                    Edit::New => l.text("Folder", "Папка", "Carpeta"),
                };
                chrome::panel(image, (2, 119, 316, 16), t.surface, t.accent);
                let left = 8 + (prompt.chars().count() as i32 + 2) * 8;
                let view = field.viewport(((310 - left) / 8) as usize);
                font::text(image, 6, 122, prompt, t.muted, 10);
                font::text(image, left, 122, &view.text, t.text, 38);
                chrome::rounded(
                    image,
                    (left + view.cursor as i32 * 8, 122, 1, 10),
                    0,
                    t.accent,
                );
                keys = ["Enter", "", "", "", "Esc"];
            } else if b.job.is_some() || b.loading() {
                keys = ["", "", "", "", l.text("Cancel", "Отмена", "Canc.")];
            }
        }
    }
    font::text(image, 6, 20, &title, t.muted, 39);
    if !status.is_empty() {
        font::text(image, 6, 122, &status, t.muted, 38);
    }
    if matches!(b.dialog, Dialog::List) && b.sidebar.fraction() > 0. {
        places(image, b, t);
        if b.sidebar.open {
            keys = b.place_keys()
        }
    }
    chrome::bar(image, (0, footer, 320, 16), t);
    for (i, k) in keys.iter().enumerate() {
        font::centered(image, 32 + i as i32 * 64, 140, k, t.text, 7);
    }
}
fn places(image: &mut Pixmap, b: &Browser, t: &Theme) {
    let s = &b.sidebar;
    let f = s.fraction();
    let mut panel = Pixmap::new(216, 136).unwrap();
    panel.fill(chrome::rgb(t.surface));
    let mut lines = vec![];
    let mut group = "";
    let mut selected = 0;
    for (i, row) in s.rows.iter().enumerate() {
        if group != row.group {
            group = row.group;
            lines.push((group, true));
        }
        if i == s.index {
            selected = lines.len()
        }
        lines.push((&row.name, false));
    }
    let busy = b.storage.busy();
    let count = if busy { 8 } else { 9 };
    let start = (selected + 2).min(lines.len()).saturating_sub(count);
    for (i, (label, heading)) in lines.iter().enumerate().skip(start).take(count) {
        let y = (i - start) as i32 * 15;
        if selected == i {
            chrome::selection(&mut panel, (2, y + 1, 211, 14), t)
        }
        let (x, color) = if *heading {
            (5, t.accent)
        } else {
            (14, t.text)
        };
        font::text(&mut panel, x, y + 3, &clip(label, 24), color, 24);
    }
    if busy {
        font::text(
            &mut panel,
            6,
            123,
            b.tr("Working…", "Выполняется…", "Procesando…"),
            t.muted,
            24,
        )
    }
    chrome::rounded(&mut panel, (215, 0, 1, 136), 0, t.accent);
    for pixel in image.data_mut().as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            *channel = (*channel as f32 * (1. - 0.5 * f)) as u8
        }
    }
    image.draw_pixmap(
        ((f - 1.) * 216.) as i32,
        0,
        panel.as_ref(),
        &Default::default(),
        Default::default(),
        None,
    );
}
impl Browser {
    fn place_keys(&self) -> [&'static str; 5] {
        use crate::{browser::Target, storage::Op};
        let l = self.locale;
        if self.storage.busy() {
            return ["", "", "", "", l.text("Cancel", "Отмена", "Canc.")];
        }
        let toggle = match self.sidebar.current().map(|r| &r.target) {
            Some(Target::Device(id)) => self.storage.get(id).and_then(|m| m.toggle()),
            _ => None,
        };
        [
            l.text("Open", "Открыть", "Abrir"),
            l.text("Menu", "Меню", "Menú"),
            match toggle {
                Some(Op::Mount) => l.text("Mount", "Подкл.", "Montar"),
                Some(Op::Unmount) => l.text("Unmount", "Откл.", "Desmon."),
                _ => "",
            },
            l.text("Refresh", "Обнов.", "Recarg."),
            l.text("Back", "Назад", "Atrás"),
        ]
    }
}

pub(crate) fn entry_icon(img: &mut Pixmap, t: &Theme, x: i32, y: i32, folder: bool) {
    if folder {
        chrome::rounded(img, (x, y + 2, 12, 8), 1, t.accent);
        chrome::rounded(img, (x, y, 6, 4), 1, t.accent);
    } else {
        chrome::rounded(img, (x + 2, y, 8, 10), 1, t.muted);
        chrome::rounded(img, (x + 3, y + 3, 6, 1), 0, t.background);
    }
}
