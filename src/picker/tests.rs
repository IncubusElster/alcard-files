use super::*;
#[test]
fn suggested_batch_names_cannot_escape_or_overwrite_other_files() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["/file", "dir/file", ".", "..", ""] {
        assert!(save_names(folder.path(), &[name.as_bytes().to_vec()]).is_err());
    }
    fs::write(folder.path().join("file.txt"), "original").unwrap();
    let names = vec![b"file.txt".to_vec(); 2];
    let paths = save_names(folder.path(), &names).unwrap();
    assert_eq!(
        paths,
        [
            folder.path().join("file (1).txt"),
            folder.path().join("file (2).txt")
        ]
    );
    assert!(paths.iter().all(|p| !p.exists()));
    assert_eq!(
        fs::read(folder.path().join("file.txt")).unwrap(),
        b"original"
    );
}

fn dialog(dir: &Path, mode: &str) -> Picker {
    let r = serde_json::from_value(serde_json::json!({
        "app":"org.example.Test","title":"Select","mode":mode,"multiple":true,
        "folder":dir.as_os_str().as_bytes(),"name":"test.txt","files":[b"test.txt",b"test.txt"]
    }))
    .unwrap();
    Picker::new(r, Locale::Ru).unwrap()
}

#[test]
fn live_filter_can_be_cancelled_and_selection_preserves_raw_names() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join(OsStr::from_bytes(b"raw\xff.txt"));
    fs::write(&path, "").unwrap();
    fs::write(d.path().join("other"), "").unwrap();
    let mut p = dialog(d.path(), "Open");
    p.input(Key::End);
    p.input(Key::Soft(3));
    p.input(Key::Text('o'));
    assert_eq!(p.pane.visible.len(), 1);
    p.input(Key::Text('8'));
    assert!(p.pane.visible.is_empty() && !p.exit);
    p.input(Key::Esc);
    assert_eq!(p.pane.selected_path(), Some(path.clone()));
    p.input(Key::Soft(1));
    p.input(Key::Up);
    p.input(Key::Soft(1));
    p.input(Key::Soft(0));
    let selected = p.selection.unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[1], path.as_os_str().as_bytes());
}

#[test]
fn directory_only_and_cancel() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("file"), "").unwrap();
    let mut p = dialog(d.path(), "Directory");
    assert!(p.pane.entries.iter().all(|e| e.folder));
    p.input(Key::Soft(1));
    assert!(p.marked.is_empty());
    p.input(Key::Soft(0));
    assert_eq!(
        p.selection.unwrap()[0],
        d.path().canonicalize().unwrap().as_os_str().as_bytes()
    );
    let mut p = dialog(d.path(), "Open");
    p.input(Key::Soft(4));
    assert!(p.exit && p.selection.is_none());
}

#[test]
fn overwrite_requires_confirmation_and_rejects_changed_target() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("test.txt");
    fs::write(&path, "original").unwrap();
    let mut p = dialog(d.path(), "Save");
    p.input(Key::Soft(2));
    p.input(Key::Enter);
    assert!(matches!(p.screen, Screen::Replace(_)) && !p.exit);
    p.input(Key::Esc);
    assert!(p.editing());
    p.input(Key::Enter);
    assert_eq!(fs::read(&path).unwrap(), b"original");
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("other", &path).unwrap();
    p.input(Key::Enter);
    assert!(!p.error.is_empty() && !p.exit);
}

#[test]
fn save_batch_rechecks_names_at_confirmation() {
    let d = tempfile::tempdir().unwrap();
    let mut p = dialog(d.path(), "SaveFiles");
    p.input(Key::Soft(0));
    fs::write(d.path().join("test.txt"), "").unwrap();
    p.input(Key::Enter);
    assert!(!p.exit && !p.error.is_empty());
    p.input(Key::Enter);
    let paths = p.selection.unwrap();
    assert!(paths[0].ends_with(b"test (1).txt"));
    assert!(paths[1].ends_with(b"test (2).txt"));
}

#[test]
fn all_dialogs_render_with_short_softkeys_and_literal_name_input() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("test.txt"), "").unwrap();
    for locale in Locale::ALL {
        for mode in ["Directory", "Open", "Save", "SaveFiles"] {
            let mut p = dialog(d.path(), mode);
            p.locale = locale;
            let mut img = tiny_skia::Pixmap::new(320, 152).unwrap();
            for key in [
                Key::Soft(3),
                Key::Esc,
                Key::End,
                Key::Soft(1),
                Key::Soft(2),
                Key::Enter,
            ] {
                p.input(key);
                p.paint(&mut img, &alcard_ui::theme::Theme::graphite());
                assert!(p.labels().iter().all(|s| s.chars().count() <= 6));
            }
        }
    }
    let mut p = dialog(d.path(), "Save");
    p.input(Key::Soft(2));
    p.input(Key::Clear);
    for c in "файл 45678".chars() {
        p.input(Key::Text(c));
    }
    p.input(Key::Enter);
    assert!(p.selection.unwrap()[0].ends_with("файл 45678".as_bytes()));
}

#[test]
fn marked_selection_has_one_confirm_button_in_slot_one() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a"), "").unwrap();
    fs::write(d.path().join("b"), "").unwrap();
    for locale in Locale::ALL {
        let mut p = dialog(d.path(), "Open");
        p.locale = locale;
        let select = locale.text("Select", "Выбор", "Elegir");
        for key in [Key::Down, Key::Soft(1), Key::Down, Key::Soft(1)] {
            p.input(key);
        }
        let labels = p.labels();
        assert_eq!(labels[0], select);
        assert_eq!(labels[1], locale.text("Unmark", "Снять", "Quitar"));
        assert_eq!(labels[2], "");
        assert_eq!(labels.iter().filter(|s| **s == select).count(), 1);
        p.input(Key::Soft(2));
        assert!(!p.exit);
        p.input(Key::Home);
        assert_eq!(p.labels()[0], select);
        p.input(Key::Soft(0));
        assert_eq!(p.selection.unwrap().len(), 2);
    }
}
