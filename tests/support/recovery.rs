//! Run by tests/tunnel.py with a disposable OpenVPN server, tracker and peer.
use super::*;
use crate::{Desk, Item, Root, Store};
use gpui::{TestAppContext, prelude::*};
use std::{fs, net::Ipv4Addr};

#[gpui::test]
#[ignore = "requires the local fixture from tests/tunnel.py"]
fn transfer_survives_tunnel_loss(cx: &mut TestAppContext) {
    let fixture = PathBuf::from(std::env::var_os("ROTTENT_TEST_FIXTURE").unwrap());
    let home = tempfile::tempdir().unwrap();
    let (store, mut library) = Store::open(home.path()).unwrap();
    let path = fixture.join("local.ovpn");
    let profile = Profile::load(&path).unwrap();
    store
        .save_credentials(&Credentials {
            profile_sha256: profile.fingerprint,
            username: "test".into(),
            password: "local-fixture".to_owned().into(),
        })
        .unwrap();
    library.profile = Some(path);
    let item = Item::from_file(&fixture.join("local.torrent")).unwrap();
    let file = store.downloads.join(&item.id).join("test.bin");
    library.items.push(item);
    let probe = fixture.join("probe");
    let package = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("dist/Rottent.app/Contents/Resources/Session");
    let mut first = true;
    cx.update(gpui_component::init);
    cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut desk =
                Desk::with_connector(store, library, window, cx, move |p, login, root| {
                    let dir = if first {
                        probe.clone()
                    } else {
                        package.clone()
                    };
                    first = false;
                    Engine::spawn(root, move || {
                        let mut header = p.handshake(&login.username, &login.password)?;
                        // This test connects exclusively to the fixture on the loopback interface.
                        header.server = Ipv4Addr::LOCALHOST;
                        Ok((dir, header))
                    })
                });
            let start = Instant::now();
            let mut cut = false;
            let mut blocked = false;
            while !desk.library.items[0].finished {
                assert!(
                    start.elapsed() < Duration::from_secs(45),
                    "transfer timed out"
                );
                desk.poll(cx);
                assert!(desk.message.is_none(), "{:?}", desk.message);
                let item = &desk.library.items[0];
                assert!(!item.paused);
                if !cut && desk.online() && item.done > 0 && item.done < item.total {
                    fs::write(desk.folder.downloads.join("cut-test"), []).unwrap();
                    cut = true;
                }
                if !blocked && desk.reconnect.is_some() {
                    assert!(cut && !desk.online() && item.live.is_none());
                    let status =
                        fs::read_to_string(desk.folder.downloads.join("isolation")).unwrap();
                    assert_eq!(status.trim(), "blocked");
                    blocked = true;
                }
                thread::sleep(Duration::from_millis(50));
            }
            assert!(blocked && desk.online() && desk.reconnect.is_none());
            assert_eq!(
                fs::read(file).unwrap(),
                (0u8..=255).cycle().take(1 << 20).collect::<Vec<_>>()
            );
            fs::write(fixture.join("recovered"), []).unwrap();
            desk
        });
        Root::new(view, window, cx)
    });
}
