// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::pane::size;
use alcard_l10n::Locale;
use alcard_ui::{chrome, font, theme::Theme};
use tiny_skia::Pixmap;

fn problem(l: Locale, e: Error) -> &'static str {
    use bt::Error as B;
    match e {
        Error::Space => l.text(
            "Not enough space for ZIP",
            "Недостаточно места для ZIP",
            "Sin espacio para ZIP",
        ),
        Error::Changed => l.text(
            "File changed after selection",
            "Файл изменился после выбора",
            "El archivo ha cambiado",
        ),
        Error::Invalid | Error::Bluetooth(B::InvalidFile) => l.text(
            "Unsupported name, link or special file",
            "Недопустимое имя, ссылка или спецфайл",
            "Nombre, enlace o archivo no admitido",
        ),
        Error::Bluetooth(B::NoAdapter) => l.text(
            "No Bluetooth adapter",
            "Нет адаптера Bluetooth",
            "Sin adaptador Bluetooth",
        ),
        Error::Bluetooth(B::Connect) => l.text(
            "Cannot connect. Check Object Push.",
            "Нет связи. Проверьте поддержку OPP.",
            "Sin conexión. Compruebe OPP.",
        ),
        Error::Bluetooth(B::Transfer) => l.text(
            "Rejected or interrupted",
            "Отказ или обрыв передачи",
            "Envío rechazado o interrumpido",
        ),
        Error::Bluetooth(B::Timeout) => l.text(
            "Transfer timed out",
            "Время ожидания истекло",
            "Tiempo de espera agotado",
        ),
        Error::Bluetooth(_) => l.text(
            "Bluetooth service unavailable",
            "Служба Bluetooth недоступна",
            "Servicio Bluetooth no disponible",
        ),
        _ => l.text(
            "Cannot read file or prepare ZIP",
            "Ошибка чтения файла или создания ZIP",
            "Error de lectura o de creación ZIP",
        ),
    }
}
fn kind(l: Locale, d: &Device) -> &'static str {
    match d.icon.as_str() {
        "phone" => l.text("Phone", "Телефон", "Móvil"),
        "computer" => l.text("Computer", "Компьютер", "Equipo"),
        _ if d.opp => "OPP",
        _ => "",
    }
}
impl Share {
    pub fn compact(&self, l: Locale) -> String {
        let p = &self.progress;
        match self.page {
            Page::Sending => format!(
                "BT  {}/{}   {} / {}",
                p.index + 1,
                self.paths.len(),
                size(p.base + p.current),
                size(self.total)
            ),
            Page::Summary { sent, .. } => format!(
                "BT  {}  {sent}/{}",
                l.text("Sent", "Отправлено", "Enviados"),
                self.paths.len()
            ),
            _ => l
                .text(
                    "BT · Check transfer",
                    "BT · Проверьте передачу",
                    "BT · Revise el envío",
                )
                .into(),
        }
    }
    pub fn paint(&self, img: &mut Pixmap, l: Locale, t: &Theme) {
        let tr = |a, b, c| l.text(a, b, c);
        let back = tr("Back", "Назад", "Atrás");
        let cancel = tr("Cancel", "Отмена", "Canc.");
        let send = tr("Send", "Отпр.", "Enviar");
        let pair = tr("Pair", "Сопр.", "Vinc.");
        let scan = tr("Search", "Поиск", "Buscar");
        let mut keys = ["", "", "", "", back];
        let mut title = "Bluetooth".to_owned();
        let mut status = String::new();
        let mut lines = vec![];
        let mut highlight = None;
        let mut bar = None;
        let mut captions = vec![];
        let count = self.paths.len();
        let peer = self.target.as_ref().map_or("", |d| d.name.as_str());
        let files = tr("Files", "Файлов", "Archivos");
        let selected = tr("Selected", "Выбрано", "Selección");
        let retry = tr("Retry", "Повтор", "Repetir");
        let p = &self.progress;
        match &self.page {
            Page::Channels => {
                title = tr("Share", "Поделиться", "Compartir").into();
                keys[0] = tr("Select", "Выбор", "Elegir");
                lines.push("Bluetooth".into());
                highlight = Some(0);
                status = if count == 1 {
                    self.paths[0]
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                } else {
                    format!("{selected}  {count}")
                };
            }
            Page::Zip => {
                lines.push(
                    tr(
                        "Pack each folder as ZIP?",
                        "Упаковать каждую папку в ZIP?",
                        "¿Comprimir cada carpeta en ZIP?",
                    )
                    .into(),
                );
                lines.push(
                    tr(
                        "Hidden files are included.",
                        "Включая скрытые файлы.",
                        "Se incluyen archivos ocultos.",
                    )
                    .into(),
                );
                keys[0] = "ZIP";
            }
            Page::Power => {
                lines.push(
                    tr(
                        "Turn on Bluetooth?",
                        "Включить Bluetooth?",
                        "¿Activar Bluetooth?",
                    )
                    .into(),
                );
                keys[0] = tr("Enable", "Вкл.", "Activar");
            }
            Page::Devices => {
                title = tr(
                    "Send via Bluetooth",
                    "Отправить по Bluetooth",
                    "Enviar por Bluetooth",
                )
                .into();
                keys[3] = scan;
                if let Some(d) = self.list.get(self.index) {
                    keys[0] = if d.paired { send } else { pair };
                    keys[1] = tr("Info", "Инфо", "Info");
                    let mut group = None;
                    for (i, d) in self.list.iter().enumerate() {
                        if group != Some(d.paired) {
                            captions.push(lines.len());
                            lines.push(
                                if d.paired {
                                    tr("Paired", "Сопряжённые", "Vinculados")
                                } else {
                                    tr("Available", "Доступные", "Disponibles")
                                }
                                .into(),
                            );
                            group = Some(d.paired);
                        }
                        if i == self.index {
                            highlight = Some(lines.len());
                        }
                        let name = crate::render::clip(&d.name, 26);
                        lines.push(format!("{name:26} {}", kind(l, d)));
                    }
                } else if self.rx.is_none() {
                    lines.push(
                        tr(
                            "No recipients found",
                            "Получатели не найдены",
                            "Sin destinatarios",
                        )
                        .into(),
                    );
                }
                status = if self.rx.is_some() {
                    tr("Searching…", "Поиск…", "Buscando…").into()
                } else if self.scan_error {
                    tr(
                        "Scan failed · saved devices",
                        "Ошибка поиска · известные устройства",
                        "Error de búsqueda · conocidos",
                    )
                    .into()
                } else {
                    format!("{selected}  {count}")
                };
            }
            Page::Info(d) => {
                keys[0] = if d.paired { send } else { pair };
                lines = vec![
                    d.name.clone(),
                    d.address.clone(),
                    kind(l, d).into(),
                    if d.opp {
                        "Object Push (OPP)"
                    } else {
                        tr(
                            "OPP support unknown",
                            "Поддержка OPP неизвестна",
                            "Compatibilidad OPP desconocida",
                        )
                    }
                    .into(),
                ];
            }
            Page::Pairing | Page::Prompt(..) => {
                keys[4] = cancel;
                title = tr("Pairing", "Сопряжение", "Vinculación").into();
                lines.push(peer.into());
                if let Page::Prompt(prompt, _, value) = &self.page {
                    match prompt {
                        Prompt::Confirm(c) if c.is_empty() || c.contains('-') => {
                            keys[0] = tr("Yes", "Да", "Sí");
                            lines.push(
                                if c.is_empty() {
                                    tr(
                                        "Allow pairing?",
                                        "Разрешить сопряжение?",
                                        "¿Permitir vinculación?",
                                    )
                                } else {
                                    tr(
                                        "Authorize this service?",
                                        "Разрешить доступ к службе?",
                                        "¿Autorizar este servicio?",
                                    )
                                }
                                .into(),
                            );
                            lines.push(c.clone());
                        }
                        Prompt::Confirm(c) => {
                            keys[0] = tr("Yes", "Да", "Sí");
                            lines.push(
                                tr(
                                    "Do the codes match?",
                                    "Коды совпадают?",
                                    "¿Coinciden los códigos?",
                                )
                                .into(),
                            );
                            lines.push(c.clone());
                        }
                        Prompt::Display(c) => {
                            lines.push(
                                tr(
                                    "Enter on the other device",
                                    "Введите на другом устройстве",
                                    "Introduzca en el otro dispositivo",
                                )
                                .into(),
                            );
                            lines.push(c.clone());
                        }
                        Prompt::Pin | Prompt::Passkey => {
                            lines.push(
                                if matches!(prompt, Prompt::Pin) {
                                    "PIN"
                                } else {
                                    tr("Passkey", "Код сопряжения", "Clave")
                                }
                                .into(),
                            );
                            lines.push(format!("{}▏", "*".repeat(value.chars().count())));
                            keys = ["Enter", "", "", "", "Esc"];
                        }
                    }
                } else {
                    lines.push(
                        tr(
                            "Waiting for the device…",
                            "Ожидание устройства…",
                            "Esperando al dispositivo…",
                        )
                        .into(),
                    )
                }
            }
            Page::PairError => {
                lines.push(
                    tr(
                        "Pairing failed",
                        "Сопряжение не удалось",
                        "Error de vinculación",
                    )
                    .into(),
                );
                keys[0] = scan;
            }
            Page::Preparing => {
                lines.push(
                    tr(
                        "Preparing files…",
                        "Подготовка файлов…",
                        "Preparando archivos…",
                    )
                    .into(),
                );
                keys[4] = cancel;
            }
            Page::Confirm => {
                title = tr(
                    "Send via Bluetooth?",
                    "Отправить по Bluetooth?",
                    "¿Enviar por Bluetooth?",
                )
                .into();
                lines.push(peer.into());
                lines.push(self.target.as_ref().unwrap().address.clone());
                lines.push(format!("{files}  {count} · {}", size(self.total)));
                lines.extend(
                    self.batch
                        .as_ref()
                        .unwrap()
                        .names()
                        .skip(self.confirm_index)
                        .take(4)
                        .map(str::to_owned),
                );
                status = format!("{} / {count}", self.confirm_index + 1);
                keys[0] = send;
            }
            Page::Sending => {
                title = format!("Bluetooth → {peer}");
                let stopping = self.cancel.load(Ordering::Acquire);
                if !stopping {
                    keys[0] = tr("Hide", "Сверн.", "Ocultar");
                    keys[4] = cancel
                } else {
                    keys = [""; 5]
                }
                lines.push(format!("{} / {count}", p.index + 1));
                lines.push(p.name.clone());
                lines.push(
                    if stopping {
                        tr("Cancelling…", "Отмена…", "Cancelando…")
                    } else if p.connecting {
                        tr("Connecting…", "Подключение…", "Conectando…")
                    } else if p.start.is_none() {
                        tr(
                            "Check the receiving device",
                            "Подтвердите приём на устройстве",
                            "Compruebe el dispositivo receptor",
                        )
                    } else {
                        tr("Sending…", "Передача…", "Enviando…")
                    }
                    .into(),
                );
                let done = p.base + p.current;
                lines.push(String::new());
                if self.total > 0 {
                    let percent = (done as u128 * 100 / self.total as u128).min(100) as u64;
                    bar = Some(percent);
                    lines.push(format!(
                        "{} / {}   {percent}%",
                        size(done),
                        size(self.total)
                    ));
                }
                if let Some((start, initial)) = p.start {
                    let elapsed = start.elapsed().as_secs_f64();
                    if elapsed >= 1.0 {
                        let rate = (p.current.saturating_sub(initial) as f64 / elapsed) as u64;
                        if rate > 0 {
                            lines.push(format!(
                                "{}{}   ~{} {}",
                                size(rate),
                                tr("/s", "/с", "/s"),
                                self.total.saturating_sub(done).div_ceil(rate),
                                tr("s", "с", "s")
                            ));
                        }
                    }
                }
            }
            Page::Failed(e, _) => {
                lines.push(p.name.clone());
                lines.push(problem(l, *e).into());
                keys = [retry, tr("Skip", "Пропуск", "Omitir"), "", "", cancel];
            }
            Page::Summary {
                sent,
                skipped,
                cancelled,
            } => {
                title = if *cancelled {
                    tr("Cancelled", "Передача отменена", "Envío cancelado")
                } else {
                    tr(
                        "Transfer finished",
                        "Передача завершена",
                        "Envío finalizado",
                    )
                }
                .into();
                lines.push(peer.into());
                lines.push(format!(
                    "{}  {sent} / {count}",
                    tr("Sent", "Отправлено", "Enviados")
                ));
                lines.push(format!(
                    "{}  {skipped}",
                    tr("Skipped", "Пропущено", "Omitidos")
                ));
                keys[0] = "OK";
            }
            Page::Problem(e) => {
                lines.push(problem(l, *e).into());
                keys[0] = scan;
            }
        }
        img.fill(chrome::rgb(t.background));
        chrome::bar(img, (0, 0, 320, 17), t);
        font::text(img, 6, 4, &title, t.text, 38);
        let start = highlight.unwrap_or(0usize).saturating_sub(6);
        for (i, line) in lines.iter().enumerate().skip(start).take(7) {
            let y = 21 + 14 * (i - start) as i32;
            if highlight == Some(i) {
                chrome::selection(img, (2, y, 316, 14), t);
            }
            font::text(
                img,
                6,
                y + 2,
                &crate::render::clip(line, 38),
                if captions.contains(&i) {
                    t.accent
                } else {
                    t.text
                },
                38,
            );
        }
        if let Some(n) = bar {
            chrome::rounded(img, (6, 65, 308, 8), 2, t.surface);
            if n > 0 {
                chrome::rounded(img, (6, 65, (308 * n / 100) as i32, 8), 2, t.accent);
            }
        }
        font::text(img, 6, 122, &status, t.muted, 38);
        chrome::bar(img, (0, 136, 320, 16), t);
        for (i, label) in keys.iter().enumerate() {
            font::centered(img, 32 + i as i32 * 64, 140, label, t.text, 7);
        }
    }
}
