mod posters;
use super::*;
use crate::search::{Download, Hit, Indexer, Job, Kind, Outcome, Task};
use anyhow::{Result, ensure};
use std::sync::mpsc::TryRecvError;

pub struct Editor {
    pub name: Entity<InputState>,
    pub endpoint: Entity<InputState>,
    pub key: Entity<InputState>,
    pub kind: Kind,
}

pub struct Catalog {
    pub visible: bool,
    pub sources: Vec<Indexer>,
    pub selected: Option<usize>,
    pub editor: Option<Editor>,
    pub query: Entity<InputState>,
    pub submitted: Option<String>,
    pub hits: Vec<Hit>,
    pub errors: Vec<String>,
    pub scroll: UniformListScrollHandle,
    pub grid: bool,
    pub posters: posters::Posters,
    pub adding: Option<usize>,
    pub jobs: Vec<Job>,
    pub load_failed: bool,
    next_id: u64,
}

impl Catalog {
    pub fn new(folder: &Store, window: &mut Window, cx: &mut Context<Desk>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Titre ou mots-clés…"));
        cx.subscribe_in(&query, window, |desk, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. })
                && desk.panel.is_none()
                && desk.catalog.visible
            {
                desk.act(Act::Lookup, window, cx);
            }
        })
        .detach();
        let sources = folder.indexers();
        Self {
            visible: false,
            load_failed: sources.is_err(),
            sources: sources.unwrap_or_default(),
            selected: None,
            editor: None,
            query,
            submitted: None,
            hits: Vec::new(),
            errors: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            grid: true,
            posters: posters::Posters::default(),
            adding: None,
            jobs: Vec::new(),
            next_id: 0,
        }
    }

    pub fn cancel(&mut self) {
        self.jobs.clear();
        self.posters.cancel();
        self.adding = None;
    }

    pub fn reset(&mut self, selected: Option<usize>) {
        self.cancel();
        self.selected = selected;
        self.submitted = None;
        self.hits.clear();
        self.errors.clear();
        self.scroll = UniformListScrollHandle::new();
    }

    pub fn edit(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Desk>) {
        let source = index.and_then(|i| self.sources.get(i));
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Nom de la source (facultatif)")
                .default_value(source.map(|s| s.name.clone()).unwrap_or_default())
        });
        let endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("URL complète du flux")
                .default_value(source.map(|s| s.endpoint.to_string()).unwrap_or_default())
                .masked(source.is_some())
        });
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Clé API (facultative)")
                .default_value(source.map(|s| s.key.to_string()).unwrap_or_default())
                .masked(true)
        });
        // An edited address must not silently take the old server’s API key.
        if let Some(original) = source.filter(|s| !s.key.is_empty()) {
            let origin = url::Url::parse(&original.endpoint).unwrap().origin();
            let key = key.clone();
            cx.subscribe_in(
                &endpoint,
                window,
                move |_, field, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::Change)
                        && url::Url::parse(field.read(cx).value().trim())
                            .is_ok_and(|url| url.origin() != origin)
                        && !key.read(cx).value().is_empty()
                    {
                        key.update(cx, |s, cx| s.set_value("", window, cx));
                    }
                },
            )
            .detach();
        }
        for field in [&name, &endpoint, &key] {
            cx.subscribe_in(field, window, |d, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    d.act(Act::SaveSource, w, cx);
                }
            })
            .detach();
        }
        endpoint.update(cx, |s, cx| s.focus(window, cx));
        self.editor = Some(Editor {
            name,
            endpoint,
            key,
            kind: source.map_or(Kind::Torznab, |s| s.kind),
        });
    }

    fn start(&mut self, source: usize, task: Task, engine: Option<&Engine>) {
        self.next_id += 1;
        self.jobs.push(Job::spawn(
            self.next_id,
            source,
            self.sources[source].clone(),
            task,
            engine,
        ));
    }
}

impl Desk {
    pub fn change_source(
        &mut self,
        remove: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (Some(Panel::Indexer(index)), Some(editor)) = (self.panel, &self.catalog.editor) else {
            return Ok(());
        };
        let mut sources = self.catalog.sources.clone();
        let selected = if remove {
            let Some(i) = index else { return Ok(()) };
            sources.remove(i);
            None
        } else {
            let source = Indexer::new(
                &editor.name.read(cx).value(),
                editor.kind,
                &editor.endpoint.read(cx).value(),
                &editor.key.read(cx).value(),
            )?;
            ensure!(
                !sources
                    .iter()
                    .enumerate()
                    .any(|(i, s)| Some(i) != index && s.name.eq_ignore_ascii_case(&source.name)),
                "Ce nom existe déjà. Donne un autre nom à cette source."
            );
            if let Some(i) = index {
                sources[i] = source;
            } else {
                sources.push(source);
            }
            index
        };
        self.folder.save_indexers(&sources)?;
        self.catalog.posters.clear_cache(window, cx);
        self.catalog.sources = sources;
        self.catalog.reset(selected);
        self.catalog.editor = None;
        self.panel = None;
        if self.catalog.sources.is_empty() {
            self.focus.focus(window);
        } else if self.catalog.query.read(cx).value().trim().is_empty() {
            self.show_latest(window, cx);
        } else {
            self.catalog.query.update(cx, |s, cx| s.focus(window, cx));
        }
        Ok(())
    }

    pub fn show_latest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.catalog.query.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        if let Err(e) = self.lookup(cx) {
            self.message = Some(e.to_string());
        }
    }

    pub fn lookup(&mut self, cx: &App) -> Result<()> {
        let c = &mut self.catalog;
        if !c.visible || self.panel.is_some() || c.adding.is_some() || c.sources.is_empty() {
            return Ok(());
        }
        let query = c.query.read(cx).value().trim().to_owned();
        if !c.jobs.is_empty() && c.submitted.as_ref() == Some(&query) {
            return Ok(());
        }
        ensure!(query.len() <= 512, "Recherche trop longue.");
        c.reset(c.selected);
        c.submitted = Some(query.clone());
        for i in 0..c.sources.len() {
            if c.selected.is_none_or(|n| n == i) {
                c.start(i, Task::Feed(query.clone()), self.engine.as_ref());
            }
        }
        Ok(())
    }

    pub fn add_hit(&mut self, i: usize) -> Result<()> {
        let c = &mut self.catalog;
        if !c.visible || !c.jobs.is_empty() {
            return Ok(());
        }
        let Some(hit) = c.hits.get(i) else {
            return Ok(());
        };
        if hit.link.scheme() == "magnet" {
            let item = hit.item(Download::Magnet(hit.link.to_string()))?;
            return self.insert(item);
        }
        c.adding = Some(i);
        c.start(
            hit.source,
            Task::Download(hit.link.clone()),
            self.engine.as_ref(),
        );
        Ok(())
    }

    pub fn poll_catalog(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.catalog;
        let mut changed = c.visible
            && c.grid
            && c.posters
                .poll(&c.sources, &mut c.next_id, self.engine.as_ref(), cx);
        let mut imported = None;
        for idx in (0..c.jobs.len()).rev() {
            let result = match c.jobs[idx].result.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Recherche interrompue.")),
            };
            let job = c.jobs.swap_remove(idx);
            changed = true;
            match result {
                Ok(Outcome::Results(hits)) => {
                    for mut hit in hits {
                        match c.hits.iter_mut().find(|h| h.duplicate(&hit)) {
                            Some(existing) => {
                                if hit.seeds > existing.seeds {
                                    std::mem::swap(existing, &mut hit);
                                }
                                if existing.media.imdb.is_none() {
                                    existing.media.imdb = hit.media.imdb;
                                }
                                // A private image must stay bound to the original local service.
                                if existing.media.cover.is_none() && existing.source == hit.source {
                                    existing.media.cover = hit.media.cover;
                                }
                            }
                            None => c.hits.push(hit),
                        }
                    }
                    c.hits.sort_by_key(|h| std::cmp::Reverse(h.seeds));
                }
                Ok(Outcome::Picture(_)) => unreachable!("separate artwork queue"),
                Ok(Outcome::Added(data)) => {
                    if let Some(i) = c.adding.take() {
                        imported = Some(c.hits[i].item(data));
                    }
                }
                Err(e) if c.adding.take().is_some() => self.message = Some(e.to_string()),
                Err(e) => c
                    .errors
                    .push(format!("{} · {e}", c.sources[job.source].name)),
            }
        }
        if let Some(result) = imported {
            match result.and_then(|item| self.insert(item)) {
                Ok(()) => self.refresh(Some(Mood::Joy), cx),
                Err(e) => self.message = Some(e.to_string()),
            }
        }
        if changed {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Desk, Duration, Instant, Kind, Root, Store};
    use gpui::{Modifiers, TestAppContext, VisualTestContext, prelude::*};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[gpui::test]
    fn only_current_vpn_reply_can_add_a_torrent(cx: &mut TestAppContext) {
        use crate::{Act, Command, Engine, Event, protocol::WebResponse, search::Indexer};
        use base64::{Engine as _, prelude::BASE64_STANDARD};
        use std::sync::mpsc;

        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        store
            .save_indexers(&[Indexer::new(
                "Remote",
                Kind::Torznab,
                "https://index.test/torznab",
                "secret",
            )
            .unwrap()])
            .unwrap();
        let (commands, requests) = mpsc::channel();
        let (replies, events) = mpsc::channel();
        cx.update(gpui_component::init);
        cx.add_window_view(|window,cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, window, cx);
                d.engine = Some(Engine::mock(commands, events, true));
                d.act(Act::Explore,window,cx);
                let next_request = |path: &str, download| {
                    let Command::Fetch {request, url, torrent} = requests.recv_timeout(Duration::from_secs(2)).unwrap() else { panic!("expected fetch") };
                    assert_eq!(url, format!("https://index.test{path}"));
                    assert_eq!(torrent,download);
                    request
                };
                let send = |request, bytes: &[u8]| {
                    replies.send(Event::Fetched {request, response:WebResponse::Data(BASE64_STANDARD.encode(bytes))}).unwrap();
                };
                let wait = |d: &mut Desk, cx: &mut gpui::Context<Desk>| {
                    let start = Instant::now();
                    while !d.catalog.jobs.is_empty() {
                        assert!(start.elapsed()<Duration::from_secs(5));
                        d.poll(cx);
                        thread::sleep(Duration::from_millis(5));
                    }
                };
                assert_eq!(d.catalog.submitted.as_deref(), Some(""));
                let previous = next_request("/torznab/api?t=search&limit=100&apikey=secret", false);
                d.catalog.query.update(cx, |s, cx| s.set_value("demo", window, cx));
                d.lookup(cx).unwrap();
                send(previous,b"invalid");
                let request = next_request("/torznab/api?t=search&limit=100&q=demo&apikey=secret", false);
                send(request,b"<rss><channel><item><title>demo</title><link>/demo.torrent</link><coverurl>/art.jpg</coverurl></item></channel></rss>");
                wait(&mut d,cx);
                assert_eq!(d.catalog.hits.len(),1);
                // Drawing a visible cover twice starts one background job. It must
                // neither block the add button nor receive a later download reply.
                for _ in 0..2 {
                    assert!(d.catalog.posters.for_hit(&d.catalog.hits[0]).is_none());
                }
                d.poll(cx);
                let cover = next_request("/art.jpg", false);
                assert_eq!(d.catalog.posters.jobs.len(),1);
                d.add_hit(0).unwrap();
                let stale = next_request("/demo.torrent", true);
                d.catalog.cancel();
                d.add_hit(0).unwrap();
                let current = next_request("/demo.torrent", true);
                send(cover,b"invalid");
                send(stale,b"invalid");
                send(current,b"d4:infod6:lengthi1e4:name8:demo.bin12:piece lengthi16384e6:pieces20:12345678901234567890ee");
                wait(&mut d,cx);
                assert!(d.message.is_none());
                assert_eq!(d.library.items.len(),1);
                assert_eq!(d.library.items[0].name,"demo.bin");
                assert!(matches!(requests.try_recv(),Ok(Command::Start{..})));
                d
            });
            Root::new(view,window,cx)
        });
    }

    #[gpui::test]
    fn search_from_empty_library_and_add_offline(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api", server.local_addr().unwrap());
        let (received, initial_request) = std::sync::mpsc::channel();
        let index = thread::spawn(move || {
            let (mut first, _) = server.accept().unwrap();
            let line = BufReader::new(&first).lines().next().unwrap().unwrap();
            assert!(line.contains("t=search") && !line.contains("&q="));
            received.send(()).unwrap();
            let _ = write!(first, "HTTP/1.0 200 OK\r\n\r\n<rss><channel/></rss>");
            drop(first);
            let (mut client, _) = server.accept().unwrap();
            let line = BufReader::new(&client).lines().next().unwrap().unwrap();
            assert!(line.contains("&q=demo&apikey=test-key"));
            let mut xml = String::new();
            for n in 1..=15 {
                xml.push_str(&format!("<item><title>Test {n}</title><link>magnet:?xt=urn:btih:{n:040x}</link><seeders>{n}</seeders></item>"));
            }
            write!(
                client,
                "HTTP/1.0 200 OK\r\n\r\n<rss><channel>{xml}{xml}</channel></rss>"
            )
            .unwrap();
        });
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Desk::new(store, library, window, cx));
            handle = Some(view.clone());
            Root::new(view, window, cx)
        });
        let desk = handle.unwrap();
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id| {
            let at = cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("missing {id}"))
                .center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "explore");
        click(cx, "new-source");
        click(cx, "RSS");
        cx.update(|_, cx| {
            assert!(desk.read(cx).catalog.editor.as_ref().unwrap().kind == Kind::Rss)
        });
        click(cx, "Torznab");
        cx.update(|window, cx| {
            let form = desk.read(cx).catalog.editor.as_ref().unwrap();
            let endpoint = form.endpoint.clone();
            let key = form.key.clone();
            endpoint.update(cx, |f, cx| f.set_value(url, window, cx));
            key.update(cx, |f, cx| f.set_value("test-key", window, cx));
        });
        click(cx, "save-source");
        assert!(cx.debug_bounds("catalog-loading").is_some());
        // The two HTTP requests run on independent threads. Make sure the
        // fixture receives the initial feed before submitting the search.
        initial_request
            .recv_timeout(Duration::from_secs(8))
            .unwrap();
        cx.update(|window, cx| {
            let d = desk.read(cx);
            assert!(d.panel.is_none() && d.catalog.sources.len() == 1);
            assert_eq!(&*d.folder.indexers().unwrap()[0].key, "test-key");
            assert!(
                !serde_json::to_string(&d.library)
                    .unwrap()
                    .contains("test-key")
            );
            d.catalog
                .query
                .clone()
                .update(cx, |field, cx| field.set_value("demo", window, cx));
        });
        click(cx, "lookup");
        cx.update(|_, cx| {
            desk.update(cx, |d, cx| {
                let start = Instant::now();
                while !d.catalog.jobs.is_empty() {
                    assert!(start.elapsed() < Duration::from_secs(8));
                    thread::sleep(Duration::from_millis(10));
                    d.poll(cx);
                }
                assert!(d.catalog.errors.is_empty(), "{:?}", d.catalog.errors);
                assert_eq!(d.catalog.hits.len(), 15);
                assert_eq!(d.catalog.hits[0].seeds, Some(15));
            });
        });
        index.join().unwrap();
        cx.run_until_parked();
        click(cx, "compact");
        cx.update(|_, cx| assert!(!desk.read(cx).catalog.grid));
        click(cx, "gallery");
        cx.update(|_, cx| {
            let c = &desk.read(cx).catalog;
            assert!(c.grid && c.jobs.is_empty());
            assert_eq!(c.hits.len(), 15);
        });
        click(cx, "add-hit-0");
        cx.update(|_, cx| {
            let d = desk.read(cx);
            assert!(!d.catalog.visible && !d.online());
            assert_eq!(d.library.items.len(), 1);
            assert_eq!(d.library.items[0].name, "Test 15");
        });
        click(cx, "explore");
        cx.update(|_, cx| {
            let catalog = &desk.read(cx).catalog;
            assert_eq!(catalog.submitted.as_deref(), Some(""));
            assert!(catalog.query.read(cx).value().is_empty());
        });
        click(cx, "settings-2");
        cx.update(|window, cx| {
            let editor = desk.read(cx).catalog.editor.as_ref().unwrap();
            assert_eq!(editor.key.read(cx).value().as_ref(), "test-key");
            editor.endpoint.clone().update(cx, |field, cx| {
                field.set_value("https://other.test/api", window, cx)
            });
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(
                desk.read(cx)
                    .catalog
                    .editor
                    .as_ref()
                    .unwrap()
                    .key
                    .read(cx)
                    .value()
                    .is_empty()
            )
        });
        click(cx, "delete-source");
        cx.update(|_, cx| assert!(desk.read(cx).folder.indexers().unwrap().is_empty()));
    }
}
