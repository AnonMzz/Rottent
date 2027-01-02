#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod catalog;
mod cinema;
mod cloud;
mod countries;
mod documents;
mod engine;
mod limits;
mod model;
mod moka;
mod player;
#[path = "../worker/src/protocol.rs"]
mod protocol;
#[cfg(test)]
#[path = "../worker/src/rates.rs"]
mod rates;
mod reconnect;
mod search;
#[cfg(target_os = "macos")]
mod tv;
mod ui;
mod vpn;

use engine::Engine;
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{InputEvent, InputState},
};
use model::{Credentials, Item, Library, Store};
use moka::{Moka, Mood};
use protocol::{Command, Event, Failure};
use reconnect::Reconnect;
use rust_embed::RustEmbed;
use std::{
    borrow::Cow,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use vpn::Profile;
use zeroize::Zeroizing;

#[derive(RustEmbed)]
#[folder = "assets/"]
struct Art;

impl AssetSource for Art {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(asset) = Self::get(path) {
            return Ok(Some(asset.data));
        }
        gpui_component_assets::Assets.load(path)
    }
    fn list(&self, prefix: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut files = gpui_component_assets::Assets.list(prefix)?;
        files.extend(
            Self::iter()
                .filter(|s| s.starts_with(prefix))
                .map(SharedString::from),
        );
        Ok(files)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Running,
    Queued,
    Paused,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    #[cfg(target_os = "macos")]
    Tv,
    Removal,
    Transfers,
    Storage,
    Indexer(Option<usize>),
    Destination,
    Add,
    Vpn,
    ConfirmDirect,
}

#[derive(Clone, Copy)]
enum Act {
    #[cfg(target_os = "macos")]
    Tv(tv::Action),
    ConfirmDirect,
    EnableVpn,
    ApplyLimits,
    PeerUpload,
    Video(player::Control),
    PlayLocal(usize, usize),
    Place(cloud::Placement),
    Cloud(cloud::Action),
    Show(Panel),
    Close,
    Browse(bool),
    BrowseDestination,
    ResetDestination,
    ApplyDestination,
    AddLink,
    Explore,
    SelectSource(Option<usize>),
    SetKind(search::Kind),
    SaveSource,
    DeleteSource,
    Lookup,
    CancelLookup,
    AddHit(usize),
    SetGrid(bool),
    Filter(Filter),
    Search,
    Connect,
    RetryNow,
    SaveLogin,
    ClearLogin,
    Disconnect,
    Forget,
    Toggle(usize),
    Expand(usize),
    Sort(usize, model::Order),
    Remove(usize),
    RemoveLocal,
    RemoveRemote,
    ConfirmRemoval,
    Open(Option<usize>),
    Dismiss,
}

struct LoginForm {
    user: Entity<InputState>,
    pass: Entity<InputState>,
    saved: bool,
    edited: bool,
}

type Connector = dyn FnMut(Arc<Profile>, Credentials, Vec<PathBuf>) -> Engine;

struct Desk {
    #[cfg(target_os = "macos")]
    tv: Option<tv::Share>,
    folder: Store,
    library: Library,
    profile: Option<Arc<Profile>>,
    engine: Option<Engine>,
    connector: Box<Connector>,
    direct_connector: Box<dyn FnMut(Vec<PathBuf>) -> anyhow::Result<Engine>>,
    transfer_form: Option<limits::Form>,
    reconnect: Option<Reconnect>,
    cat: Entity<Moka>,
    activity: ui::Activity,
    library_scroll: ScrollHandle,
    scroll_gesture: Option<(Point<Pixels>, Instant, ScrollHandle)>,
    filter: Filter,
    panel: Option<Panel>,
    removal: Option<cloud::removal::Removal>,
    pending_destination: Option<PathBuf>,
    catalog: catalog::Catalog,
    drive: cloud::Drive,
    awaiting: Vec<Item>,
    search: bool,
    query: Entity<InputState>,
    link: Entity<InputState>,
    login: Option<LoginForm>,
    focus: FocusHandle,
    message: Option<String>,
    last_save: Instant,
    transition: usize,
}

impl Desk {
    fn new(folder: Store, library: Library, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_connector(folder, library, window, cx, Engine::connect)
    }

    fn with_connector(
        folder: Store,
        mut library: Library,
        window: &mut Window,
        cx: &mut Context<Self>,
        connect: impl FnMut(Arc<Profile>, Credentials, Vec<PathBuf>) -> Engine + 'static,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let cat = cx.new(|cx| Moka::new(window, cx));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Filtrer par nom…"));
        let link = cx.new(|cx| InputState::new(window, cx).placeholder("magnet:?xt=urn:btih:…"));
        cx.subscribe(&query, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe_in(&link, window, |desk, _, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                desk.act(Act::AddLink, window, cx);
            }
        })
        .detach();
        let mut message = folder
            .organize(&mut library)
            .err()
            .map(|e| Failure::message(&e));
        let profile = if library.direct {
            None
        } else {
            match folder.load_profile(&mut library) {
                Ok(p) => p.map(Arc::new),
                Err(_) => {
                    message =
                        Some("Profil VPN indisponible. Importe à nouveau le fichier .ovpn.".into());
                    None
                }
            }
        };
        cx.spawn(async move |this, cx| {
            let mut delay = 150;
            loop {
                Timer::after(Duration::from_millis(delay)).await;
                let Ok(next_delay) = this.update(cx, |desk, cx| {
                    desk.poll(cx);
                    #[cfg(target_os = "macos")]
                    if desk.tv.as_ref().is_some_and(|tv| tv.playing()) {
                        return 8;
                    }
                    if desk.drive.player.is_some() { 16 } else { 150 }
                }) else {
                    break;
                };
                delay = next_delay;
            }
        })
        .detach();
        let mut desk = Self {
            #[cfg(target_os = "macos")]
            tv: None,
            awaiting: vec![],
            drive: cloud::Drive::new(&folder, window, cx),
            catalog: catalog::Catalog::new(&folder, window, cx),
            folder,
            library,
            profile,
            engine: None,
            connector: Box::new(connect),
            direct_connector: Box::new(Engine::direct),
            transfer_form: None,
            reconnect: None,
            cat,
            activity: ui::Activity::default(),
            library_scroll: ScrollHandle::new(),
            scroll_gesture: None,
            filter: Filter::All,
            panel: None,
            removal: None,
            pending_destination: None,
            search: false,
            query,
            link,
            login: None,
            focus,
            message,
            last_save: Instant::now(),
            transition: 0,
        };
        if desk.message.is_none()
            && (desk.library.direct || desk.profile.is_some())
            && let Err(e) = desk.start_saved_session()
        {
            desk.message = Some(e.to_string());
        }
        desk.refresh(None, cx);
        desk
    }

    fn change_network(&mut self, direct: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.direct == direct {
            return;
        }
        // Stop the previous client (including any pending reconnect) before
        // applying the new policy. An unsuccessful save never starts direct.
        self.library.direct = false;
        self.clear_engine();
        self.login = None;
        self.panel = Some(Panel::Vpn);
        self.library.direct = direct;
        if self.folder.save(&self.library).is_err() {
            self.library.direct = false;
            self.message = Some(if direct {
                "Échec de l’enregistrement. La connexion directe reste désactivée."
            } else {
                "Transferts arrêtés. Le mode direct reste enregistré pour le prochain démarrage. Vérifie l’espace disque avant de quitter."
            }.into());
            return;
        }
        if !direct {
            match self.folder.load_profile(&mut self.library) {
                Ok(profile) => self.profile = profile.map(Arc::new),
                Err(_) => {
                    self.profile = None;
                    self.message =
                        Some("Profil VPN indisponible. Importe à nouveau le fichier .ovpn.".into());
                    return;
                }
            }
            if self.profile.is_none() {
                return;
            }
        }
        match self.start_saved_session() {
            Ok(()) => self.panel = None,
            Err(e) => {
                self.show_login(window, cx);
                self.message = Some(e.to_string());
            }
        }
    }

    fn start_saved_session(&mut self) -> anyhow::Result<()> {
        if self.library.direct {
            self.folder.organize(&mut self.library)?;
            self.engine = Some((self.direct_connector)(
                self.folder.prepare_session(&self.library)?,
            )?);
            return Ok(());
        }
        let profile = self
            .profile
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Choisis un profil VPN."))?;
        let login = self
            .folder
            .saved_login(profile, self.library.profile_sha256.as_deref())?;
        self.start_session(login)
    }

    fn start_session(&mut self, login: Credentials) -> anyhow::Result<()> {
        anyhow::ensure!(!self.library.direct, "Active le VPN avant de te connecter.");
        let profile = self
            .profile
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Choisis un profil VPN."))?;
        self.folder.organize(&mut self.library)?;
        let directories = self.folder.prepare_session(&self.library)?;
        self.remember_profile(&login);
        self.engine = Some((self.connector)(profile, login, directories));
        Ok(())
    }

    fn remember_profile(&mut self, login: &Credentials) {
        if self.library.profile_sha256.as_ref() != Some(&login.profile_sha256) {
            self.library.profile_sha256 = Some(login.profile_sha256.clone());
            self.save();
        }
    }

    // Recreate both inputs on each opening to reset masking and undo history.
    fn show_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.login = None;
        let Some(profile) = self
            .profile
            .as_ref()
            .filter(|p| !self.library.direct && p.auth && !self.session_pending_or_connected())
        else {
            return;
        };
        let saved = match self.folder.credentials(profile) {
            Ok(value) => value,
            Err(_) => {
                self.message = Some("Impossible de lire vpn.json. Vérifie ses permissions ou enregistre à nouveau tes identifiants.".into());
                None
            }
        };
        let user = cx.new(|cx| InputState::new(window, cx).placeholder("Identifiant OpenVPN"));
        let pass = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Mot de passe OpenVPN")
                .masked(true)
        });
        if let Some(record) = &saved {
            user.update(cx, |s, cx| s.set_value(record.username.clone(), window, cx));
            pass.update(cx, |s, cx| {
                s.set_value(record.password.to_string(), window, cx)
            });
        }
        for field in [&user, &pass] {
            cx.subscribe_in(
                field,
                window,
                |desk, _, e: &InputEvent, window, cx| match e {
                    InputEvent::Change => {
                        if let Some(login) = desk.login.as_mut() {
                            login.edited = true;
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => desk.act(Act::Connect, window, cx),
                    _ => {}
                },
            )
            .detach();
        }
        self.login = Some(LoginForm {
            user,
            pass,
            saved: saved.is_some(),
            edited: false,
        });
    }

    fn submit_login(&mut self, cx: &mut Context<Self>) -> anyhow::Result<Credentials> {
        let profile = self
            .profile
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Choisis un profil VPN."))?;
        let mut credentials = Credentials::empty(profile);
        if profile.auth {
            let form = self
                .login
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("Rouvre le panneau VPN."))?;
            credentials.username = form.user.read(cx).value().trim().to_owned();
            credentials.password = Zeroizing::new(form.pass.read(cx).value().to_string());
            Profile::validate_login(&credentials.username, &credentials.password)?;
            self.folder.save_credentials(&credentials).map_err(|_| {
                anyhow::anyhow!(
                    "Impossible d’enregistrer vpn.json. Vérifie l’accès au dossier Rottent."
                )
            })?;
            form.saved = true;
            form.edited = false;
            self.remember_profile(&credentials);
        }
        Ok(credentials)
    }

    fn online(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.ready)
    }

    fn session_pending_or_connected(&self) -> bool {
        self.engine.is_some() || self.reconnect.is_some()
    }

    fn save(&mut self) {
        if let Err(e) = self.folder.save(&self.library) {
            if Failure::from_error(&e) == Failure::DiskFull {
                self.message = Some(
                    "Disque plein. Libère de l’espace pour enregistrer la file d’attente.".into(),
                );
            } else if self.message.is_none() {
                self.message =
                    Some("Impossible d’enregistrer la file d’attente sur le disque.".into());
            }
        }
        self.last_save = Instant::now();
    }

    fn refresh(&mut self, reaction: Option<Mood>, cx: &mut Context<Self>) {
        for item in &mut self.library.items {
            if item.videos.is_none()
                && let Some(dir) = self.folder.video_dir(item)
            {
                let id = item.id.clone();
                item.videos = Some(Vec::new());
                let scan = cx.background_spawn(async move { Store::videos(dir) });
                cx.spawn(async move |this, cx| {
                    let files = scan.await;
                    let _ = this.update(cx, |desk, cx| {
                        if let Some(item) = desk.library.items.iter_mut().find(|item| item.id == id)
                        {
                            item.videos = Some(files);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let items = &self.library.items;
        self.activity.record(Instant::now(), items);
        let mood = if self.drive.visible && self.drive.listing() {
            Mood::Loading
        } else if self.session_pending_or_connected() && !self.online() {
            Mood::Connecting
        } else if items.iter().any(Item::active) {
            if self.online() {
                Mood::Working
            } else {
                Mood::Watching
            }
        } else {
            Mood::Nap
        };
        self.cat.update(cx, |cat, cx| {
            cat.mood = mood;
            if let Some(m) = reaction {
                cat.react(m);
            }
            cx.notify();
        });
        cx.notify();
    }

    fn shutdown(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.tv = None;
        }
        self.reconnect = None;
        self.engine.take();
        self.save();
    }

    fn clear_engine(&mut self) {
        self.interrupt_removal();
        #[cfg(target_os = "macos")]
        if let Some(tv) = &mut self.tv {
            tv.reset_cloud()
        }
        self.drive.disconnect();
        self.catalog.posters.cancel();
        for job in &mut self.catalog.jobs {
            job.reply = None;
        }
        self.reconnect = None;
        if self.engine.take().is_some_and(|e| e.ready) {
            for item in &mut self.library.items {
                item.idle();
            }
            self.save();
        }
    }

    fn session_error(&mut self, message: String) {
        self.reconnect = None;
        if self.panel == Some(Panel::Vpn) {
            self.panel = None;
        }
        self.login = None;
        self.message = Some(message);
    }

    fn retry_now(&mut self) {
        if self.engine.is_none()
            && (self.reconnect.is_some() || self.library.direct)
            && let Err(e) = self.start_saved_session()
        {
            self.session_error(e.to_string());
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        self.poll_at(Instant::now(), cx);
    }

    fn poll_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if self.poll_tv() {
            cx.notify()
        }
        self.poll_catalog(cx);
        if self.drive.player.as_mut().is_some_and(|p| p.poll(cx)) {
            cx.notify()
        }
        if self.drive.visible
            && self.drive.form.is_none()
            && self.drive.player.is_none()
            && let Some(engine) = self.engine.as_ref().filter(|e| e.ready)
            && self.drive.cinema.poll(&engine.commands, cx)
        {
            cx.notify()
        }

        let Some(engine) = self.engine.as_ref() else {
            // Only the UI poller starts retries. Cancelling leaves no timer task
            // behind that could reconnect a disconnected or replaced profile.
            if let Some(retry) = &mut self.reconnect {
                if now >= retry.deadline {
                    self.retry_now();
                    self.refresh(None, cx);
                } else {
                    let seconds = (retry.deadline - now).as_secs_f64().ceil() as u64;
                    if retry.remaining_secs != seconds {
                        retry.remaining_secs = seconds;
                        cx.notify();
                    }
                }
            }
            return;
        };
        let events: Vec<_> = engine.events.try_iter().collect();
        if events.is_empty() {
            return;
        }
        let mut reaction = None;
        let mut redraw = false;
        for event in events {
            #[cfg(target_os = "macos")]
            if matches!(&event,Event::Cloud{request,..} if self.tv.as_ref().is_some_and(|t|t.handles(*request)))
            {
                if let Event::Cloud { request, reply } = event {
                    let tv = self.tv.as_mut().unwrap();
                    let before = tv.playing();
                    tv.event(request, reply);
                    if before != tv.playing() {
                        cx.notify()
                    }
                }
                continue;
            }
            if let Some(p) = &mut self.drive.player
                && matches!(&event,Event::Cloud{request,..} if p.request()==Some(*request))
            {
                let Event::Cloud { reply, .. } = event else {
                    unreachable!()
                };
                if reply.finished {
                    self.message = reply.error;
                    p.clear_images(cx);
                    self.drive.player = None;
                    cx.notify();
                } else {
                    let update_controls = reply.video.is_none();
                    if let Err(e) = p.event(reply) {
                        p.clear_images(cx);
                        self.drive.player = None;
                        self.message = Some(e.to_string());
                        cx.notify();
                    } else if update_controls {
                        cx.notify()
                    }
                }
                continue;
            }
            redraw = true;
            match event {
                Event::Cloud { request, reply } => {
                    reaction = self.removal_cloud_event(request, reply, cx).or(reaction);
                }
                Event::Fetched { request, response } => {
                    if let Some(reply) = self
                        .catalog
                        .jobs
                        .iter()
                        .chain(self.catalog.posters.jobs.iter().map(|(_, job)| job))
                        .find(|job| job.id == request)
                        .and_then(|job| job.reply.as_ref())
                        .or_else(|| self.drive.cinema.reply(request))
                    {
                        let _ = reply.send(response);
                    }
                }
                Event::Ready => {
                    let engine = self.engine.as_mut().unwrap();
                    if engine.ready {
                        continue;
                    }
                    engine.ready = true;
                    self.refresh_drive();
                    self.reconnect = None;
                    if self.library.limits.has_rates() {
                        self.send_limits();
                    }
                    self.pump_transfers();
                    reaction = Some(Mood::Joy);
                }
                Event::Released { id } => self.released(&id, cx),
                Event::Progress(mut progress) => {
                    // A final manifest may arrive just after the pause click.
                    if !progress.files.is_empty()
                        && let Some(item) = self
                            .library
                            .items
                            .iter_mut()
                            .find(|i| i.id == progress.id && i.cloud.is_none())
                    {
                        item.files = std::mem::take(&mut progress.files);
                        self.save();
                    }
                    if let Some(i) = self
                        .library
                        .items
                        .iter()
                        .position(|i| i.id == progress.id && i.card.running && i.active())
                    {
                        self.library.items[i].progress(progress);
                        if self.library.items[i].finished {
                            reaction = Some(Mood::Joy);
                            if let Err(e) = self.folder.finish(&mut self.library, i) {
                                self.message = Some(Failure::message(&e));
                            }
                            self.save();
                        }
                    }
                }
                Event::Failed { id, reason } => {
                    if let Some(item) = self
                        .library
                        .items
                        .iter_mut()
                        .find(|i| i.id == id && i.card.running && i.active())
                    {
                        item.fail(reason);
                        if reason == Failure::DiskFull {
                            self.message = Some("Disque plein. Libère de l’espace sur le disque de destination, puis clique sur « Reprendre ».".into());
                        }
                        reaction = Some(Mood::Alarm);
                        self.save();
                    }
                }
                Event::Fatal { reason } => {
                    let retry = ((self.online() || self.reconnect.is_some())
                        && self.library.items.iter().any(Item::active)
                        && engine::can_retry(&reason))
                    .then(|| Reconnect::schedule(self.reconnect.as_ref(), now));
                    self.clear_engine();
                    if let Some(retry) = retry {
                        self.reconnect = Some(retry);
                    } else {
                        self.session_error(if self.library.direct {
                            "Connexion directe interrompue. Ouvre les réglages réseau pour réessayer.".into()
                        } else {
                            engine::explain(&reason)
                        });
                    }
                    reaction = Some(Mood::Alarm);
                    break;
                }
            }
        }
        if !redraw {
            return;
        }
        self.pump_transfers();
        // S3 persists each durable checkpoint. Avoid rewriting large torrent
        // metadata on idle S3 ticks while waiting for a peer or a slow PUT.
        if self.last_save.elapsed() > Duration::from_secs(12)
            && self
                .library
                .items
                .iter()
                .any(|i| i.active() && i.cloud.is_none())
        {
            self.save();
        }
        self.refresh(reaction, cx);
    }

    fn insert(&mut self, item: Item) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self
                .library
                .items
                .iter()
                .chain(&self.awaiting)
                .any(|i| i.id == item.id),
            "Ce torrent est déjà dans la bibliothèque."
        );
        anyhow::ensure!(
            !self.drive.failed_load,
            "Vérifie la configuration s3.json avant d’ajouter un torrent."
        );
        self.catalog.cancel();
        self.awaiting.push(item);
        if self.drive.config.is_some() {
            self.panel = Some(Panel::Storage);
            self.transition += 1;
        } else {
            self.place(cloud::Placement::Local);
        }
        Ok(())
    }

    fn place(&mut self, mode: cloud::Placement) {
        if self.awaiting.is_empty() {
            return;
        }
        if mode != cloud::Placement::Local && self.drive.config.is_none() {
            self.message = Some("Relie le bucket avant d’envoyer ce torrent.".into());
            return;
        }
        for mut item in std::mem::take(&mut self.awaiting) {
            item.cloud = self.drive.target(mode);
            self.library.items.insert(0, item);
        }
        self.pump_transfers();
        self.drive.hide();
        self.catalog.visible = false;
        self.catalog.editor = None;
        self.search = false;
        self.filter = Filter::All;
        self.login = None;
        self.panel = None;
        self.transition += 1;
        self.save();
    }

    fn files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if self.removal.is_some() {
            return;
        }
        self.message = None;
        for path in paths {
            let result = if path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ovpn"))
            {
                if self.library.direct {
                    self.message = Some("Active le VPN avant d’importer un profil.".into());
                    break;
                }
                if self.session_pending_or_connected() {
                    self.message = Some("Déconnecte le VPN avant de changer de profil.".into());
                    break;
                }
                Profile::load(path).and_then(|p| {
                    if self
                        .profile
                        .as_ref()
                        .is_none_or(|current| current.fingerprint != p.fingerprint)
                    {
                        self.folder.forget_credentials().map_err(|_| {
                            anyhow::anyhow!("Impossible d’effacer les anciens identifiants.")
                        })?;
                    }
                    self.folder.copy_profile(path, &p)?;
                    self.library.profile_local = true;
                    self.library.profile_sha256 = Some(p.fingerprint.clone());
                    self.profile = Some(Arc::new(p));
                    self.library.profile = Some(path.clone());
                    self.catalog.cancel();
                    self.catalog.editor = None;
                    self.panel = Some(Panel::Vpn);
                    self.show_login(window, cx);
                    self.save();
                    Ok(())
                })
            } else {
                Item::from_file(path).and_then(|i| self.insert(i))
            };
            if let Err(err) = result {
                self.message = Some(err.to_string());
            }
        }
        self.focus.focus(window);
        if !self.awaiting.is_empty() {
            self.panel = Some(Panel::Storage);
        }
        self.refresh(
            Some(if self.message.is_some() {
                Mood::Alarm
            } else {
                Mood::Joy
            }),
            cx,
        );
    }

    fn act(&mut self, action: Act, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_gesture = None;
        if let Some(r) = &self.removal
            && (r.status().is_some()
                || !matches!(
                    action,
                    Act::RemoveLocal
                        | Act::RemoveRemote
                        | Act::ConfirmRemoval
                        | Act::Close
                        | Act::Dismiss
                ))
        {
            return;
        }
        if let Some(player) = &mut self.drive.player {
            if let Act::Video(cmd) = action {
                if matches!(cmd, player::Control::Fullscreen) {
                    window.toggle_fullscreen()
                } else {
                    player.act(cmd)
                }
                cx.notify();
            }
            if matches!(action, Act::Close) {
                if player.initial_fullscreen != window.is_fullscreen() {
                    window.toggle_fullscreen()
                }
                player.clear_images(cx);
                self.drive.player = None;
                self.focus.focus(window);
                cx.notify();
            }
            return;
        }
        self.message = None;
        let mut reaction = None;
        if self.panel == Some(Panel::Storage)
            && !matches!(action, Act::Place(_) | Act::Close | Act::Dismiss)
        {
            return;
        }
        match action {
            #[cfg(target_os = "macos")]
            Act::Tv(a) => {
                if let Err(e) = self.tv_action(a) {
                    self.message = Some(e.to_string())
                }
            }
            Act::Video(_) => (),
            Act::PlayLocal(i, video) => {
                let Some(item) = self.library.items.get(i) else {
                    return;
                };
                match self
                    .folder
                    .video_path(item, video)
                    .and_then(|path| player::Player::local(&path, window.is_fullscreen()))
                {
                    Ok(player) => {
                        self.focus.focus(window);
                        self.drive.player = Some(player);
                    }
                    Err(e) => self.message = Some(e.to_string()),
                }
            }
            Act::ApplyLimits => match self.apply_limits(cx) {
                Ok(()) => {
                    self.transfer_form = None;
                    self.panel = None;
                    self.focus.focus(window);
                }
                Err(e) => self.message = Some(Failure::message(&e)),
            },
            Act::PeerUpload => {
                if let Some(form) = &mut self.transfer_form {
                    form.no_upload = !form.no_upload;
                }
            }
            Act::Place(mode) => {
                self.place(mode);
                self.focus.focus(window);
                reaction = Some(Mood::Joy);
            }
            Act::Cloud(action) => {
                if let Err(err) = self.cloud_action(action, window, cx) {
                    self.message = Some(Failure::message(&err));
                }
            }
            Act::Explore => {
                self.drive.hide();
                self.catalog.visible = !self.catalog.visible;
                self.transition += 1;
                if self.catalog.visible && !self.catalog.sources.is_empty() {
                    self.show_latest(window, cx);
                } else {
                    self.catalog.cancel();
                    self.focus.focus(window);
                }
            }
            Act::SelectSource(source) => {
                self.catalog.reset(source);
                if self.catalog.query.read(cx).value().trim().is_empty() {
                    self.show_latest(window, cx);
                } else {
                    self.catalog.query.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            Act::CancelLookup => {
                self.catalog.reset(self.catalog.selected);
                self.catalog.query.update(cx, |s, cx| s.focus(window, cx));
            }
            Act::SetKind(kind) => {
                if let Some(editor) = &mut self.catalog.editor {
                    editor.kind = kind;
                }
            }
            Act::SaveSource | Act::DeleteSource => {
                if let Err(e) = self.change_source(matches!(action, Act::DeleteSource), window, cx)
                {
                    self.message = Some(e.to_string());
                }
            }
            Act::SetGrid(grid) => {
                if self.catalog.grid != grid {
                    self.catalog.grid = grid;
                    self.catalog.posters.cancel();
                    self.catalog.scroll = UniformListScrollHandle::new();
                }
            }
            Act::Lookup => {
                if let Err(e) = self.lookup(cx) {
                    self.message = Some(e.to_string());
                }
            }
            Act::AddHit(i) => {
                if let Err(e) = self.add_hit(i) {
                    self.message = Some(e.to_string());
                } else {
                    self.focus.focus(window);
                    if !self.catalog.visible {
                        reaction = Some(Mood::Joy);
                    }
                }
            }
            Act::Show(panel) => {
                self.pending_destination = None;
                self.catalog.editor = None;
                if self.catalog.adding.is_some() {
                    self.catalog.cancel();
                }
                if panel == Panel::Transfers {
                    self.transfer_form = Some(limits::Form::new(self.library.limits, window, cx));
                }
                if panel == Panel::Vpn && self.panel != Some(panel) {
                    self.show_login(window, cx);
                }
                self.panel = Some(panel);
                self.transition += 1;
                self.focus.focus(window);
                if let Panel::Indexer(index) = panel {
                    self.login = None;
                    self.catalog.edit(index, window, cx);
                }
                if panel == Panel::Add {
                    self.login = None;
                    self.link.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            Act::BrowseDestination => {
                let selection = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choisir ce dossier".into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    let result = selection.await;
                    let _ = this.update(cx, |desk, cx| {
                        if desk.panel != Some(Panel::Destination) {
                            return;
                        }
                        match result {
                            Ok(Ok(Some(mut paths))) => desk.pending_destination = paths.pop(),
                            Ok(Ok(None)) => return,
                            _ => {
                                desk.message =
                                    Some("Impossible d’ouvrir le sélecteur de dossier.".into())
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Act::ResetDestination => {
                self.pending_destination = Some(self.folder.default_root.clone());
            }
            Act::ApplyDestination => {
                let Some(root) = self.pending_destination.clone().filter(|root| {
                    self.panel == Some(Panel::Destination) && *root != self.folder.root
                }) else {
                    return;
                };
                if let Err(e) = self.folder.set_destination(&mut self.library, root) {
                    self.message = Some(Failure::message(&e));
                } else {
                    self.pending_destination = None;
                    self.panel = None;
                    self.focus.focus(window);
                    if self.session_pending_or_connected() {
                        // The guest's shared folders are fixed at boot.
                        self.clear_engine();
                        if let Err(e) = self.start_saved_session() {
                            self.session_error(format!(
                                "Dossier enregistré. Reconnexion impossible. {e}"
                            ));
                        }
                    }
                }
            }
            Act::Browse(vpn) => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: !vpn,
                    prompt: Some(if vpn { "Importer le profil" } else { "Ajouter" }.into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = paths.await {
                        let _ = cx
                            .update(|w, cx| this.update(cx, |desk, cx| desk.files(&paths, w, cx)));
                    }
                })
                .detach();
            }
            Act::AddLink => {
                let link = self.link.read(cx).value();
                match Item::from_magnet(&link).and_then(|i| self.insert(i)) {
                    Ok(()) => {
                        self.link.update(cx, |s, cx| s.set_value("", window, cx));
                        self.focus.focus(window);
                        reaction = Some(Mood::Joy);
                    }
                    Err(e) => self.message = Some(e.to_string()),
                }
            }
            Act::Close => {
                self.removal = None;
                self.transfer_form = None;
                self.awaiting.clear();
                self.pending_destination = None;
                self.catalog.editor = None;
                if self.panel.take().is_none() {
                    if self.drive.visible {
                        self.drive.hide();
                    } else if self.catalog.visible {
                        self.catalog.visible = false;
                        self.catalog.cancel();
                    } else {
                        self.search = false;
                    }
                }
                self.focus.focus(window);
                self.login = None;
            }
            Act::Filter(filter) => {
                self.filter = filter;
                self.transition += 1;
                self.focus.focus(window);
            }
            Act::Search => {
                self.search = !self.search;
                if self.search {
                    self.query.update(cx, |s, cx| {
                        s.set_value("", window, cx);
                        s.focus(window, cx);
                    });
                } else {
                    self.focus.focus(window);
                }
            }
            Act::Forget | Act::ClearLogin => {
                if !self.session_pending_or_connected() {
                    if self.folder.forget_credentials().is_err() {
                        self.message = Some("Impossible d’effacer les identifiants.".into());
                    } else {
                        if matches!(action, Act::Forget) {
                            if let Err(e) = self.folder.forget_profile() {
                                self.message = Some(format!(
                                    "La copie privée du profil n’a pas pu être effacée. {e}"
                                ));
                            }
                            self.library.profile_local = false;
                            self.profile = None;
                            self.library.profile = None;
                            self.library.profile_sha256 = None;
                            self.save();
                        }
                        self.show_login(window, cx);
                        self.focus.focus(window);
                    }
                }
            }
            Act::ConfirmDirect => {
                if self.panel == Some(Panel::ConfirmDirect) {
                    self.change_network(true, window, cx);
                }
            }
            Act::EnableVpn => {
                if self.panel == Some(Panel::Vpn) {
                    self.change_network(false, window, cx);
                }
            }
            Act::Connect | Act::SaveLogin => {
                if self.library.direct
                    || self.session_pending_or_connected()
                    || self.panel != Some(Panel::Vpn)
                {
                    return;
                }
                match self.submit_login(cx) {
                    Err(e) => self.message = Some(e.to_string()),
                    Ok(_) if matches!(action, Act::SaveLogin) => {
                        self.focus.focus(window);
                    }
                    Ok(login) => {
                        if let Err(e) = self.start_session(login) {
                            self.message = Some(e.to_string());
                        } else {
                            self.login = None;
                            self.panel = None;
                            self.focus.focus(window);
                            reaction = Some(Mood::Connecting);
                        }
                    }
                }
            }
            Act::RetryNow => self.retry_now(),
            Act::Disconnect => {
                self.clear_engine();
                self.panel = None;
                self.focus.focus(window);
                reaction = Some(Mood::Nap);
            }
            Act::Expand(i) => {
                if let Some(item) = self.library.items.get_mut(i) {
                    item.card.expanded = !item.card.expanded;
                }
            }
            Act::Sort(i, order) => {
                if let Some(item) = self.library.items.get_mut(i) {
                    item.card.reverse = order == item.card.order && !item.card.reverse;
                    item.card.order = order;
                }
            }
            Act::Toggle(i) => {
                let Some(item) = self.library.items.get_mut(i) else {
                    return;
                };
                let running = item.card.running;
                item.paused = !item.paused;
                item.failure = None;
                item.idle();
                if item.paused {
                    let id = item.id.clone();
                    let cloud = item.cloud.is_some();
                    if cloud || running {
                        self.stop_transfer(id, cloud);
                    }
                    reaction = Some(Mood::Nap);
                } else {
                    reaction = Some(Mood::Watching);
                }
                self.pump_transfers();
                self.save();
            }
            Act::Remove(i) => {
                self.choose_removal(i);
                self.focus.focus(window);
            }
            Act::RemoveLocal => {
                if let Some(r) = &mut self.removal {
                    r.local = !r.local;
                }
            }
            Act::RemoveRemote => {
                if let Some(r) = &mut self.removal {
                    r.remote = !r.remote;
                }
            }
            Act::ConfirmRemoval => self.confirm_removal(cx),
            Act::Open(index) => {
                match self
                    .folder
                    .open_path(index.and_then(|i| self.library.items.get(i)))
                {
                    Ok(dir) => cx.open_with_system(&dir),
                    Err(e) => self.message = Some(e.to_string()),
                }
            }
            Act::Dismiss => (),
        }
        self.refresh(reaction, cx);
    }
}

actions!(
    rottent,
    [Quit, Import, NewLink, Find, Explore, Configure, Cancel]
);

#[cfg(target_os = "macos")]
actions!(rottent, [Minimize, FullScreen]);

#[cfg(target_os = "macos")]
fn hide_window_buttons(window: &Window) {
    use objc2_app_kit::{NSView, NSWindowButton};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI lends us the live content NSView on the AppKit main thread.
    // Hide only the buttons so the title bar keeps its native drag and resize behavior.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    if let Some(native) = view.window() {
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = native.standardWindowButton(kind) {
                button.setHidden(true);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(include_bytes!("../assets/art/dock.png"));
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: AppKit is initialized, on its main thread, with a live NSImage.
        unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&icon)) };
    }
}

fn main() -> anyhow::Result<()> {
    // Set VLC's module directory before starting GPUI or any worker threads.
    if let Ok(root) = player::runtime() {
        unsafe {
            std::env::set_var("VLC_PLUGIN_PATH", root.join("plugins"));
        }
    }
    let home = std::env::home_dir().expect("Dossier personnel introuvable");
    let (store, mut library) = Store::open(&home)?;
    // Offline upgrades use the same exclusive lock and journal as normal startup.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--organize")
    {
        store.ensure_downloads()?;
        store.organize(&mut library)?;
        store.load_profile(&mut library)?;
        return Ok(());
    }
    let app = Application::new().with_assets(Art);
    let documents = documents::listen(&app);
    app.run(move |cx| {
        #[cfg(target_os = "macos")]
        set_dock_icon();
        gpui_component::init(cx);
        Theme::change(ThemeMode::Light, None, cx);
        let theme = Theme::global_mut(cx);
        theme.radius = px(9.);
        theme.ring = rgb(0x8e78ff).into();
        theme.caret = rgb(0x694bff).into();
        theme.input = rgb(0xdeddec).into();
        cx.on_action(|_: &Quit, cx| cx.quit());
        let shortcut = |key: &str| format!("{}-{key}", if cfg!(windows) { "ctrl" } else { "cmd" });
        cx.bind_keys([
            KeyBinding::new(&shortcut("q"), Quit, None),
            KeyBinding::new(&shortcut("w"), Quit, None),
            KeyBinding::new(&shortcut("o"), Import, None),
            KeyBinding::new(&shortcut("n"), NewLink, None),
            KeyBinding::new(&shortcut("f"), Find, None),
            KeyBinding::new(&shortcut("k"), Explore, None),
            KeyBinding::new(&shortcut(","), Configure, None),
            #[cfg(target_os = "macos")]
            KeyBinding::new("cmd-m", Minimize, None),
            #[cfg(target_os = "macos")]
            KeyBinding::new("ctrl-cmd-f", FullScreen, None),
            KeyBinding::new("escape", Cancel, None),
        ]);
        cx.set_menus(vec![
            Menu {
                name: "Rottent".into(),
                items: vec![
                    MenuItem::action("VPN ou connexion directe…", Configure),
                    MenuItem::separator(),
                    MenuItem::action("Quitter Rottent", Quit),
                ],
            },
            Menu {
                name: "Fichier".into(),
                items: vec![
                    MenuItem::action("Ajouter un torrent…", NewLink),
                    MenuItem::action("Ouvrir un fichier…", Import),
                    MenuItem::action("Trouver des torrents", Explore),
                    MenuItem::action("Filtrer les transferts", Find),
                ],
            },
            #[cfg(target_os = "macos")]
            Menu {
                name: "Fenêtre".into(),
                items: vec![
                    MenuItem::action("Réduire", Minimize),
                    MenuItem::action("Basculer en plein écran", FullScreen),
                ],
            },
        ]);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1000.), px(692.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(850.), px(615.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Rottent".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    traffic_light_position: None,
                }),
                ..Default::default()
            },
            move |window, cx| {
                #[cfg(target_os = "macos")]
                hide_window_buttons(window);
                let desk = cx.new(|cx| Desk::new(store, library, window, cx));
                documents::import(documents, desk.clone(), window, cx);
                // Keep the entity alive until quit even when the last window
                // has already been released (Windows close button).
                let closing = desk.clone();
                cx.on_app_quit(move |cx| {
                    closing.update(cx, |desk, _| desk.shutdown());
                    async {}
                })
                .detach();
                cx.new(|cx| Root::new(desk, window, cx))
            },
        )
        .unwrap();
        cx.activate(true);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Act, Command, Credentials, Desk, Engine, Event, Failure, Item, Panel, Profile, Root, Store,
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext, prelude::*};
    use std::sync::mpsc;

    #[gpui::test]
    fn idle_session_sends_no_background_requests(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (mut store, library) = Store::open(home.path()).unwrap();
        store.prepare_session(&library).unwrap();
        cx.update(gpui_component::init);
        cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut desk = Desk::new(store, library, window, cx);
                let (commands, rx) = mpsc::channel();
                let (_tx, events) = mpsc::channel();
                desk.engine = Some(Engine::mock(commands, events, true));
                let now = std::time::Instant::now();
                desk.poll_at(now, cx);
                desk.poll_at(now + std::time::Duration::from_secs(86400), cx);
                desk.shutdown();
                assert!(matches!(rx.try_recv(), Ok(Command::Quit)));
                assert!(rx.try_recv().is_err());
                desk
            });
            Root::new(view, window, cx)
        });
    }

    #[gpui::test]
    fn disk_full_message_survives_dismissal_until_resume(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        let item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}", 1)).unwrap();
        let id = item.id.clone();
        library.items.push(item);
        cx.update(gpui_component::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, window, cx);
                let (commands, rx) = mpsc::channel();
                let (tx, events) = mpsc::channel();
                d.engine = Some(Engine::mock(commands, events, true));
                d.pump_transfers();
                assert!(matches!(rx.try_recv(), Ok(Command::Start { .. })));
                let failure = serde_json::json!({"event":"failed","id":id,"reason":"disk_full"});
                tx.send(serde_json::from_value(failure).unwrap()).unwrap();
                d.poll(cx);
                assert!(d.message.as_deref().unwrap().contains("Disque plein"));
                d.act(Act::Dismiss, window, cx);
                let item = &d.library.items[0];
                assert!(item.paused && d.message.is_none());
                assert_eq!(item.failure, Some(Failure::DiskFull));
                let saved: Item =
                    serde_json::from_value(serde_json::to_value(item).unwrap()).unwrap();
                assert_eq!(saved.failure, Some(Failure::DiskFull));
                d.act(Act::Toggle(0), window, cx);
                assert!(d.library.items[0].active() && d.library.items[0].failure.is_none());
                assert!(matches!(rx.try_recv(), Ok(Command::Start { .. })));
                d
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
    }

    #[test]
    fn disk_full_classification_preserves_other_errors() {
        use std::io::{Error, ErrorKind};
        let err = anyhow::Error::from(Error::from(ErrorKind::StorageFull)).context("save failed");
        assert_eq!(Failure::from_error(&err), Failure::DiskFull);
        let other = anyhow::Error::from(Error::from(ErrorKind::PermissionDenied));
        assert_eq!(Failure::from_error(&other), Failure::Other);
        let old = serde_json::json!({"event":"failed","id":"legacy"});
        assert!(matches!(
            serde_json::from_value(old),
            Ok(Event::Failed {
                reason: Failure::Other,
                ..
            })
        ));
    }

    #[gpui::test]
    fn relaunch_waits_for_vpn_and_only_resumes_still_active_items(cx: &mut TestAppContext) {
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
        // A 0.3.1 library only remembers the path, with the fingerprint in vpn.json.
        library.profile = Some(path);
        for n in 1..=5 {
            library
                .items
                .push(Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap());
        }
        library.items[0].done = 128;
        library.items[0].total = 512;
        library.items[1].paused = true;
        library.items[2].finished = true;
        store.save(&library).unwrap();
        drop(store);

        let (store, library) = Store::open(home.path()).unwrap();
        let expected = [library.items[0].id.clone(), library.items[4].id.clone()];
        let (commands, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut engine = Some(Engine::mock(commands, events, false));
        let downloads = store.downloads.clone();
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                Desk::with_connector(store, library, window, cx, move |loaded, login, root| {
                    assert_eq!(profile.fingerprint, loaded.fingerprint);
                    assert_eq!(login.username, "test");
                    assert_eq!(*login.password, "fixture");
                    assert_eq!(root, [downloads.canonicalize().unwrap()]);
                    assert!(root[0].is_dir());
                    engine.take().expect("unexpected second connection")
                })
            });
            handle = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.update(|window, cx| {
            handle.unwrap().update(cx, |d, cx| {
                assert!(d.engine.is_some() && !d.online() && d.message.is_none());
                assert_eq!(d.library.items[0].done, 128);
                d.act(Act::Toggle(3), window, cx);
                assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
                tx.send(Event::Ready).unwrap();
                tx.send(Event::Ready).unwrap();
                d.poll(cx);
                assert!(d.online());
                for id in expected {
                    assert!(matches!(rx.try_recv(), Ok(Command::Start { id: started, .. }) if started == id));
                }
                assert!(rx.try_recv().is_err());
                d.act(Act::Disconnect, window, cx);
                d.poll(cx);
                assert!(matches!(rx.try_recv(), Ok(Command::Quit)));
                assert!(d.engine.is_none() && d.library.items[0].active());
            });
        });
    }

    #[gpui::test]
    fn relaunch_without_saved_login_stays_offline(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("test.ovpn");
        std::fs::write(
            &path,
            "remote 192.0.2.1\nauth-user-pass\n<ca>\ntest\n</ca>\n",
        )
        .unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        library.profile = Some(path);
        cx.update(gpui_component::init);
        cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let d = Desk::with_connector(store, library, window, cx, |_, _, _| {
                    panic!("unexpected connection")
                });
                assert!(d.engine.is_none() && d.message.is_some());
                d
            });
            Root::new(view, window, cx)
        });
    }

    #[gpui::test]
    fn transfer_controls_fit_compact_window(cx: &mut TestAppContext) {
        use gpui::{px, size};
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        let mut item = Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}", 1)).unwrap();
        item.finished = true;
        item.videos = Some(vec![
            "Saison 1/Épisode 1.mkv".into(),
            "Saison 1/Épisode 2.mp4".into(),
        ]);
        library.items.push(item);
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| Desk::new(store, library, w, cx));
            handle = Some(view.clone());
            Root::new(view, w, cx)
        });
        let desk = handle.unwrap();
        cx.simulate_resize(size(px(850.), px(615.)));
        cx.run_until_parked();
        let click = |cx: &mut VisualTestContext, id| {
            let center = cx.debug_bounds(id).unwrap().center();
            cx.simulate_mouse_move(center, None, Modifiers::default());
            cx.simulate_click(center, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "local-video-0");
        assert!(cx.debug_bounds("file-0-1").is_some());
        click(cx, "local-video-0");
        cx.update(|_, cx| assert!(!desk.read(cx).library.items[0].card.expanded));
        click(cx, "transfer-limits");
        cx.update(|w, cx| {
            let form = desk.read(cx).transfer_form.as_ref().unwrap();
            let (total, s3) = (form.concurrent.clone(), form.s3_concurrent.clone());
            total.update(cx, |s, cx| s.set_value("8", w, cx));
            s3.update(cx, |s, cx| s.set_value("10", w, cx));
        });
        click(cx, "toggle-upload");
        click(cx, "apply-limits");
        cx.update(|_, cx| assert!(desk.read(cx).message.is_some()));
        let panel = cx.debug_bounds("transfer-panel").unwrap();
        assert!(panel.size.height < px(615.) && panel.size.width < px(850.));
        for id in ["apply-limits", "toggle-upload", "transfer-error"] {
            let control = cx.debug_bounds(id).unwrap();
            assert!(panel.contains(&control.origin) && panel.contains(&control.bottom_right()));
        }
    }

    #[gpui::test]
    fn click_controls(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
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
                .unwrap_or_else(|| panic!("control {id} absent"))
                .center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "moka");
        cx.update(|_, cx| assert!(desk.read(cx).cat.read(cx).is_petted()));
        click(cx, "destination");
        cx.update(|_, cx| assert!(desk.read(cx).panel == Some(Panel::Destination)));
        assert!(cx.debug_bounds("choose-destination").is_some());
        click(cx, "close");
        click(cx, "vpn");
        cx.update(|_, cx| assert!(desk.read(cx).panel == Some(Panel::Vpn)));
        click(cx, "close");
        click(cx, "magnet");
        cx.update(|window, cx| {
            let d = desk.read(cx);
            assert!(d.panel == Some(Panel::Add));
            d.link.clone().update(cx, |field, cx| {
                field.set_value(
                    "magnet:?xt=urn:btih:1966fc4eb9eea95a466dc4d1460ceb6d0e63b2bf&dn=Test",
                    window,
                    cx,
                )
            });
        });
        click(cx, "plus");
        cx.update(|_, cx| {
            assert_eq!(desk.read(cx).library.items.len(), 1);
            assert!(!desk.read(cx).online());
        });
        let (commands, _receiver) = std::sync::mpsc::channel();
        cx.update(|_, cx| {
            desk.update(cx, |d, cx| {
                d.engine = Some(Engine::mock(commands, mpsc::channel().1, true));
                let i = &mut d.library.items[0];
                i.progress(crate::protocol::Progress {
                    total: 3_607_322_611,
                    done: 950_322_611,
                    download: 500_000,
                    peers: vec![
                        crate::protocol::Peer {
                            address: "1.0.0.1:8000".parse().unwrap(),
                            received: 5011,
                            download: Some(24501),
                            upload: Some(512),
                        },
                        crate::protocol::Peer {
                            address: "10.0.0.1:6881".parse().unwrap(),
                            received: 0,
                            download: None,
                            upload: None,
                        },
                    ],
                    ..Default::default()
                });
                let saved = serde_json::to_string(i).unwrap();
                assert!(!saved.contains("1.0.0.1") && !saved.contains("peers"));
                d.refresh(None, cx);
            })
        });
        cx.run_until_parked();
        click(cx, "En pause");
        assert!(cx.debug_bounds("moka").is_some());
        click(cx, "empty-action");
        cx.update(|_, cx| assert!(desk.read(cx).filter == crate::Filter::All));
        click(cx, "filter");
        cx.update(|w, cx| {
            let query = desk.read(cx).query.clone();
            query.update(cx, |s, cx| s.set_value("introuvable", w, cx));
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("moka").is_some());
        click(cx, "empty-action");
        cx.update(|_, cx| assert!(!desk.read(cx).search));
        click(cx, "peers");
        cx.update(|_, cx| assert!(desk.read(cx).library.items[0].card.expanded));
        click(cx, "sort-Opérateur");
        cx.update(|_, cx| {
            assert!(desk.read(cx).library.items[0].card.order == crate::model::Order::Operator)
        });
        click(cx, "sort-Pays estimé");
        cx.update(|_, cx| {
            assert!(desk.read(cx).library.items[0].card.order == crate::model::Order::Country)
        });
        click(cx, "sort-Pays estimé");
        cx.update(|_, cx| assert!(desk.read(cx).library.items[0].card.reverse));
        click(cx, "peers");
        cx.update(|_, cx| assert!(!desk.read(cx).library.items[0].card.expanded));
        click(cx, "pause");
        cx.update(|_, cx| assert!(desk.read(cx).library.items[0].paused));
        click(cx, "play");
        cx.update(|_, cx| assert!(!desk.read(cx).library.items[0].paused));
        click(cx, "bin");
        cx.update(|_, cx| assert!(desk.read(cx).panel == Some(Panel::Removal)));
        click(cx, "confirm-remove");
        cx.update(|_, cx| assert!(desk.read(cx).library.items.is_empty()));
    }
    #[gpui::test]
    fn remember_login_in_vpn_dialog(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let profile = home.path().join("test.ovpn");
        std::fs::write(
            &profile,
            "remote 192.0.2.1 1194 udp\nauth-user-pass\n<ca>\nfixture\n</ca>\n",
        )
        .unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Desk::new(store, library, window, cx));
            handle = Some(view.clone());
            Root::new(view, window, cx)
        });
        let desk = handle.unwrap();
        cx.update(|window, cx| {
            desk.update(cx, |d, cx| {
                d.files(std::slice::from_ref(&profile), window, cx);
                let login = d.login.as_ref().unwrap();
                login
                    .user
                    .update(cx, |field, cx| field.set_value("demo", window, cx));
                login
                    .pass
                    .update(cx, |field, cx| field.set_value("test-secret", window, cx));
            });
        });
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
        click(cx, "save-login");
        click(cx, "close");
        click(cx, "vpn");
        cx.update(|_, cx| {
            let d = desk.read(cx);
            let form = d.login.as_ref().unwrap();
            assert!(form.saved && !form.edited);
            assert_eq!(form.user.read(cx).value().as_ref(), "demo");
            assert_eq!(form.pass.read(cx).value().as_ref(), "test-secret");
            assert!(d.engine.is_none());
            assert!(
                !serde_json::to_string(&d.library)
                    .unwrap()
                    .contains("test-secret")
            );
        });
        click(cx, "clear-login");
        cx.update(|window, cx| {
            desk.update(cx, |d, cx| {
                let form = d.login.as_ref().unwrap();
                assert!(
                    form.user.read(cx).value().is_empty() && form.pass.read(cx).value().is_empty()
                );
                assert!(
                    d.folder
                        .credentials(d.profile.as_ref().unwrap())
                        .unwrap()
                        .is_none()
                );
                form.user
                    .update(cx, |field, cx| field.set_value("demo", window, cx));
                form.pass
                    .update(cx, |field, cx| field.set_value("second", window, cx));
                d.submit_login(cx).unwrap();
                d.act(Act::Forget, window, cx);
                assert!(d.profile.is_none() && d.login.is_none());
                d.files(&[profile], window, cx);
                assert!(!d.login.as_ref().unwrap().saved);
            })
        });
    }

    #[gpui::test]
    fn peers_scroll_independently(cx: &mut TestAppContext) {
        use gpui::{ScrollDelta, ScrollWheelEvent, point, px};
        let home = tempfile::tempdir().unwrap();
        let (store, mut library) = Store::open(home.path()).unwrap();
        for n in 0..15 {
            let mut item =
                crate::Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}&dn=Scroll", n + 1))
                    .unwrap();
            item.paused = n > 0;
            library.items.push(item);
        }
        let item = &mut library.items[0];
        item.progress(crate::protocol::Progress {
            peers: (1..=12)
                .map(|n| crate::protocol::Peer {
                    address: format!("1.0.0.{n}:8000").parse().unwrap(),
                    received: 10,
                    download: Some(5),
                    upload: None,
                })
                .collect(),
            ..Default::default()
        });
        item.card.expanded = true;
        cx.update(gpui_component::init);
        let mut desk = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, window, cx);
                d.engine = Some(Engine::mock(
                    std::sync::mpsc::channel().0,
                    mpsc::channel().1,
                    true,
                ));
                d
            });
            desk = Some(view.clone());
            Root::new(view, window, cx)
        });
        let desk = desk.unwrap();
        cx.run_until_parked();
        let wheel = |cx: &mut VisualTestContext, position, dy| {
            cx.simulate_mouse_move(position, None, Modifiers::default());
            cx.simulate_event(ScrollWheelEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            });
            cx.run_until_parked();
        };
        let table = cx.debug_bounds("connections").unwrap();
        let first =
            |cx: &mut VisualTestContext| cx.debug_bounds("connection-1.0.0.1:8000").unwrap().top();
        let start = first(cx);
        wheel(cx, table.center(), -42.);
        assert!(first(cx) < start);
        assert_eq!(cx.debug_bounds("connections").unwrap(), table);
        for dy in [-800., -80., 900., 80.] {
            wheel(cx, table.center(), dy);
            assert_eq!(cx.debug_bounds("connections").unwrap(), table);
        }
        assert_eq!(first(cx), start);
        // A gesture started on the card must keep moving the library even
        // when the rows slide under the pointer. A new gesture there is local.
        let outside = cx.debug_bounds("sort-Opérateur").unwrap().center();
        wheel(cx, outside, -44.);
        let shifted = cx.debug_bounds("connections").unwrap();
        assert_eq!(shifted.top(), table.top() - px(44.));
        assert!(shifted.contains(&outside));
        wheel(cx, outside, -12.);
        let shifted = cx.debug_bounds("connections").unwrap();
        assert_eq!(shifted.top(), table.top() - px(56.));
        assert_eq!(first(cx), shifted.top());
        cx.simulate_event(ScrollWheelEvent {
            position: outside,
            touch_phase: gpui::TouchPhase::Started,
            delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("connections").unwrap(), shifted);
        assert_eq!(first(cx), shifted.top() - px(20.));

        for id in ["peer-countries", "peers", "moka"] {
            let at = cx.debug_bounds(id).unwrap().center();
            let top = cx.debug_bounds("connections").unwrap().top();
            wheel(cx, at, -8.);
            assert_eq!(
                cx.debug_bounds("connections").unwrap().top(),
                top - px(8.),
                "{id}"
            );
        }

        // If peers leave, all short tables must allow scrolling the library.
        for count in [4, 1] {
            cx.update(|_, cx| {
                desk.update(cx, |d, cx| {
                    let item = &mut d.library.items[0];
                    item.live.as_mut().unwrap().peers.truncate(count);
                    cx.notify();
                });
            });
            cx.run_until_parked();
            let short = cx.debug_bounds("connections").unwrap();
            let at = short.center();
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.simulate_event(ScrollWheelEvent {
                position: at,
                delta: ScrollDelta::Lines(point(0., -1.)),
                ..Default::default()
            });
            cx.run_until_parked();
            assert!(cx.debug_bounds("connections").unwrap().top() < short.top());
            assert_eq!(first(cx), cx.debug_bounds("connections").unwrap().top());
        }

        // The global scrollbar is reachable alongside even an expanded card.
        let bar = cx.debug_bounds("library-scrollbar").unwrap();
        let before = cx.update(|_, cx| desk.read(cx).library_scroll.offset().y);
        let near_bottom = point(bar.center().x, bar.bottom() - px(6.));
        cx.simulate_mouse_move(near_bottom, None, Modifiers::default());
        cx.simulate_click(near_bottom, Modifiers::default());
        cx.run_until_parked();
        cx.update(|_, cx| assert!(desk.read(cx).library_scroll.offset().y < before));
    }
}
