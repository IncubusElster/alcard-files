// SPDX-License-Identifier: GPL-3.0-or-later
//! The share overlay owns its own selection and work queue. It never changes the
//! file manager's clipboard, current panel, marks or local copy worker.
use crate::browser::{navigate, Key};
use alcard_bluetooth::{
    self as bt,
    pairing::{self, Prompt},
    Device,
};
use alcard_share::{Batch, Decision, Error, Event};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::Instant,
};
use zeroize::Zeroizing;
mod view;

enum Page {
    Channels,
    Zip,
    Power,
    Devices,
    Info(Device),
    Pairing,
    Prompt(Prompt, Option<pairing::Reply>, Zeroizing<String>),
    Preparing,
    Confirm,
    Sending,
    Failed(Error, mpsc::Sender<Decision>),
    Summary {
        sent: usize,
        skipped: usize,
        cancelled: bool,
    },
    Problem(Error),
    PairError,
}
enum Update {
    Devices(Vec<Device>),
    Scan(Result<(), bt::Error>),
    Ready(Result<Batch, Error>),
    Transfer(Event),
}
#[derive(Default)]
struct Progress {
    name: String,
    index: usize,
    base: u64,
    bytes: u64,
    current: u64,
    start: Option<(Instant, u64)>,
    connecting: bool,
}
pub struct Share {
    pub hidden: bool,
    paths: Vec<PathBuf>,
    page: Page,
    list: Vec<Device>,
    index: usize,
    target: Option<Device>,
    pairing: Option<pairing::Session>,
    rx: Option<mpsc::Receiver<Update>>,
    cancel: Arc<AtomicBool>,
    batch: Option<Batch>,
    total: u64,
    progress: Progress,
    confirm_index: usize,
    scan_error: bool,
}
impl Drop for Share {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Share {
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            hidden: false,
            paths,
            page: Page::Channels,
            list: vec![],
            index: 0,
            target: None,
            pairing: None,
            rx: None,
            cancel: Arc::default(),
            batch: None,
            total: 0,
            progress: Progress::default(),
            confirm_index: 0,
            scan_error: false,
        }
    }
    pub fn editing(&self) -> bool {
        matches!(self.page, Page::Prompt(Prompt::Pin | Prompt::Passkey, ..))
    }
    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.rx = None;
        self.pairing = None;
        self.batch = None;
    }
    fn worker(&mut self, job: impl FnOnce(mpsc::Sender<Update>, Arc<AtomicBool>) + Send + 'static) {
        self.cancel.store(true, Ordering::Release);
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        thread::spawn(move || job(tx, cancel));
    }
    fn scan(&mut self, power: bool) {
        self.stop();
        self.scan_error = false;
        self.page = Page::Devices;
        self.worker(move |tx, cancel| {
            let result = bt::discover(power, &cancel, |d| {
                let _ = tx.send(Update::Devices(d));
            });
            let _ = tx.send(Update::Scan(result));
        });
    }
    fn select(&mut self, device: Device) {
        self.stop();
        if device.paired {
            self.target = Some(device);
            self.prepare();
        } else {
            self.pairing = Some(pairing::Session::start(device.address.clone()));
            self.target = Some(device);
            self.page = Page::Pairing;
        }
    }
    fn prepare(&mut self) {
        let paths = self.paths.clone();
        self.confirm_index = 0;
        self.page = Page::Preparing;
        self.worker(move |tx, cancel| {
            let result = alcard_share::prepare(paths, &gio::glib::user_cache_dir(), &cancel);
            let _ = tx.send(Update::Ready(result));
        });
    }
    fn send(&mut self) {
        let (Some(batch), Some(peer)) = (self.batch.take(), self.target.clone()) else {
            return;
        };
        self.page = Page::Sending;
        self.worker(move |tx, cancel| {
            alcard_share::send(batch, &peer, &cancel, |e| {
                let _ = tx.send(Update::Transfer(e));
            })
        });
    }
    fn pairing_event(&mut self, event: pairing::Event) {
        match event {
            pairing::Event::Prompt(p, r) => self.page = Page::Prompt(p, r, Zeroizing::default()),
            pairing::Event::PromptClosed => self.page = Page::Pairing,
            pairing::Event::Done(result) => {
                self.pairing = None;
                if result.is_ok() {
                    if let Some(d) = self.list.get_mut(self.index) {
                        d.paired = true
                    }
                    self.prepare();
                } else {
                    self.page = Page::PairError;
                }
            }
        }
    }
    fn update(&mut self, event: Update) {
        match event {
            Update::Devices(list) => {
                let old = self.list.get(self.index);
                self.index = old
                    .and_then(|d| list.iter().position(|x| x.address == d.address))
                    .unwrap_or(0);
                self.list = list;
            }
            Update::Scan(result) => {
                self.rx = None;
                match result {
                    Err(bt::Error::PoweredOff) => self.page = Page::Power,
                    Err(bt::Error::Discovery) if !self.list.is_empty() => self.scan_error = true,
                    Err(e) => self.page = Page::Problem(Error::Bluetooth(e)),
                    _ => {}
                }
            }
            Update::Ready(result) => {
                self.rx = None;
                match result {
                    Ok(batch) => {
                        self.total = batch.total();
                        self.batch = Some(batch);
                        self.page = Page::Confirm;
                    }
                    Err(e) => self.page = Page::Problem(e),
                }
            }
            Update::Transfer(e) => match e {
                Event::File {
                    index,
                    name,
                    base,
                    bytes,
                } => {
                    self.page = Page::Sending;
                    self.progress = Progress {
                        index,
                        name,
                        base,
                        bytes,
                        ..Default::default()
                    };
                }
                Event::Connecting => self.progress.connecting = true,
                Event::Waiting => self.progress.connecting = false,
                Event::Progress(n) => {
                    self.progress.connecting = false;
                    self.progress
                        .start
                        .get_or_insert_with(|| (Instant::now(), n));
                    self.progress.current = n;
                }
                Event::Failed(e, tx) => self.page = Page::Failed(e, tx),
                Event::Finished {
                    sent,
                    skipped,
                    cancelled,
                } => {
                    self.rx = None;
                    self.page = Page::Summary {
                        sent,
                        skipped,
                        cancelled,
                    };
                }
            },
        }
    }
    pub fn poll(&mut self) -> bool {
        let mut dirty = false;
        while let Some(s) = &self.pairing {
            match s.events.try_recv() {
                Ok(event) => self.pairing_event(event),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.pairing = None;
                    self.page = Page::PairError;
                }
            }
            dirty = true;
        }
        while let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(event) => self.update(event),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.rx = None;
                    self.page = Page::Problem(Error::Io);
                }
            }
            dirty = true;
        }
        dirty
    }
    /// Returns true when the entire overlay can be dismissed.
    pub fn input(&mut self, key: Key) -> bool {
        let ok = matches!(key, Key::Enter | Key::Soft(0));
        if matches!(key, Key::Esc | Key::Soft(4)) {
            match self.page {
                Page::Channels | Page::Summary { .. } => return true,
                Page::Sending | Page::Failed(..) => {
                    self.cancel.store(true, Ordering::Release);
                    self.page = Page::Sending;
                }
                Page::Zip | Page::Devices | Page::Power | Page::Problem(_) => {
                    self.stop();
                    self.page = Page::Channels;
                }
                Page::Info(_) => self.page = Page::Devices,
                _ => {
                    self.stop();
                    self.page = Page::Devices;
                }
            }
            return false;
        }
        match &mut self.page {
            Page::Channels if ok => {
                if self.paths.iter().any(|p| p.is_dir()) {
                    self.page = Page::Zip;
                } else {
                    self.scan(false)
                }
            }
            Page::Power if ok => self.scan(true),
            Page::Zip | Page::Problem(_) if ok => self.scan(false),
            Page::Devices => {
                if key == Key::Soft(3) {
                    self.scan(false);
                } else if let Some(d) = self.list.get(self.index).cloned() {
                    if ok {
                        self.select(d)
                    } else if key == Key::Soft(1) {
                        self.page = Page::Info(d);
                    } else {
                        navigate(&mut self.index, self.list.len(), key)
                    }
                }
            }
            Page::Info(d) if ok => {
                let d = d.clone();
                self.select(d);
            }
            Page::Prompt(prompt, reply, text) => {
                if ok {
                    let valid = match prompt {
                        Prompt::Confirm(_) => true,
                        Prompt::Pin | Prompt::Passkey => !text.is_empty(),
                        Prompt::Display(_) => false,
                    };
                    if valid {
                        if let Some(tx) = reply.take() {
                            let _ = tx.try_send(text.to_string());
                        }
                        self.page = Page::Pairing;
                    }
                } else {
                    match key {
                        Key::Text(c)
                            if matches!(prompt, Prompt::Pin)
                                && text.len() + c.len_utf8() <= 16
                                && !c.is_control() =>
                        {
                            text.push(c)
                        }
                        Key::Text(c)
                            if matches!(prompt, Prompt::Passkey)
                                && text.len() < 6
                                && c.is_ascii_digit() =>
                        {
                            text.push(c)
                        }
                        Key::Erase => {
                            text.pop();
                        }
                        Key::Clear => text.clear(),
                        _ => {}
                    }
                }
            }
            Page::PairError if ok => self.scan(false),
            Page::Confirm if ok => self.send(),
            Page::Confirm => navigate(&mut self.confirm_index, self.paths.len(), key),
            Page::Sending if ok && !self.cancel.load(Ordering::Acquire) => self.hidden = true,
            Page::Failed(_, tx) if ok || key == Key::Soft(1) => {
                if !ok {
                    self.total = self.total.saturating_sub(self.progress.bytes);
                    self.progress.current = 0;
                }
                let _ = tx.send(if ok { Decision::Retry } else { Decision::Skip });
                self.page = Page::Sending;
            }
            Page::Summary { .. } if ok => return true,
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod integration;
#[cfg(test)]
mod tests;
