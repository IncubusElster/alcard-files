// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
#[test]
fn system_mounts_are_not_removable_devices() {
    for dev in [
        "/dev/mmcblk0p1",
        "/dev/mmcblk0p2",
        "/dev/loop1",
        "/dev/zram0",
    ] {
        assert!(!visible_device(dev, None))
    }
    for path in ["/", "/boot", "/sysroot", "/ostree/deploy"] {
        assert!(!visible_device("/dev/sda1", Some(Path::new(path))))
    }
    assert!(visible_device("/dev/sdb2", None));
    assert!(visible_device(
        "/dev/sdb2",
        Some(Path::new("/run/media/a/My disk"))
    ));
}
