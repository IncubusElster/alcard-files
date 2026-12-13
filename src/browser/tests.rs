// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
#[test]
fn disconnect_resets_both_tabs_and_clipboard() {
    let tmp = tempfile::tempdir().unwrap();
    let usb = tmp.path().join("usb");
    fs::create_dir(&usb).unwrap();
    let mut b = Browser::new(tmp.path().into(), Some(&usb), Locale::En).unwrap();
    b.load(1, &usb).unwrap();
    b.clip = Some((vec![usb.join("file")], true));
    b.removed(&usb);
    assert!(b.panes.iter().all(|p| p.dir == tmp.path()));
    assert!(b.clip.is_none());
}
