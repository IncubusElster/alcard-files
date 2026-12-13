// SPDX-License-Identifier: GPL-3.0-or-later
//! GIO owns removable-media policy and GVfs owns MTP sessions. Keep the
//! monitor and its callbacks on the GUI thread, driven by the default context.
use crate::pane::size;
use alcard_l10n::Locale;
use gio::{glib, prelude::*};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Op {
    Open,
    Mount,
    Unmount,
    Eject,
    Details,
}
pub enum Outcome {
    Open(PathBuf),
    Info(String),
    Changed,
}
pub struct Medium {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub mtp: Option<String>,
    pub mounted: bool,
    pub volume: Option<gio::Volume>,
    pub mount: Option<gio::Mount>,
}
impl Medium {
    pub fn toggle(&self) -> Option<Op> {
        if self.mounted {
            self.mount
                .as_ref()
                .filter(|m| m.can_unmount())
                .map(|_| Op::Unmount)
        } else {
            self.volume
                .as_ref()
                .filter(|v| v.can_mount())
                .map(|_| Op::Mount)
        }
    }
    pub fn can_eject(&self) -> bool {
        self.mtp.is_none()
            && self.volume.as_ref().is_some_and(|v| {
                v.can_eject() || v.drive().is_some_and(|d| d.can_stop() || d.can_eject())
            })
    }
    fn details(&self) -> String {
        let mut lines = vec![self.name.clone()];
        if self.mtp.is_some() {
            lines.push("Android · MTP".into())
        }
        if let Some(v) = &self.volume {
            for key in ["unix-device", "uuid"] {
                if let Some(value) = v.identifier(key) {
                    lines.push(value.to_string())
                }
            }
        }
        if let Some(p) = &self.path {
            lines.push(p.display().to_string())
        }
        lines.join("\n")
    }
}
fn visible_device(dev: &str, root: Option<&Path>) -> bool {
    let Some(node) = dev.strip_prefix("/dev/") else {
        return false;
    };
    if !node.starts_with("sd")
        || !node[2..].starts_with(|c: char| c.is_ascii_lowercase())
        || node.contains('/')
    {
        return false;
    }
    root.is_none_or(|p| {
        p.starts_with("/media") || p.starts_with("/run/media") || p.starts_with("/mnt")
    })
}
fn inspect(mon: &gio::VolumeMonitor) -> Vec<Medium> {
    let mut out = Vec::new();
    for v in mon.volumes() {
        let m = v.get_mount();
        let root = m.as_ref().map(|m| m.root());
        let uri = root
            .clone()
            .or_else(|| v.activation_root())
            .map(|f| f.uri().to_string());
        let mtp = uri.filter(|s| s.starts_with("mtp://"));
        let path = root.and_then(|f| f.path());
        let dev = v
            .identifier("unix-device")
            .map(|v| v.to_string())
            .unwrap_or_default();
        if mtp.is_none() && !visible_device(&dev, path.as_deref()) {
            continue;
        }
        let id = mtp.clone().unwrap_or(dev);
        out.push(Medium {
            id,
            name: v.name().to_string(),
            path,
            mtp,
            mounted: m.is_some(),
            volume: Some(v),
            mount: m,
        });
    }
    for m in mon.mounts() {
        if m.is_shadowed() {
            continue;
        }
        let root = m.root();
        if let Some(v) = m.volume() {
            if let Some(dev) = v.identifier("unix-device") {
                if dev.starts_with("/dev/") && !visible_device(&dev, None) {
                    continue;
                }
            }
        }
        let Some(path) = root.path() else { continue };
        let uri = root.uri().to_string();
        let mtp = uri.starts_with("mtp://").then_some(uri.clone());
        if mtp.is_none() && !(path.starts_with("/run/media") || path.starts_with("/media")) {
            continue;
        }
        if out
            .iter()
            .any(|d| d.path.as_ref() == Some(&path) || d.id == uri)
        {
            continue;
        }
        out.push(Medium {
            id: uri,
            name: m.name().into(),
            path: Some(path),
            mtp,
            mounted: true,
            volume: None,
            mount: Some(m),
        });
    }
    out.sort_by_cached_key(|d| (d.name.to_lowercase(), d.id.clone()));
    out
}

struct Pending {
    id: String,
    op: Op,
    cancel: gio::Cancellable,
    response: mpsc::Receiver<Result<Option<String>, glib::Error>>,
    mounted: Option<Instant>,
}
#[derive(Default)]
pub struct Storage {
    monitor: Option<gio::VolumeMonitor>,
    pub media: Vec<Medium>,
    dirty: Rc<Cell<bool>>,
    pending: Option<Pending>,
}
impl Storage {
    pub fn enable(&mut self) {
        let m = gio::VolumeMonitor::get();
        macro_rules! watch {($($event:ident),*)=>{$({
            let dirty=self.dirty.clone();
            m.$event(move|_,_|dirty.set(true));
        })*}}
        watch!(
            connect_volume_added,
            connect_volume_removed,
            connect_volume_changed,
            connect_mount_added,
            connect_mount_removed,
            connect_mount_changed
        );
        self.media = inspect(&m);
        self.monitor = Some(m);
    }
    pub fn refresh(&self) {
        self.dirty.set(true);
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&mut self) {
        if let Some(p) = &self.pending {
            p.cancel.cancel()
        }
    }
    pub fn get(&self, id: &str) -> Option<&Medium> {
        self.media.iter().find(|d| d.id == id)
    }
    pub fn remote(&self, path: &Path) -> bool {
        self.media
            .iter()
            .any(|m| m.mtp.is_some() && m.path.as_ref().is_some_and(|p| path.starts_with(p)))
    }
    pub fn mtp_roots(&self) -> Vec<(PathBuf, String)> {
        self.media
            .iter()
            .filter_map(|m| Some((m.path.clone()?, m.mtp.clone()?)))
            .collect()
    }
    pub fn start(&mut self, id: &str, op: Op, l: Locale) -> Result<Option<Outcome>, String> {
        let unavailable = l.text(
            "Device unavailable",
            "Устройство недоступно",
            "Dispositivo no disponible",
        );
        let d = self.get(id).ok_or(unavailable)?;
        let (tx, response) = mpsc::channel();
        let cancel = gio::Cancellable::new();
        let flags = gio::MountUnmountFlags::NONE;
        let done = move |r: Result<(), glib::Error>| {
            let _ = tx.send(r.map(|_| None));
        };
        match op {
            Op::Details => {
                let text = d.details();
                let Some(m) = &d.mount else {
                    return Ok(Some(Outcome::Info(text)));
                };
                let (sender, rx) = mpsc::channel();
                m.root().query_filesystem_info_async(
                    "filesystem::type,filesystem::size,filesystem::free",
                    glib::Priority::DEFAULT,
                    Some(&cancel),
                    move |info| {
                        let mut text = text;
                        if let Ok(info) = info {
                            if let Some(kind) = info.attribute_string("filesystem::type") {
                                text.push_str(&format!("\n{kind}"))
                            }
                            for (key, label) in [
                                ("filesystem::size", l.text("Size", "Размер", "Tamaño")),
                                ("filesystem::free", l.text("Free", "Свободно", "Libre")),
                            ] {
                                if info.has_attribute(key) {
                                    text.push_str(&format!(
                                        "\n{label}  {}",
                                        size(info.attribute_uint64(key))
                                    ))
                                }
                            }
                        }
                        let _ = sender.send(Ok(Some(text)));
                    },
                );
                self.pending = Some(Pending {
                    id: id.into(),
                    op,
                    cancel,
                    response: rx,
                    mounted: None,
                });
                return Ok(None);
            }
            Op::Open if d.mounted => {
                return Ok(Some(Outcome::Open(
                    d.path.clone().ok_or_else(|| missing_path(l))?,
                )))
            }
            Op::Open | Op::Mount => {
                let v = d
                    .volume
                    .as_ref()
                    .filter(|v| v.can_mount())
                    .ok_or(unavailable)?;
                v.mount(
                    gio::MountMountFlags::NONE,
                    gio::MountOperation::NONE,
                    Some(&cancel),
                    done,
                );
            }
            Op::Unmount => {
                d.mount
                    .as_ref()
                    .filter(|m| m.can_unmount())
                    .ok_or(unavailable)?
                    .unmount_with_operation(flags, gio::MountOperation::NONE, Some(&cancel), done);
            }
            Op::Eject => {
                let v = d
                    .volume
                    .as_ref()
                    .filter(|_| d.can_eject())
                    .ok_or(unavailable)?;
                if let Some(drive) = v.drive().filter(|dr| dr.can_stop() || dr.can_eject()) {
                    if drive.can_stop() {
                        drive.stop(flags, gio::MountOperation::NONE, Some(&cancel), done)
                    } else {
                        drive.eject_with_operation(
                            flags,
                            gio::MountOperation::NONE,
                            Some(&cancel),
                            done,
                        )
                    }
                } else {
                    v.eject_with_operation(flags, gio::MountOperation::NONE, Some(&cancel), done)
                }
            }
        }
        self.pending = Some(Pending {
            id: id.into(),
            op,
            cancel,
            response,
            mounted: None,
        });
        Ok(None)
    }
    pub fn changes(&mut self) -> Option<Vec<PathBuf>> {
        let m = self.monitor.as_ref()?;
        let main = glib::MainContext::default();
        for _ in 0..32 {
            if !main.iteration(false) {
                break;
            }
        }
        if !self.dirty.replace(false) {
            return None;
        }
        let updated = inspect(m);
        let old = std::mem::replace(&mut self.media, updated);
        Some(
            old.into_iter()
                .filter_map(|d| d.path)
                .filter(|path| !self.media.iter().any(|d| d.path.as_ref() == Some(path)))
                .collect(),
        )
    }
    pub fn result(&mut self, l: Locale) -> Option<Result<Outcome, String>> {
        let mut p = self.pending.take()?;
        if p.mounted.is_none() {
            match p.response.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    self.pending = Some(p);
                    return None;
                }
                Err(_) => {
                    return Some(Err(l
                        .text(
                            "Service unavailable",
                            "Служба недоступна",
                            "Servicio no disponible",
                        )
                        .into()))
                }
                Ok(Err(e)) => {
                    self.refresh();
                    if e.matches(gio::IOErrorEnum::Cancelled) {
                        return Some(Ok(Outcome::Changed));
                    }
                    let msg = if e.matches(gio::IOErrorEnum::Busy) {
                        l.text(
                            "Drive busy. Close open files.",
                            "Диск занят. Закройте файлы.",
                            "Disco ocupado. Cierre los archivos.",
                        )
                        .to_string()
                    } else if self.get(&p.id).is_some_and(|d| d.mtp.is_some()) {
                        format!("{}\n{e}", missing_path(l))
                    } else {
                        e.to_string()
                    };
                    return Some(Err(msg));
                }
                Ok(Ok(Some(text))) => return Some(Ok(Outcome::Info(text))),
                Ok(Ok(None)) => {
                    self.refresh();
                    if p.op != Op::Open {
                        return Some(Ok(Outcome::Changed));
                    }
                    p.mounted = Some(Instant::now());
                }
            }
        }
        if p.cancel.is_cancelled() {
            return Some(Ok(Outcome::Changed));
        }
        if let Some(path) = self.get(&p.id).and_then(|d| d.path.clone()) {
            return Some(Ok(Outcome::Open(path)));
        }
        if p.mounted.unwrap().elapsed() > Duration::from_secs(5) {
            return Some(Err(missing_path(l)));
        }
        self.refresh();
        self.pending = Some(p);
        None
    }
}
fn missing_path(l: Locale) -> String {
    l.text(
        "Check GVfs. Unlock Android and select File transfer (MTP).",
        "Проверьте GVfs. Разблокируйте Android и выберите «Передача файлов» (MTP).",
        "Compruebe GVfs. Desbloquee Android y elija transferir archivos (MTP).",
    )
    .into()
}

#[cfg(test)]
mod tests;
