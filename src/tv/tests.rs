use super::*;
use crate::{Engine, Item, Root};
use gpui::{TestAppContext, prelude::*};
use std::fs;

fn in_desk(cx: &mut TestAppContext, test: impl FnOnce(&mut Desk, &mut gpui::Context<Desk>)) {
    let home = tempfile::tempdir().unwrap();
    let (store, mut library) = Store::open(home.path()).unwrap();
    library.items.push(
        Item::from_magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567").unwrap(),
    );
    store.start(&mut library, 0).unwrap();
    let dir = store.open_path(Some(&library.items[0])).unwrap();
    let clip = dir.join("Local.720p.mp4");
    fs::write(clip, b"local video").unwrap();
    fs::write(dir.join("notes.txt"), b"private").unwrap();
    library.items[0].finished = true;
    store.finish(&mut library, 0).unwrap();
    let dir = store.video_dir(&library.items[0]).unwrap();
    library.items[0].videos = Some(Store::videos(dir));
    cx.update(gpui_component::init);
    cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut desk = Desk::new(store, library, window, cx);
            desk.tv = Some(Share::start(&desk.folder, true).unwrap());
            test(&mut desk, cx);
            desk.shutdown();
            desk
        });
        Root::new(view, window, cx)
    });
}

fn call(desk: &mut Desk, path: &str, token: &str) -> Response {
    let (reply, rx) = mpsc::channel();
    let mut tv = desk.tv.take().unwrap();
    tv.request(
        desk,
        &Request {
            reply,
            path: path.into(),
            token: token.into(),
        },
    )
    .unwrap();
    desk.tv = Some(tv);
    rx.recv_timeout(Duration::from_secs(2)).unwrap()
}

#[gpui::test]
fn pairing_and_local_access(cx: &mut TestAppContext) {
    in_desk(cx, |desk, _| {
        let token = "f".repeat(64);
        assert_eq!(call(desk, "/local", &token).0, 401);
        assert_eq!(call(desk, "/pair", &token).0, 202);
        assert_eq!(call(desk, "/local", &token).0, 401);
        desk.tv_action(Action::Approve).unwrap();
        assert_eq!(call(desk, "/local", &"a".repeat(64)).0, 401);
        let page: Value = serde_json::from_slice(&call(desk, "/local", &token).1).unwrap();
        assert_eq!(page["videos"].as_array().unwrap().len(), 1);
        assert!(!page.to_string().contains("notes"));
        let id = page["videos"][0]["id"].as_str().unwrap();
        let info: Value =
            serde_json::from_slice(&call(desk, &format!("/open/{id}"), &token).1).unwrap();
        let session = info["session"].as_str().unwrap();
        let data = call(desk, &format!("/read/{session}/6"), &token);
        assert_eq!(data.1, b"video");
        desk.tv_action(Action::Stop).unwrap();
        desk.tv = Some(Share::start(&desk.folder, true).unwrap());
        assert_eq!(call(desk, "/local", &token).0, 200);
        desk.tv_action(Action::Forget).unwrap();
        desk.tv = Some(Share::start(&desk.folder, true).unwrap());
        assert_eq!(call(desk, "/local", &token).0, 401);
    })
}

#[gpui::test]
fn cloud_only_opens_listed_videos_and_cancels_on_stop(cx: &mut TestAppContext) {
    use crate::protocol::CloudObject;
    use base64::{Engine as _, prelude::BASE64_STANDARD};
    in_desk(cx, |desk, _| {
        let (commands, rx) = mpsc::channel();
        let (_events, events_rx) = mpsc::channel();
        desk.engine = Some(Engine::mock(commands, events_rx, true));
        desk.drive.config=Some(serde_json::from_value(json!({"endpoint":"https://localhost","region":"auto","bucket":"fixture","access":"test","secret":"test","password":"demo","encrypt":true})).unwrap());
        let token = "f".repeat(64);
        call(desk, "/pair", &token);
        desk.tv_action(Action::Approve).unwrap();
        let mut tv = desk.tv.take().unwrap();
        let queue = |tv: &mut Share, desk: &mut Desk, path: String| {
            let (reply, rx) = mpsc::channel();
            tv.request(
                desk,
                &Request {
                    reply,
                    path,
                    token: token.clone(),
                },
            )
            .map(|_| rx)
        };
        assert!(queue(&mut tv, desk, "/open/secret.mkv".into()).is_err());
        let page = queue(&mut tv, desk, "/cloud/first".into()).unwrap();
        let Command::Cloud { request, task } = rx.recv().unwrap() else {
            panic!()
        };
        assert_eq!(task["action"], "list");
        let object = |key: &str, name: Option<&str>| CloudObject {
            key: key.into(),
            name: name.map(String::from),
            size: 5000,
        };
        tv.event(
            request,
            CloudReply {
                finished: true,
                objects: vec![
                    object("private/1.rottent-aes", Some("folder/Film.mp4")),
                    object("private/2.rottent-aes", None),
                    object("private/data.txt", None),
                ],
                ..Default::default()
            },
        );
        let rows: Value = serde_json::from_slice(&page.recv().unwrap().1).unwrap();
        assert_eq!(rows["locked"], 1);
        assert_eq!(rows["videos"].as_array().unwrap().len(), 1);
        for secret in ["private/", "folder/", "demo", "rottent-aes"] {
            assert!(!rows.to_string().contains(secret))
        }
        let path = format!("/open/{}", rows["videos"][0]["id"].as_str().unwrap());
        let open = queue(&mut tv, desk, path).unwrap();
        let (request, task) = loop {
            if let Command::Cloud { request, task } = rx.recv().unwrap() {
                break (request, task);
            }
        };
        assert_eq!(task["action"], "video");
        assert_eq!(task["key"], "private/1.rottent-aes");
        assert_eq!(task["config"]["password"], "demo");
        tv.event(
            request,
            CloudReply {
                total: 12,
                preloaded: Some(3),
                ..Default::default()
            },
        );
        let info: Value = serde_json::from_slice(&open.recv().unwrap().1).unwrap();
        let read = queue(
            &mut tv,
            desk,
            format!("/read/{}/4", info["session"].as_str().unwrap()),
        )
        .unwrap();
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Command::VideoRead { offset: 0, .. }
        ));
        tv.event(
            request,
            CloudReply {
                preloaded: Some(100),
                ..Default::default()
            },
        );
        tv.event(
            request,
            CloudReply {
                video: Some(BASE64_STANDARD.encode(b"testabcdefgh")),
                ..Default::default()
            },
        );
        assert_eq!(
            read.recv_timeout(Duration::from_secs(2)).unwrap().1,
            b"abcdefgh"
        );
        tv.reset_cloud();
        assert!(matches!(rx.try_recv(),Ok(Command::CancelCloud{request:id}) if id==request));
        assert!(!tv.playing());
    });
}
