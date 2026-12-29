use std::time::{Duration, Instant};

// Kept across connection attempts until the new tunnel reports Ready.
pub struct Reconnect {
    pub deadline: Instant,
    delay_secs: u64,
    pub remaining_secs: u64,
}

impl Reconnect {
    pub fn schedule(previous: Option<&Self>, now: Instant) -> Self {
        let delay_secs = previous.map_or(2, |last| (last.delay_secs * 2).min(60));
        Self {
            deadline: now + Duration::from_secs(delay_secs),
            delay_secs,
            remaining_secs: delay_secs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Act, Command, Credentials, Desk, Engine, Event, Item, Panel, Profile, Root, Store,
        protocol::Progress,
    };
    use gpui::{Context, TestAppContext, Window, prelude::*};
    use std::sync::mpsc::{self, Receiver, Sender};

    struct Session {
        events: Sender<Event>,
        commands: Receiver<Command>,
    }

    impl Session {
        fn fail(&self, reason: &str) {
            self.events
                .send(Event::Fatal {
                    reason: reason.into(),
                })
                .unwrap();
        }

        fn starts(&self, expected: &[&str]) {
            for id in expected {
                assert!(
                    matches!(self.commands.try_recv(), Ok(Command::Start { id: actual, .. }) if actual == *id)
                );
            }
            assert!(matches!(
                self.commands.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ));
        }
    }

    fn item(n: usize) -> Item {
        Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap()
    }

    fn downloading(
        cx: &mut TestAppContext,
        test: impl FnOnce(&mut Desk, &mut Window, &mut Context<Desk>, Session, Receiver<Session>),
    ) {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("test.ovpn");
        std::fs::write(
            &path,
            "remote 192.0.2.1\nauth-user-pass\n<ca>\ntest\n</ca>\n",
        )
        .unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        let profile = Profile::load(&path).unwrap();
        store
            .save_credentials(&Credentials {
                profile_sha256: profile.fingerprint.clone(),
                username: "test".into(),
                password: "fixture".to_owned().into(),
            })
            .unwrap();
        library.profile = Some(path);
        library.items.push(item(1));
        cx.update(gpui_component::init);
        let (attempts, sessions) = mpsc::channel();
        cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::with_connector(store, library, window, cx, move |p, login, _| {
                    assert_eq!(profile.fingerprint, p.fingerprint);
                    assert_eq!(login.username, "test");
                    assert_eq!(*login.password, "fixture");
                    let (commands, rx) = mpsc::channel();
                    let (tx, events) = mpsc::channel();
                    attempts
                        .send(Session {
                            events: tx,
                            commands: rx,
                        })
                        .unwrap();
                    Engine::mock(commands, events, false)
                });
                let first = sessions.try_recv().unwrap();
                first.events.send(Event::Ready).unwrap();
                first
                    .events
                    .send(Event::Progress(Progress {
                        id: item(1).id,
                        done: 256,
                        total: 1024,
                        download: 512,
                        ..Default::default()
                    }))
                    .unwrap();
                d.poll(cx);
                first.starts(&[&item(1).id]);
                test(&mut d, window, cx, first, sessions);
                d
            });
            Root::new(view, window, cx)
        });
    }

    #[gpui::test]
    fn changing_destination_reconnects_only_after_apply(cx: &mut TestAppContext) {
        downloading(cx, |d, window, cx, first, sessions| {
            let old = d.folder.root.clone();
            let other = tempfile::tempdir().unwrap();
            d.act(Act::Show(Panel::Destination), window, cx);
            d.pending_destination = Some(other.path().to_owned());
            d.act(Act::Close, window, cx);
            assert!(d.online() && d.folder.root == old && sessions.try_recv().is_err());
            d.act(Act::Show(Panel::Destination), window, cx);
            d.pending_destination = Some(other.path().to_owned());
            d.act(Act::ApplyDestination, window, cx);
            assert!(matches!(first.commands.try_recv(), Ok(Command::Quit)));
            let next = sessions.try_recv().unwrap();
            assert_eq!(d.folder.root, other.path());
            next.starts(&[]);
            next.events.send(Event::Ready).unwrap();
            d.poll(cx);
            assert!(matches!(
                next.commands.try_recv(),
                Ok(Command::Start {
                    volume: Some(1),
                    ..
                })
            ));
            d.insert(item(2)).unwrap();
            assert!(matches!(
                next.commands.try_recv(),
                Ok(Command::Start {
                    volume: Some(0),
                    ..
                })
            ));
        });
    }

    #[gpui::test]
    fn switching_requires_confirmation_and_reenabling_vpn_stops_direct(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        assert!(!library.direct);
        library.items.push(item(1));
        cx.update(gpui_component::init);
        cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::with_connector(store, library, window, cx, |_, _, _| {
                    panic!("no profile")
                });
                let (opened, sessions) = mpsc::channel();
                d.direct_connector = Box::new(move |roots| {
                    assert!(roots[0].is_dir());
                    let (commands, rx) = mpsc::channel();
                    let (tx, events) = mpsc::channel();
                    opened
                        .send(Session {
                            events: tx,
                            commands: rx,
                        })
                        .unwrap();
                    Ok(Engine::mock(commands, events, false))
                });
                d.act(Act::Show(Panel::Vpn), window, cx);
                d.act(Act::Show(Panel::ConfirmDirect), window, cx);
                d.act(Act::Show(Panel::Vpn), window, cx);
                d.act(Act::ConfirmDirect, window, cx);
                assert!(!d.library.direct && d.engine.is_none() && sessions.try_recv().is_err());
                d.act(Act::Show(Panel::ConfirmDirect), window, cx);
                d.act(Act::ConfirmDirect, window, cx);
                assert!(d.library.direct && !d.online());
                let direct = sessions.try_recv().unwrap();
                direct.starts(&[]);
                direct.events.send(Event::Ready).unwrap();
                d.poll(cx);
                direct.starts(&[&d.library.items[0].id]);
                d.act(Act::Show(Panel::Vpn), window, cx);
                d.act(Act::EnableVpn, window, cx);
                assert!(matches!(direct.commands.try_recv(), Ok(Command::Quit)));
                assert!(!d.library.direct && !d.session_pending_or_connected());
                assert!(d.panel == Some(Panel::Vpn));
                d.poll_at(Instant::now() + Duration::from_secs(60), cx);
                assert!(sessions.try_recv().is_err());
                d
            });
            Root::new(view, window, cx)
        });
    }

    #[gpui::test]
    fn reconnects_with_backoff_and_resumes_current_queue_once(cx: &mut TestAppContext) {
        downloading(cx, |d, window, cx, first, sessions| {
            d.insert(item(2)).unwrap();
            d.insert(item(3)).unwrap();
            d.direct_connector = Box::new(|_| panic!("unexpected direct fallback"));
            first.fail("disconnected");
            let mut now = Instant::now();
            d.poll_at(now, cx);
            assert!(!d.online() && d.library.items[2].live.is_none());
            assert_eq!(d.library.items[2].done, 256);
            d.act(Act::Remove(0), window, cx);
            d.act(Act::ConfirmRemoval, window, cx);
            d.act(Act::Toggle(0), window, cx);
            d.insert(item(4)).unwrap();
            for (seconds, reason) in [
                (2, "resolve"),
                (4, "openvpn"),
                (8, "timeout"),
                (16, "disconnected"),
                (32, "unavailable"),
                (60, "timeout"),
                (60, "timeout"),
            ] {
                now += Duration::from_secs(seconds);
                d.poll_at(now - Duration::from_millis(1), cx);
                assert!(sessions.try_recv().is_err());
                assert_eq!(d.reconnect.as_ref().unwrap().remaining_secs, 1);
                d.poll_at(now, cx);
                let next = sessions.try_recv().unwrap();
                d.poll_at(now, cx);
                assert!(sessions.try_recv().is_err());
                next.starts(&[]);
                next.fail(reason);
                d.poll_at(now, cx);
            }
            now += Duration::from_secs(60);
            d.poll_at(now, cx);
            let restored = sessions.try_recv().unwrap();
            restored.starts(&[]);
            restored.events.send(Event::Ready).unwrap();
            restored.events.send(Event::Ready).unwrap();
            d.poll_at(now, cx);
            restored.starts(&[&item(4).id, &item(1).id]);
            assert!(d.online() && d.reconnect.is_none() && d.message.is_none());
            restored.fail("disconnected");
            d.poll_at(now, cx);
            assert_eq!(d.reconnect.as_ref().unwrap().remaining_secs, 2);
            d.act(Act::Disconnect, window, cx);
            d.poll_at(now + Duration::from_secs(120), cx);
            assert!(!d.session_pending_or_connected() && sessions.try_recv().is_err());
        });
    }

    #[gpui::test]
    fn immediate_retry_stops_on_rejected_credentials(cx: &mut TestAppContext) {
        downloading(cx, |d, window, cx, first, sessions| {
            first.fail("disconnected");
            d.poll(cx);
            d.act(Act::Show(Panel::Vpn), window, cx);
            assert!(d.login.is_none());
            d.act(Act::RetryNow, window, cx);
            let next = sessions.try_recv().unwrap();
            next.starts(&[]);
            next.fail("auth");
            d.poll(cx);
            d.poll_at(Instant::now() + Duration::from_secs(120), cx);
            assert!(!d.session_pending_or_connected() && sessions.try_recv().is_err());
            assert!(d.library.items[0].active() && d.message.is_some());
        });
    }

    #[gpui::test]
    fn no_reconnect_for_paused_torrents(cx: &mut TestAppContext) {
        downloading(cx, |d, window, cx, first, sessions| {
            d.act(Act::Toggle(0), window, cx);
            first.fail("disconnected");
            d.poll(cx);
            d.poll_at(Instant::now() + Duration::from_secs(120), cx);
            assert!(!d.session_pending_or_connected() && sessions.try_recv().is_err());
        });
    }
}
