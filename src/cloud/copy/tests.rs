use super::{
    Action, CloudObject, CloudReply, Command, Desk, Engine, Item, Library, Placement, Root, Store,
    json,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, prelude::*};
use std::{fs, path::PathBuf, sync::mpsc};

fn fixture(d: &mut Desk, encrypted: bool, files: &[&str]) -> String {
    d.folder.prepare_session(&d.library).unwrap();
    d.drive.config = Some(
        serde_json::from_value(json!({
            "endpoint":"https://demo.example.test", "bucket":"fixture", "region":"auto",
            "access":"test", "secret":"test", "password":"demo", "encrypt":encrypted
        }))
        .unwrap(),
    );
    let mut item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}&dn=Guide", 1)).unwrap();
    let mut target = d.drive.target(Placement::Cloud).unwrap();
    target.completed = files.len();
    let prefix = target.prefix.clone();
    item.cloud = Some(target);
    item.files = files.iter().map(|s| s.to_string()).collect();
    item.total = 4 * files.len() as u64;
    item.done = item.total;
    item.finished = true;
    d.library.items.push(item);
    prefix
}

fn get(rx: &mpsc::Receiver<Command>, d: &Desk, key: &str) -> (u64, PathBuf) {
    let Command::Cloud { request, task } = rx.try_recv().unwrap() else {
        panic!("expected GET")
    };
    assert_eq!(task["action"], "get");
    assert_eq!(task["key"], key);
    assert_eq!(task["config"]["bucket"], "fixture");
    let dir = d.folder.downloads.join(task["output"].as_str().unwrap());
    fs::write(dir.join("data"), b"test").unwrap();
    (request, dir)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.run_until_parked();
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn card_copies_encrypted_folder_atomically(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (store, library) = Store::open(home.path()).unwrap();
    cx.update(gpui_component::init);
    let (commands, rx) = mpsc::channel();
    let (_tx, events) = mpsc::channel();
    let mut handle = None;
    let files = ["Guide/sub/movie.mkv", "Guide/data"];
    let (_, cx) = cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| {
            let mut d = Desk::new(store, library, w, cx);
            d.engine = Some(Engine::mock(commands, events, true));
            fixture(&mut d, true, &files);
            fs::write(d.folder.root.join("Terminés/Guide"), b"old").unwrap();
            d
        });
        handle = Some(view.clone());
        Root::new(view, w, cx)
    });
    let desk = handle.unwrap();
    click(cx, "copy-local-0");
    cx.update(|_, cx| {
        desk.update(cx, |d, cx| {
            let prefix = d.library.items[0].cloud.as_ref().unwrap().prefix.clone();
            let (one, dir) = get(&rx, d, &format!("{prefix}00000001.rottent-aes"));
            d.cloud_event(
                one,
                CloudReply {
                    done: 2,
                    total: 4,
                    ..Default::default()
                },
            );
            assert!(d.drive.status.contains("1/2") && d.drive.status.contains("sur"));
            d.choose_removal(0);
            assert!(d.removal.is_none());
            d.message = None;
            let done = |file: &str| CloudReply {
                finished: true,
                name: Some(file.into()),
                ..Default::default()
            };
            d.cloud_event(one, done(files[0]));
            let base = d.folder.root.join("Terminés/Guide (2)");
            assert!(!base.exists() && !d.library.items[0].has_local_files());
            assert!(d.drive.status.contains("2/2"));
            let (two, _) = get(&rx, d, &format!("{prefix}00000002.rottent-aes"));
            let extra = Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}", 2)).unwrap();
            d.library.items.insert(0, extra);
            d.cloud_event(two, done(files[1]));
            assert!(d.message.is_none(), "{:?}", d.message);
            assert!(!dir.exists() && !d.drive.busy() && rx.try_recv().is_err());
            assert_eq!(
                fs::read(d.folder.root.join("Terminés/Guide")).unwrap(),
                b"old"
            );
            assert_eq!(fs::read(base.join("data")).unwrap(), b"test");
            assert_eq!(fs::read(base.join("sub/movie.mkv")).unwrap(), b"test");
            let saved: Library = d
                .folder
                .read_private("library.json", 32768)
                .unwrap()
                .unwrap();
            let item = &saved.items[1];
            assert!(item.has_local_files());
            assert_eq!(item.cloud.as_ref().unwrap().prefix, prefix);
            assert_eq!(item.files, files);
            assert_eq!(d.folder.video_dir(item), Some(base.clone()));
            assert_eq!(d.folder.open_path(Some(item)).unwrap(), base);
            d.folder.local_removal(&saved, 1).unwrap().run().unwrap();
            assert!(!base.exists());
            cx.notify();
        })
    });
}

#[gpui::test]
fn document_button_links_only_the_matching_single_file(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (store, library) = Store::open(home.path()).unwrap();
    cx.update(gpui_component::init);
    let (commands, rx) = mpsc::channel();
    let (_tx, events) = mpsc::channel();
    let mut handle = None;
    let (_, cx) = cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| {
            let mut d = Desk::new(store, library, w, cx);
            d.engine = Some(Engine::mock(commands, events, true));
            let prefix = fixture(&mut d, false, &["Guide.pdf"]);
            d.drive.objects.push(CloudObject {
                key: format!("{prefix}Guide.pdf"),
                size: 4,
                name: None,
            });
            d.drive.loaded = true;
            d.drive.visible = true;
            d
        });
        handle = Some(view.clone());
        Root::new(view, w, cx)
    });
    let desk = handle.unwrap();
    click(cx, "copy-document-0");
    cx.update(|_, cx| {
        desk.update(cx, |d, _| {
            let (wrong, dir) = get(&rx, d, &d.drive.objects[0].key);
            fs::write(dir.join("data"), b"changed").unwrap();
            d.cloud_event(
                wrong,
                CloudReply {
                    finished: true,
                    ..Default::default()
                },
            );
            assert!(d.message.take().unwrap().contains("taille"));
            assert!(!d.library.items[0].has_local_files() && !dir.exists());
            d.copy_to_disk(0).unwrap();
            let (request, _) = get(&rx, d, &d.drive.objects[0].key);
            d.cloud_event(
                request,
                CloudReply {
                    finished: true,
                    ..Default::default()
                },
            );
            assert!(d.library.items[0].has_local_files());
            assert_eq!(
                fs::read(d.folder.root.join("Terminés/Guide/Guide.pdf")).unwrap(),
                b"test"
            );
            assert_eq!(d.single_file_transfer(0), None);
            assert_eq!(d.drive.objects.len(), 1);
            assert!(rx.try_recv().is_err());
        })
    });
}

#[gpui::test]
fn failed_cancelled_or_unsafe_copy_stays_cloud_only(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (store, library) = Store::open(home.path()).unwrap();
    cx.update(gpui_component::init);
    let (commands, rx) = mpsc::channel();
    let (_tx, events) = mpsc::channel();
    cx.add_window_view(|w, cx| {
        let view = cx.new(|cx| {
            let mut d = Desk::new(store, library, w, cx);
            d.engine = Some(Engine::mock(commands, events, true));
            let prefix = fixture(&mut d, true, &["a.pdf", "b.pdf"]);
            let key = format!("{prefix}00000001.rottent-aes");
            d.drive.objects.push(CloudObject { key: key.clone(), size: 4, name: Some("a.pdf".into()) });
            assert_eq!(d.single_file_transfer(0), None);
            d.drive.config.as_mut().unwrap().bucket = "other".into();
            assert!(d.copy_to_disk(0).is_err() && rx.try_recv().is_err());
            d.drive.config.as_mut().unwrap().bucket = "fixture".into();
            d.library.items[0].files.clear(); // legacy magnet, paths from AES headers
            for (name, cancel) in [("../escape", false), ("a.pdf", true), ("a.pdf", false)] {
                d.message = None;
                d.copy_to_disk(0).unwrap();
                let (one, dir) = get(&rx, &d, &key);
                d.cloud_event(one, CloudReply { finished: true, name: Some(name.into()), ..Default::default() });
                if name == "a.pdf" {
                    let (two, _) = get(&rx, &d, &format!("{prefix}00000002.rottent-aes"));
                    if cancel {
                        d.cloud_action(Action::Cancel, w, cx).unwrap();
                        assert!(matches!(rx.try_recv(), Ok(Command::CancelCloud { request }) if request == two));
                        d.cloud_event(two, CloudReply { finished: true, name: Some("b.pdf".into()), ..Default::default() });
                    } else {
                        d.cloud_event(two, CloudReply { finished: true, error: Some("S3".into()), ..Default::default() });
                        assert_eq!(d.message.as_deref(), Some("S3"));
                    }
                } else {
                    assert!(d.message.as_deref().unwrap().contains("Chemin S3"));
                }
                assert!(!d.library.items[0].has_local_files() && !dir.exists() && !d.drive.busy());
                assert_eq!(fs::read_dir(d.folder.root.join("Terminés")).unwrap().count(), 0);
                assert!(rx.try_recv().is_err());
            }
            d
        });
        Root::new(view, w, cx)
    });
}
