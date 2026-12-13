// SPDX-License-Identifier: GPL-3.0-or-later
//! Exercise the real Files workflow on a private bus with simulated BlueZ and OBEX.
use super::*;
use crate::browser::Browser;
use alcard_l10n::Locale;
use std::{collections::HashMap, fs, process::Command, sync::Mutex, time::Duration};
use zbus::{interface, OwnedObjectPath, OwnedVariant};
const TEST: &str = "share::integration::paired_device_receives_only_confirmed_files";
const SESSION: &str = "/org/bluez/obex/client/session0";
type Properties = HashMap<String, OwnedVariant>;
#[derive(Default)]
struct Adapter(bool);
#[interface(name = "org.bluez.Adapter1")]
impl Adapter {
    #[zbus(property)]
    fn address(&self) -> String {
        "00:01:02:03:04:05".into()
    }
    #[zbus(property)]
    fn powered(&self) -> bool {
        self.0
    }
    #[zbus(property)]
    fn set_powered(&mut self, v: bool) {
        self.0 = v;
    }
    fn start_discovery(&self) {
        assert!(self.0);
    }
    fn stop_discovery(&self) {}
}
struct Phone;
#[interface(name = "org.bluez.Device1")]
impl Phone {
    #[zbus(property)]
    fn address(&self) -> String {
        "AA:BB:CC:DD:EE:FF".into()
    }
    #[zbus(property)]
    fn paired(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn alias(&self) -> String {
        "Test phone".into()
    }
    #[zbus(property, name = "UUIDs")]
    fn uuids(&self) -> Vec<String> {
        vec!["00001105-0000-1000-8000-00805f9b34fb".into()]
    }
}
struct Client;
#[interface(name = "org.bluez.obex.Client1")]
impl Client {
    fn create_session(&self, addr: String, _options: Properties) -> OwnedObjectPath {
        assert_eq!(addr, "AA:BB:CC:DD:EE:FF");
        SESSION.try_into().unwrap()
    }
    fn remove_session(&self, path: OwnedObjectPath) {
        assert_eq!(path.as_str(), SESSION)
    }
}
struct Push(Arc<Mutex<Vec<String>>>);
#[interface(name = "org.bluez.obex.ObjectPush1")]
impl Push {
    fn send_file(&self, file: String) -> (OwnedObjectPath, Properties) {
        assert!(fs::metadata(&file).unwrap().len() > 0);
        self.0.lock().unwrap().push(file);
        (
            format!("{SESSION}/transfer0").try_into().unwrap(),
            Properties::from([(
                "Status".into(),
                OwnedVariant::try_from(zbus::Variant::from("complete")).unwrap(),
            )]),
        )
    }
}
fn wait(b: &mut Browser, test: impl Fn(&Share) -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        b.poll();
        let s = b.share.as_ref().unwrap();
        if test(s) {
            return;
        }
        if let Page::Problem(e) = s.page {
            panic!("unexpected problem {e:?}")
        }
        if let Page::Failed(e, _) = s.page {
            panic!("unexpected failure {e:?}")
        }
        assert!(Instant::now() < until, "share deadline");
        thread::sleep(Duration::from_millis(10));
    }
}
#[test]
#[ignore = "requires dbus-run-session, exercises simulated peers only"]
fn paired_device_receives_only_confirmed_files() {
    if std::env::var_os("ALCARD_PRIVATE_OPP_TEST").is_none() {
        let home = tempfile::tempdir().unwrap();
        let status=Command::new("dbus-run-session").args(["--","sh","-ec",r#"export DBUS_SYSTEM_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS"; exec "$1" --ignored --exact "$2" --nocapture"#,"sh"]).arg(std::env::current_exe().unwrap()).arg(TEST)
            .env("ALCARD_PRIVATE_OPP_TEST","1").env("HOME",home.path()).env("XDG_CACHE_HOME",home.path().join("cache")).env("XDG_CONFIG_HOME",home.path().join("config")).status().unwrap();
        assert!(status.success());
        return;
    }
    let sent = Arc::new(Mutex::new(vec![]));
    let _peer = zbus::block_on(
        zbus::connection::Builder::session()
            .name("org.bluez")
            .name("org.bluez.obex")
            .serve_at("/", zbus::fdo::ObjectManager)
            .serve_at("/org/bluez/hci0", Adapter::default())
            .serve_at("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF", Phone)
            .serve_at("/org/bluez/obex", Client)
            .serve_at(SESSION, Push(sent.clone()))
            .build(),
    )
    .unwrap();
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("one.txt");
    let dir = work.path().join("two");
    fs::write(&file, "text").unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("b"), "2").unwrap();
    let mut b = Browser::new(work.path().into(), None, Locale::Ru).unwrap();
    b.panes[0].multi = true;
    b.panes[0].marks.extend([file.clone(), dir.clone()]);
    b.input(Key::Soft(2));
    b.input(Key::Enter);
    assert!(matches!(b.foreground().unwrap().page, Page::Zip));
    b.input(Key::Enter);
    wait(&mut b, |s| matches!(s.page, Page::Power));
    b.input(Key::Enter);
    wait(&mut b, |s| s.list.len() == 1);
    assert!(b.foreground().unwrap().list[0].opp);
    b.input(Key::Soft(1));
    assert!(matches!(b.foreground().unwrap().page, Page::Info(_)));
    b.input(Key::Esc);
    b.input(Key::Enter);
    wait(&mut b, |s| matches!(s.page, Page::Confirm));
    assert!(sent.lock().unwrap().is_empty());
    b.input(Key::Enter);
    wait(&mut b, |s| {
        matches!(
            s.page,
            Page::Summary {
                sent: 2,
                skipped: 0,
                cancelled: false
            }
        )
    });
    let list = sent.lock().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0], file.to_str().unwrap());
    assert!(list[1].ends_with("/two.zip"));
    assert!(!std::path::Path::new(&list[1]).exists());
    b.input(Key::Esc);
    assert!(b.share.is_none());
    assert_eq!(b.pane().marks.len(), 2);
    assert!(file.exists() && dir.is_dir());
}
