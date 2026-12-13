// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::browser::{Action, Browser, Dialog};
use alcard_l10n::Locale;
use alcard_ui::theme::Theme;
use std::{fs, time::Duration};
use tiny_skia::Pixmap;

fn phone(n: usize) -> Device {
    Device {
        name: format!("Pixel {n}"),
        address: format!("AA:BB:CC:DD:EE:{n:02}"),
        paired: n < 3,
        opp: true,
        icon: "phone".into(),
        source: "00:11:22:33:44:55".into(),
    }
}
fn frame(s: &Share, l: Locale) -> Pixmap {
    let mut img = Pixmap::new(320, 152).unwrap();
    s.paint(&mut img, l, &Theme::graphite());
    img
}
#[test]
fn clipboard_has_priority_and_context_share_keeps_the_cut() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("notes");
    fs::write(&file, "notes").unwrap();
    let mut b = Browser::new(home.path().into(), None, Locale::Ru).unwrap();
    b.input(Key::Soft(2));
    assert!(matches!(b.foreground().unwrap().page, Page::Channels));
    b.input(Key::Esc);
    let clipboard = Some((vec![file.clone()], true));
    b.clip = clipboard.clone();
    b.input(Key::Soft(1));
    let Dialog::Menu(_, actions, index) = &mut b.dialog else {
        panic!()
    };
    *index = actions
        .iter()
        .position(|(_, a)| matches!(a, Action::Share))
        .unwrap();
    b.input(Key::Enter);
    assert_eq!(
        b.foreground().unwrap().paths.as_slice(),
        std::slice::from_ref(&file)
    );
    b.input(Key::Esc);
    assert_eq!(b.clip, clipboard);
    assert_eq!(b.pane().selected_path(), Some(file));
    b.input(Key::Soft(2));
    assert!(b.share.is_none());
    if let Some(job) = &b.job {
        job.cancel.store(true, Ordering::Release)
    }
}
#[test]
fn softkeys_minimize_resume_and_cancel_without_losing_selection() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("a"), "ok").unwrap();
    let mut b = Browser::new(home.path().into(), None, Locale::En).unwrap();
    b.input(Key::Soft(2));
    let share = b.share.as_mut().unwrap();
    share.page = Page::Sending;
    let cancel = share.cancel.clone();
    b.input(Key::Soft(0));
    assert!(b.foreground().is_none());
    b.input(Key::Right);
    assert_eq!(b.tab, 1);
    b.input(Key::Soft(2));
    assert!(b.foreground().is_some());
    b.input(Key::Esc);
    assert!(cancel.load(Ordering::Acquire));
    b.share
        .as_mut()
        .unwrap()
        .update(Update::Transfer(Event::Finished {
            sent: 0,
            skipped: 0,
            cancelled: true,
        }));
    b.input(Key::Enter);
    assert!(b.share.is_none());
    assert_eq!(b.tab, 1);
}
#[test]
fn pairing_passkey_is_numeric_masked_and_cancellable() {
    let mut s = Share::new(vec!["/test".into()]);
    s.page = Page::Prompt(Prompt::Passkey, None, Zeroizing::default());
    assert!(s.editing());
    for c in "x04 56789".chars() {
        s.input(Key::Text(c));
    }
    let a = frame(&s, Locale::Ru);
    let Page::Prompt(_, _, text) = &mut s.page else {
        panic!()
    };
    assert_eq!(text.as_str(), "045678");
    **text = "111111".into();
    assert_eq!(a.data(), frame(&s, Locale::Ru).data());
    s.input(Key::Esc);
    assert!(matches!(s.page, Page::Devices));
}
#[test]
fn selection_tracks_address_and_the_display_fits_each_locale() {
    let mut s = Share::new(vec!["/one".into(), "/two".into(), "/three".into()]);
    s.page = Page::Devices;
    s.update(Update::Devices((2..5).map(phone).collect()));
    s.input(Key::Down);
    s.update(Update::Devices((1..6).map(phone).collect()));
    assert_eq!(s.list[s.index], phone(3));
    s.input(Key::Soft(1));
    assert!(matches!(s.page, Page::Info(_)));
    s.input(Key::Esc);
    for l in Locale::ALL {
        let img = frame(&s, l);
        assert_ne!(
            img.data(),
            frame(&Share::new(vec!["/file".into()]), l).data()
        );
    }
    s.target = Some(phone(3));
    s.total = 12_000_000;
    s.update(Update::Transfer(Event::File {
        index: 1,
        name: "IMG_20261213_153042.jpg".into(),
        bytes: 6_000_000,
        base: 3_000_000,
    }));
    s.update(Update::Transfer(Event::Progress(3_400_000)));
    s.progress.start = Some((Instant::now() - Duration::from_secs(20), 128));
    for l in Locale::ALL {
        let img = frame(&s, l);
        assert_ne!(img.pixel(16, 68).unwrap(), img.pixel(300, 68).unwrap());
    }
    let (tx, rx) = mpsc::channel();
    s.update(Update::Transfer(Event::Failed(Error::Io, tx)));
    s.input(Key::Soft(1));
    assert!(matches!(rx.recv().unwrap(), Decision::Skip));
    assert_eq!(s.total, 6_000_000);
}
