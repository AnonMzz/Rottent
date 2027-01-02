use crate::Desk;
use gpui::{App, Application, Entity, Timer, Window};
use std::{path::PathBuf, time::Duration};
use tokio::sync::mpsc::{self, UnboundedReceiver};

// Only a torrent may enter through the OS. In particular, Desk::files also
// accepts VPN profiles when the user explicitly selects or drops one.
fn torrents(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths
        .filter(|p| {
            p.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("torrent"))
        })
        .collect()
}

fn file_urls(urls: Vec<String>) -> Vec<PathBuf> {
    torrents(urls.into_iter().filter_map(|s| {
        let url = url::Url::parse(&s).ok()?;
        if url.scheme() != "file" || url.host().is_some() {
            return None;
        }
        url.to_file_path().ok()
    }))
}

pub fn listen(app: &Application) -> UnboundedReceiver<Vec<PathBuf>> {
    // AppKit can send the initial openURLs event before GPUI creates the window.
    let (send, receive) = mpsc::unbounded_channel();
    let args = torrents(std::env::args_os().skip(1).map(PathBuf::from));
    if !args.is_empty() {
        let _ = send.send(args);
    }
    app.on_open_urls(move |urls| {
        let paths = file_urls(urls);
        if !paths.is_empty() {
            let _ = send.send(paths);
        }
    });
    receive
}

pub fn import(
    mut documents: UnboundedReceiver<Vec<PathBuf>>,
    desk: Entity<Desk>,
    window: &Window,
    cx: &App,
) {
    window
        .spawn(cx, async move |cx| {
            while let Some(paths) = documents.recv().await {
                // Don't interrupt playback or lose a request during a removal.
                while let Ok(false) = cx.update(|window, cx| {
                    desk.update(cx, |desk, cx| {
                        if desk.removal.is_some() || desk.drive.player.is_some() {
                            return false;
                        }
                        window.activate_window();
                        desk.files(&paths, window, cx);
                        true
                    })
                }) {
                    Timer::after(Duration::from_millis(150)).await;
                }
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Act, Panel, Root, Store, cloud::Placement};
    use gpui::{TestAppContext, prelude::*};
    use url::Url;

    #[test]
    fn only_local_torrent_files_are_accepted() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Épisode #1 + 20%.TORRENT");
        let urls = vec![
            Url::from_file_path(&path).unwrap().to_string(),
            Url::from_file_path(home.path().join("config.ovpn"))
                .unwrap()
                .to_string(),
            "https://localhost/demo.torrent".into(),
            "file://example.org/demo.torrent".into(),
            "magnet:?xt=urn:btih:invalid".into(),
            "bad url".into(),
        ];
        assert_eq!(file_urls(urls), [path]);
    }

    #[gpui::test]
    fn opens_at_launch_and_in_running_window(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        let (send, receive) = mpsc::unbounded_channel();
        let torrent = |name| {
            let path = home.path().join(format!("{name}.torrent"));
            std::fs::write(&path, format!(
                "d4:infod6:lengthi1e4:name1:{name}12:piece lengthi16384e6:pieces20:12345678901234567890ee"
            )).unwrap();
            path
        };
        let first = torrent('A');
        send.send(vec![first.clone()]).unwrap();
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let desk = cx.new(|cx| Desk::new(store, library, window, cx));
            import(receive, desk.clone(), window, cx);
            handle = Some(desk.clone());
            Root::new(desk, window, cx)
        });
        let desk = handle.unwrap();
        cx.run_until_parked();
        cx.update(|_, cx| {
            desk.update(cx, |d, _| {
                assert_eq!(d.library.items.len(), 1);
                assert_eq!(d.library.items[0].name, "A");
                d.drive.config = Some(Default::default());
            })
        });
        send.send(vec![torrent('B'), torrent('C'), first]).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            desk.update(cx, |d, cx| {
                assert!(d.panel == Some(Panel::Storage));
                assert_eq!(d.awaiting.len(), 2);
                assert_eq!(d.library.items.len(), 1);
                assert!(d.message.as_ref().unwrap().contains("déjà"));
                d.act(Act::Place(Placement::Local), window, cx);
                assert_eq!(d.library.items.len(), 3);
                assert!(d.engine.is_none());
            })
        });
    }
}
