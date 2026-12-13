use super::{
    browser::{flatpak, Browser, Dialog, Key},
    pane::Sort,
    transfer::{self, Conflict, Event, Task},
};
use alcard_l10n::Locale;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    time::Duration,
};
fn paste(src: &Path, dir: &Path, cut: bool, choice: Conflict) -> Result<(), String> {
    let job = transfer::start(
        vec![src.to_owned()],
        Task::Paste {
            dir: dir.to_owned(),
            cut,
        },
    );
    loop {
        match job.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Conflict(_, _, tx) => tx.send(choice).unwrap(),
            Event::Finished(r) => return r,
            _ => {}
        }
    }
}
#[test]
fn copies_and_moves_across_panels_without_overwriting_on_rename_or_cancel() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("other");
    fs::create_dir(&dir).unwrap();
    let src = tmp.path().join("Книга '1'.txt");
    let dst = dir.join(src.file_name().unwrap());
    fs::write(&src, b"new").unwrap();
    fs::write(&dst, b"old").unwrap();
    assert!(paste(&src, &dir, true, Conflict::Cancel).is_err());
    assert_eq!(fs::read(&src).unwrap(), b"new");
    paste(&src, &dir, false, Conflict::Skip).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"old");
    paste(&src, &dir, false, Conflict::Keep).unwrap();
    assert_eq!(fs::read(dir.join("Книга '1' (2).txt")).unwrap(), b"new");
    assert!(transfer::rename_new(&src, &dst).is_err());
    paste(&src, &dir, true, Conflict::Replace).unwrap();
    assert!(!src.exists());
    assert_eq!(fs::read(dst).unwrap(), b"new");
}
#[test]
fn recursive_copy_keeps_links_and_rejects_descendants() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("tree");
    let to = tmp.path().join("out");
    fs::create_dir_all(src.join("nested")).unwrap();
    fs::create_dir(&to).unwrap();
    fs::write(src.join("nested/game"), b"ok").unwrap();
    symlink("nested/game", src.join("link")).unwrap();
    assert!(paste(&src, &src.join("nested"), false, Conflict::Replace).is_err());
    paste(&src, &to, false, Conflict::Skip).unwrap();
    assert_eq!(
        fs::read_link(to.join("tree/link")).unwrap(),
        PathBuf::from("nested/game")
    );
}
#[test]
fn search_is_live_and_escape_restores_selection_and_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("Alpha"), b"a").unwrap();
    fs::write(dir.join("Beta"), b"b").unwrap();
    let mut b = Browser::new(dir.into(), None, Locale::En).unwrap();
    b.sort = Sort::Name;
    b.panes[0].list(dir, false, Sort::Name).unwrap();
    b.input(Key::Down);
    b.input(Key::Soft(3));
    b.input(Key::Text('a'));
    b.input(Key::Text('l'));
    assert_eq!(b.pane().visible.len(), 1);
    b.input(Key::Text('7'));
    assert!(b.pane().visible.is_empty());
    b.input(Key::Erase);
    assert_eq!(b.pane().visible.len(), 1);
    b.input(Key::Esc);
    assert_eq!(b.pane().selected().unwrap().name, "Beta");
    b.input(Key::Right);
    assert_eq!(b.tab, 1);
    assert!(b.pane().query.is_empty());
    b.input(Key::Left);
    assert_eq!(b.pane().selected().unwrap().name, "Beta");
}
#[test]
fn package_launch_needs_explicit_confirmation() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("пример с пробелом.flatpakref");
    fs::write(&path, b"sample").unwrap();
    let mut b = Browser::new(tmp.path().into(), None, Locale::Ru).unwrap();
    b.input(Key::Enter);
    assert!(matches!(b.dialog, Dialog::Confirm(..)));
    b.input(Key::Esc);
    assert_eq!(b.pane().selected_path().unwrap(), path);
    for ext in ["flatpak", "FLATPAKREF", "flatpakrepo"] {
        assert!(flatpak(&PathBuf::from(format!("game.{ext}"))));
    }
    assert!(!flatpak(Path::new("game.flatpak.txt")));
    assert!(transfer::child(tmp.path(), "../escape").is_err());
}

#[test]
fn restores_only_the_selected_trashed_file() {
    // Trash resolves its XDG paths once per process. Scope both the item and Trash
    // to this test, even when Cargo runs the rest of the suite concurrently.
    if std::env::var_os("ALCARD_FILES_TEST_TRASH").is_none() {
        let sandbox = tempfile::tempdir().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::restores_only_the_selected_trashed_file"])
            .env("ALCARD_FILES_TEST_TRASH", "1")
            .env("HOME", sandbox.path())
            .env("XDG_DATA_HOME", sandbox.path())
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let temp = tempfile::tempdir_in(gio::glib::user_data_dir()).unwrap();
    let path = temp.path().join("restore-me");
    fs::write(&path, b"before trash").unwrap();
    let job = transfer::start(vec![path.clone()], Task::Trash);
    loop {
        if let Event::Finished(result) = job.rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            result.unwrap();
            break;
        }
    }
    assert!(!path.exists());
    let item = trash::os_limited::list()
        .unwrap()
        .into_iter()
        .find(|item| item.original_path() == path)
        .unwrap();
    trash::os_limited::restore_all([item]).unwrap();
    assert_eq!(fs::read(path).unwrap(), b"before trash");
}
#[test]
fn sidebar_keeps_other_tab_and_foreign_bookmarks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Загрузки #1");
    fs::create_dir(&dir).unwrap();
    let mut b = Browser::new(tmp.path().into(), None, Locale::Ru).unwrap();
    b.sidebar.file = tmp.path().join("bookmarks");
    fs::write(&b.sidebar.file, "sftp://example.invalid/ Share\n").unwrap();
    for key in [Key::Soft(1), Key::Down, Key::Enter, Key::Left, Key::End] {
        b.input(key)
    }
    assert!(b.sidebar.open && b.sidebar.contains(&dir));
    assert_eq!(b.sidebar.current().unwrap().name, "Загрузки #1");
    for key in [
        Key::Soft(1),
        Key::Enter,
        Key::Clear,
        Key::Text('Т'),
        Key::Enter,
        Key::Soft(3),
    ] {
        b.input(key)
    }
    assert_eq!(b.sidebar.current().unwrap().name, "Т");
    b.input(Key::Enter);
    assert_eq!(b.pane().dir, dir);
    assert_eq!(b.panes[1].dir, tmp.path());
    assert!(!b.sidebar.open);
    for key in [
        Key::Left,
        Key::End,
        Key::Soft(1),
        Key::End,
        Key::Up,
        Key::Enter,
        Key::Right,
    ] {
        b.input(key)
    }
    assert!(!b.sidebar.open);
    assert_eq!(
        fs::read_to_string(&b.sidebar.file).unwrap(),
        "sftp://example.invalid/ Share\n"
    );
    assert!(dir.is_dir());
}
#[test]
fn gio_copy_roundtrip_keeps_source_and_disallows_cut_and_replace() {
    use gio::prelude::*;
    let tmp = tempfile::tempdir().unwrap();
    let device = tmp.path().join("phone");
    let local = tmp.path().join("local");
    fs::create_dir(&device).unwrap();
    fs::create_dir(&local).unwrap();
    let src = tmp.path().join("фото #1");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("100%"), b"payload").unwrap();
    let copy = |src: &Path, dir: &Path, cut| {
        let job = transfer::start_on(
            vec![src.into()],
            Task::Paste {
                dir: dir.into(),
                cut,
            },
            vec![(device.clone(), gio::File::for_path(&device).uri().into())],
        );
        loop {
            match job.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Conflict(_, allowed, tx) => {
                    assert!(!allowed);
                    tx.send(Conflict::Skip).unwrap()
                }
                Event::Finished(r) => break r,
                _ => {}
            }
        }
    };
    assert!(copy(&src, &device, true).is_err());
    copy(&src, &device, false).unwrap();
    copy(&src, &device, false).unwrap();
    copy(&device.join("фото #1"), &local, false).unwrap();
    assert_eq!(fs::read(local.join("фото #1/100%")).unwrap(), b"payload");
    assert!(src.is_dir());
}
