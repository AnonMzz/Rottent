use super::*;
use crate::protocol::{CloudObject, CloudReply, Progress};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const FILE: &str = "s3.json";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Cloud,
    Both,
    Local,
}

// Only non-secret routing information goes into library.json. A transfer can
// never silently fall back to disk or another bucket on restart.
#[derive(Serialize, Deserialize)]
pub struct Target {
    endpoint: String,
    pub bucket: String,
    pub encrypted: bool,
    pub prefix: String,
    pub completed: usize,
    #[serde(default)]
    pub local: bool,
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    access: Zeroizing<String>,
    secret: Zeroizing<String>,
    password: Zeroizing<String>,
    pub encrypt: bool,
}

impl Config {
    fn validate(&self) -> Result<()> {
        let url = url::Url::parse(&self.endpoint).context("Adresse S3 incorrecte.")?;
        ensure!(
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none(),
            "Indique une adresse HTTPS sans chemin ni identifiants."
        );
        ensure!(
            (3..=63).contains(&self.bucket.len())
                && self.bucket.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'.' | b'-')),
            "Vérifie le nom du bucket."
        );
        ensure!(
            !self.region.is_empty()
                && self
                    .region
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Indique la région (auto pour R2)."
        );
        ensure!(
            !self.access.is_empty() && !self.secret.is_empty(),
            "Indique les deux clés d’accès S3."
        );
        ensure!(
            !self.encrypt || !self.password.trim().is_empty(),
            "Choisis une clé de chiffrement AES."
        );
        ensure!(
            serde_json::to_vec_pretty(self)?.len() <= 32 * 1024,
            "Configuration trop volumineuse."
        );
        Ok(())
    }

    fn task(&self, action: &str) -> Value {
        // List needs the password to recover authenticated display paths.
        let mut cfg = self.clone();
        if action == "delete" || (action == "put" && !cfg.encrypt) {
            cfg.password = Zeroizing::default();
        }
        json!({"config":cfg,"action":action})
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Open,
    Browse(usize),
    Edit,
    Back,
    Save,
    Unlink,
    ToggleEncrypt,
    Security(bool),
    Provider(bool),
    Refresh,
    More,
    Get(usize),
    Delete(usize),
    Cancel,
    Confirm,
}

pub struct Form {
    pub endpoint: Entity<InputState>,
    pub bucket: Entity<InputState>,
    pub region: Entity<InputState>,
    pub access: Entity<InputState>,
    pub secret: Entity<InputState>,
    pub password: Entity<InputState>,
    pub encrypt: bool,
    pub security: bool,
    pub r2: bool,
}

impl Form {
    fn new(cfg: Option<&Config>, window: &mut Window, cx: &mut Context<Desk>) -> Self {
        let initial = Config {
            region: "auto".into(),
            ..Default::default()
        };
        let cfg = cfg.unwrap_or(&initial);
        let mut field = |hint: &'static str, value: &str, mask: bool| {
            let f = cx.new(|cx| InputState::new(window, cx).placeholder(hint).masked(mask));
            f.update(cx, |s, cx| s.set_value(value.to_owned(), window, cx));
            f
        };
        Self {
            endpoint: field(
                "Identifiant du compte ou adresse HTTPS",
                &cfg.endpoint,
                false,
            ),
            bucket: field("mon-bucket", &cfg.bucket, false),
            region: field("auto", &cfg.region, false),
            access: field("Access Key ID", &cfg.access, true),
            secret: field("Secret Access Key", &cfg.secret, true),
            password: field(
                "Choisis une phrase secrète longue et unique",
                &cfg.password,
                true,
            ),
            encrypt: cfg.encrypt,
            security: false,
            r2: cfg.endpoint.is_empty() || cfg.endpoint.ends_with(".r2.cloudflarestorage.com"),
        }
    }

    fn read(&self, cx: &App, validate_key: bool) -> Result<Config> {
        let value = |f: &Entity<InputState>| f.read(cx).value().trim().to_owned();
        let mut endpoint = value(&self.endpoint).trim_end_matches('/').to_owned();
        if self.r2 && endpoint.len() == 32 && endpoint.bytes().all(|b| b.is_ascii_hexdigit()) {
            endpoint = format!("https://{endpoint}.r2.cloudflarestorage.com");
        }
        if self.r2 {
            ensure!(
                endpoint.ends_with(".r2.cloudflarestorage.com"),
                "Indique l’identifiant du compte Cloudflare ou son URL R2."
            );
        }
        let cfg = Config {
            endpoint,
            bucket: value(&self.bucket),
            region: if self.r2 {
                "auto".into()
            } else {
                value(&self.region)
            },
            access: Zeroizing::new(value(&self.access)),
            secret: Zeroizing::new(value(&self.secret)),
            password: Zeroizing::new(self.password.read(cx).value().to_string()),
            encrypt: self.encrypt && validate_key,
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

enum Operation {
    List(bool),
    Get(String, tempfile::TempDir),
    Delete(String),
}
struct Upload {
    request: u64,
    id: String,
    stopping: bool,
}
pub struct Drive {
    pub visible: bool,
    pub config: Option<Config>,
    pub form: Option<Form>,
    pub prefix: Entity<InputState>,
    pub objects: Vec<CloudObject>,
    pub more: bool,
    pub status: String,
    pub confirm: Option<String>,
    pub unlink: bool,
    pub loaded: bool,
    pub scroll: ScrollHandle,
    pub failed_load: bool,
    pub filter: String,
    pending: Option<(u64, Operation)>,
    upload: Option<Upload>,
    next: u64,
}

impl Drive {
    pub fn new(folder: &Store, window: &mut Window, cx: &mut Context<Desk>) -> Self {
        let loaded = folder
            .read_private::<Config>(FILE, 32 * 1024)
            .and_then(|cfg| {
                if let Some(c) = &cfg {
                    c.validate()?;
                }
                Ok(cfg)
            });
        let prefix =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filtrer les fichiers affichés…"));
        cx.subscribe(&prefix, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            visible: false,
            failed_load: loaded.is_err(),
            config: loaded.unwrap_or_default(),
            form: None,
            objects: vec![],
            more: false,
            confirm: None,
            unlink: false,
            status: String::new(),
            filter: String::new(),
            prefix,
            loaded: false,
            scroll: ScrollHandle::new(),
            pending: None,
            upload: None,
            next: 0,
        }
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn uploading(&self, id: &str) -> bool {
        self.upload
            .as_ref()
            .is_some_and(|a| !a.stopping && a.id == id)
    }
    pub fn disconnect(&mut self) {
        self.pending = None;
        self.upload = None;
        self.status.clear();
        self.confirm = None;
    }
    pub fn hide(&mut self) {
        self.visible = false;
        self.form = None;
        self.confirm = None;
        self.unlink = false;
    }
    pub fn target(&self, mode: Placement) -> Option<Target> {
        self.config
            .as_ref()
            .filter(|_| mode != Placement::Local)
            .map(|c| Target {
                endpoint: c.endpoint.clone(),
                bucket: c.bucket.clone(),
                encrypted: c.encrypt,
                prefix: format!("Rottent/{}/", uuid::Uuid::new_v4().simple()),
                completed: 0,
                local: mode == Placement::Both,
            })
    }
}

impl Desk {
    fn send_cloud(&mut self, task: Value) -> Result<u64> {
        let e = self
            .engine
            .as_ref()
            .filter(|e| e.ready)
            .context("Connecte le VPN pour accéder au bucket.")?;
        self.drive.next += 1;
        let request = self.drive.next;
        e.commands
            .send(Command::Cloud { request, task })
            .map_err(|_| anyhow::anyhow!("Session S3 indisponible."))?;
        Ok(request)
    }

    fn begin_upload(&mut self, i: usize) -> Result<()> {
        let item = &self.library.items[i];
        let target = item.cloud.as_ref().unwrap();
        let mut config = self
            .drive
            .config
            .clone()
            .context("Relie le bucket d’origine pour reprendre.")?;
        ensure!(
            target.endpoint == config.endpoint && target.bucket == config.bucket,
            "Ce torrent utilise un autre bucket."
        );
        config.encrypt = target.encrypted;
        config.validate()?;
        let mut task = config.task("put");
        task["id"] = json!(item.id);
        task["prefix"] = json!(target.prefix);
        task["source"] = json!(item.source);
        task["completed"] = json!(target.completed);
        if target.local {
            let (folder, volume) = self.folder.allocate(&mut self.library, i)?;
            task["mirror"] = json!(folder);
            task["multi"] = json!(volume.is_some());
            task["volume"] = json!(volume.unwrap_or(0));
        }
        // Persist the unique prefix before allowing any writes.
        self.folder.save(&self.library)?;
        let request = self.send_cloud(task)?;
        self.drive.upload = Some(Upload {
            request,
            id: self.library.items[i].id.clone(),
            stopping: false,
        });
        Ok(())
    }

    pub fn pump_cloud(&mut self) {
        if !self.online() || self.drive.upload.is_some() {
            return;
        }
        while let Some(i) = self
            .library
            .items
            .iter()
            .rposition(|i| i.cloud.is_some() && i.active())
        {
            match self.begin_upload(i) {
                Ok(_) => break,
                Err(e) => {
                    self.library.items[i].failed = true;
                    self.library.items[i].paused = true;
                    self.message = Some(e.to_string());
                    self.save();
                }
            }
        }
    }

    pub fn stop_transfer(&mut self, id: String, cloud: bool) {
        if let Some(engine) = self.engine.as_ref().filter(|e| e.ready) {
            if cloud {
                if let Some(a) = self.drive.upload.as_mut().filter(|a| a.id == id) {
                    a.stopping = true;
                    let _ = engine
                        .commands
                        .send(Command::CancelCloud { request: a.request });
                }
            } else {
                let _ = engine.commands.send(Command::Stop { id });
            }
        }
    }

    fn manage(&mut self, op: Operation) -> Result<()> {
        ensure!(!self.drive.busy(), "Une opération S3 est déjà en cours.");
        let config = self
            .drive
            .config
            .as_ref()
            .context("Configure d’abord un bucket.")?;
        let (task, status) = match &op {
            Operation::List(more) => {
                let mut task = config.task("list");
                task["prefix"] = json!(self.drive.filter);
                if *more {
                    task["after"] =
                        json!(self.drive.objects.last().context("Page indisponible.")?.key)
                }
                (task, "Lecture du bucket…")
            }
            Operation::Get(key, dir) => {
                let mut task = config.task("get");
                task["key"] = json!(key);
                task["output"] = json!(dir.path().file_name().unwrap().to_string_lossy());
                task["multi"] = json!(self.folder.multiple_volumes());
                (task, "Téléchargement en cours…")
            }
            Operation::Delete(key) => {
                let mut task = config.task("delete");
                task["key"] = json!(key);
                (task, "Suppression en cours…")
            }
        };
        let request = self.send_cloud(task)?;
        self.drive.confirm = None;
        self.drive.status = status.into();
        self.drive.pending = Some((request, op));
        Ok(())
    }

    pub fn refresh_drive(&mut self) {
        if self.online()
            && self.drive.visible
            && self.drive.form.is_none()
            && self.drive.config.is_some()
            && !self.drive.busy()
            && self.drive.confirm.is_none()
            && let Err(e) = self.manage(Operation::List(false))
        {
            self.message = Some(e.to_string());
        }
    }

    pub fn show_drive(&mut self, filter: String, window: &mut Window, cx: &mut Context<Self>) {
        self.catalog.visible = false;
        self.catalog.cancel();
        self.drive.visible = true;
        self.drive.unlink = false;
        self.drive.confirm = None;
        self.transition += 1;
        self.focus.focus(window);
        if self.drive.config.is_none() {
            if self.drive.failed_load {
                self.message = Some(
                    "s3.json illisible. Vérifie son contenu et ses permissions avant de l’écraser."
                        .into(),
                );
            }
            self.drive.form = Some(Form::new(None, window, cx));
        } else if !self.drive.busy() {
            self.drive.form = None;
            self.drive.filter = filter;
            self.drive
                .prefix
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.drive.objects.clear();
            self.drive.loaded = false;
            self.drive.more = false;
            self.drive.status.clear();
            self.refresh_drive();
        }
    }

    pub fn cloud_action(
        &mut self,
        a: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match a {
            Action::Browse(i) => {
                if let Some(t) = self.library.items.get(i).and_then(|i| i.cloud.as_ref()) {
                    ensure!(
                        self.drive
                            .config
                            .as_ref()
                            .is_some_and(|c| c.bucket == t.bucket && c.endpoint == t.endpoint),
                        "Relie le bucket d’origine pour afficher ce transfert."
                    );
                    self.show_drive(t.prefix.clone(), window, cx);
                }
            }
            Action::Open => self.show_drive(String::new(), window, cx),
            Action::Back => {
                if self.drive.form.is_some() && self.drive.config.is_some() {
                    self.drive.form = None;
                    self.drive.unlink = false;
                    self.refresh_drive();
                } else {
                    self.drive.hide();
                }
                self.transition += 1;
                self.focus.focus(window);
            }
            Action::Edit => {
                ensure!(!self.drive.busy(), "Termine l’opération S3 en cours.");
                self.drive.confirm = None;
                self.drive.form = Some(Form::new(self.drive.config.as_ref(), window, cx));
            }
            Action::ToggleEncrypt => {
                if let Some(form) = &mut self.drive.form {
                    form.encrypt = !form.encrypt
                }
            }
            Action::Security(step) => {
                if let Some(f) = &mut self.drive.form {
                    if step {
                        f.read(cx, false)?;
                    }
                    f.security = step;
                    self.drive.unlink = false;
                    self.focus.focus(window);
                }
            }
            Action::Provider(r2) => {
                if let Some(f) = &mut self.drive.form {
                    f.r2 = r2;
                }
            }
            Action::Save => {
                let cfg = self
                    .drive
                    .form
                    .as_ref()
                    .context("Rouvre les réglages S3.")?
                    .read(cx, true)?;
                for t in self
                    .library
                    .items
                    .iter()
                    .filter(|i| !i.finished)
                    .filter_map(|i| i.cloud.as_ref())
                {
                    ensure!(
                        t.endpoint == cfg.endpoint && t.bucket == cfg.bucket,
                        "Termine ou retire les transferts S3 avant de changer de bucket."
                    );
                    if t.encrypted {
                        ensure!(
                            !cfg.password.is_empty()
                                && self
                                    .drive
                                    .config
                                    .as_ref()
                                    .is_none_or(|old| old.password == cfg.password),
                            "Termine ou retire les transferts chiffrés avant de changer de clé AES."
                        );
                    }
                }
                self.folder.write_private(FILE, &cfg)?;
                self.drive.config = Some(cfg);
                self.drive.failed_load = false;
                self.show_drive(String::new(), window, cx);
            }
            Action::Unlink => {
                ensure!(
                    !self
                        .library
                        .items
                        .iter()
                        .any(|i| i.cloud.is_some() && !i.finished),
                    "Termine ou retire les transferts S3 avant de dissocier le compte."
                );
                self.drive.unlink = true;
            }
            Action::Refresh => {
                ensure!(!self.drive.busy(), "Opération en cours.");
                self.drive.objects.clear();
                self.drive.loaded = false;
                self.drive.more = false;
                self.manage(Operation::List(false))?;
            }
            Action::More => self.manage(Operation::List(true))?,
            Action::Get(i) | Action::Delete(i) => {
                ensure!(
                    self.online() && !self.drive.busy(),
                    "Connecte le VPN et attends la fin de l’opération."
                );
                let key = self
                    .drive
                    .objects
                    .get(i)
                    .context("Actualise la liste.")?
                    .key
                    .clone();
                if matches!(a, Action::Get(_)) {
                    let dir = self.folder.restore_dir()?;
                    self.manage(Operation::Get(key, dir))?;
                } else {
                    ensure!(
                        !self
                            .library
                            .items
                            .iter()
                            .filter(|i| !i.finished)
                            .filter_map(|i| i.cloud.as_ref())
                            .any(|t| key.starts_with(&t.prefix)),
                        "Termine ou retire ce transfert avant de supprimer ses fichiers."
                    );
                    self.drive.confirm = Some(key);
                }
            }
            Action::Confirm => {
                if self.drive.unlink {
                    self.folder.remove_private(FILE)?;
                    self.drive = Drive::new(&self.folder, window, cx);
                } else if let Some(key) = self.drive.confirm.take() {
                    self.manage(Operation::Delete(key))?;
                }
            }
            Action::Cancel => {
                self.drive.confirm = None;
                self.drive.unlink = false;
                if let Some((request, _)) = &self.drive.pending
                    && let Some(e) = &self.engine
                {
                    let _ = e.commands.send(Command::CancelCloud { request: *request });
                    self.drive.status = "Annulation…".into();
                }
            }
        }
        Ok(())
    }

    pub fn cloud_event(&mut self, request: u64, reply: CloudReply) -> Option<Mood> {
        if let Some(a) = self.drive.upload.as_ref().filter(|a| a.request == request) {
            let upload_id = a.id.clone();
            let mut mood = None;
            if !a.stopping
                && let Some(item) = self
                    .library
                    .items
                    .iter_mut()
                    .find(|i| i.id == a.id && i.active())
            {
                if let Some(err) = reply.error {
                    item.paused = true;
                    item.failed = true;
                    item.idle();
                    self.message = Some(err);
                    mood = Some(Mood::Alarm);
                } else if reply.finished {
                    item.done = item.total;
                    item.finished = true;
                    item.idle();
                    mood = Some(Mood::Joy);
                } else {
                    let target = item.cloud.as_mut().unwrap();
                    let checkpoint = reply.completed > target.completed;
                    target.completed = reply.completed;
                    item.progress(Progress {
                        id: item.id.clone(),
                        name: reply.name,
                        total: reply.total,
                        done: reply.done,
                        ..Default::default()
                    });
                    if checkpoint {
                        self.save()
                    }
                }
            }
            if reply.finished {
                if let Some(i) = self.library.items.iter().position(|i| {
                    i.id == upload_id && i.finished && i.cloud.as_ref().is_some_and(|t| t.local)
                }) && let Err(e) = self.folder.finish(&mut self.library, i)
                {
                    self.message = Some(e.to_string())
                }
                self.drive.upload = None;
                self.save();
                self.pump_cloud();
                self.refresh_drive();
            }
            return mood;
        }
        if self.drive.pending.as_ref().map(|p| p.0) != Some(request) {
            return None;
        }
        if !reply.finished {
            self.drive.status = format!(
                "Réception · {} sur {}",
                ui::bytes(reply.done),
                ui::bytes(reply.total)
            );
            return None;
        }
        let (_, op) = self.drive.pending.take().unwrap();
        self.drive.status.clear();
        if let Some(err) = reply.error {
            self.message = Some(err);
            return Some(Mood::Alarm);
        }
        match op {
            Operation::List(more) => {
                if !more {
                    self.drive.objects.clear();
                    self.drive.scroll = ScrollHandle::new();
                }
                self.drive.objects.extend(reply.objects);
                self.drive.more = reply.more;
                self.drive.loaded = true;
            }
            Operation::Get(key, dir) => match self
                .folder
                .finish_restore(dir, reply.name.as_deref().unwrap_or(&key))
            {
                Ok(path) => self.drive.status = format!("Enregistré dans {}", path.display()),
                Err(_) => {
                    self.message = Some("Impossible de ranger le fichier dans « Terminés ».".into())
                }
            },
            Operation::Delete(key) => {
                self.drive.objects.retain(|o| o.key != key);
                self.drive.status = "Objet supprimé du bucket.".into();
                if self.drive.objects.is_empty() {
                    self.refresh_drive()
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Act, Action, CloudObject, CloudReply, Command, Config, Desk, Engine, FILE, Item, Placement,
        Root, Store,
    };
    use gpui::{Modifiers, TestAppContext, VisualTestContext, prelude::*};
    use std::sync::mpsc;

    #[gpui::test]
    fn cloud_routing_queue_and_restore(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| Desk::new(store, library, w, cx));
            handle = Some(view.clone());
            Root::new(view, w, cx)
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
        click(cx, "s3");
        click(cx, "provider-s3");
        cx.update(|w, cx| {
            let f = desk.read(cx).drive.form.as_ref().unwrap();
            for (field, value) in [
                (f.endpoint.clone(), "https://demo.example.test"),
                (f.bucket.clone(), "fixture"),
                (f.access.clone(), "test-id"),
                (f.secret.clone(), "secret-only"),
                (f.password.clone(), "pass-only"),
            ] {
                field.update(cx, |field, cx| field.set_value(value, w, cx));
            }
        });
        click(cx, "security-next");
        click(cx, "s3-aes");
        click(cx, "s3-save");
        cx.update(|w, cx| {
            desk.update(cx, |d, cx| {
                assert!(d.drive.config.is_some(), "{:?}", d.message);
                let cfg = d
                    .folder
                    .read_private::<Config>(FILE, 32768)
                    .unwrap()
                    .unwrap();
                assert_eq!(&*cfg.password, "pass-only");
                assert!(cfg.encrypt);
                let (commands, rx) = mpsc::channel();
                let (_tx, events) = mpsc::channel();
                d.folder.prepare_session(&d.library).unwrap();
                d.engine = Some(Engine {
                    commands,
                    events,
                    ready: true,
                });
                for id in 1..=2 {
                    d.insert(Item::from_magnet(&format!("magnet:?xt=urn:btih:{id:040x}")).unwrap())
                        .unwrap();
                }
                assert!(d.library.items.is_empty() && rx.try_recv().is_err());
                d.act(Act::Place(Placement::Cloud), w, cx);
                let Command::Cloud { request, task } = rx.try_recv().unwrap() else {
                    panic!("wrote to disk")
                };
                assert_eq!(task["action"], "put");
                assert_eq!(task["config"]["password"], "pass-only");
                assert!(rx.try_recv().is_err());
                assert_eq!(std::fs::read_dir(&d.folder.downloads).unwrap().count(), 0);
                let library = serde_json::to_string(&d.library).unwrap();
                assert!(!library.contains("secret-only") && !library.contains("pass-only"));
                assert!(d.folder.start(&mut d.library, 1).is_err());
                d.cloud_event(
                    request,
                    CloudReply {
                        done: 10,
                        total: 20,
                        completed: 1,
                        ..Default::default()
                    },
                );
                d.act(Act::Toggle(1), w, cx);
                assert!(matches!(rx.try_recv(), Ok(Command::CancelCloud { .. })));
                let finished = || CloudReply {
                    finished: true,
                    ..Default::default()
                };
                d.cloud_event(request, finished());
                let Command::Cloud {
                    request: second, ..
                } = rx.try_recv().unwrap()
                else {
                    panic!()
                };
                d.cloud_event(second, finished());
                assert!(d.library.items[0].finished);
                d.act(Act::Toggle(1), w, cx);
                let Command::Cloud {
                    request: third,
                    task: resume,
                } = rx.try_recv().unwrap()
                else {
                    panic!()
                };
                assert_eq!(resume["completed"], 1);
                assert_eq!(resume["prefix"], task["prefix"]);
                d.cloud_event(third, finished());
                assert_eq!(std::fs::read_dir(&d.folder.downloads).unwrap().count(), 0);
                let add = |id| {
                    Item::from_magnet(&format!("magnet:?xt=urn:btih:{id:040x}&dn=Sample")).unwrap()
                };
                d.insert(add(3)).unwrap();
                d.act(Act::Close, w, cx);
                assert!(d.awaiting.is_empty() && d.library.items.len() == 2);
                d.insert(add(3)).unwrap();
                d.act(Act::Place(Placement::Both), w, cx);
                let Command::Cloud {
                    request: both,
                    task,
                } = rx.try_recv().unwrap()
                else {
                    panic!()
                };
                assert_eq!(task["mirror"], "Sample");
                std::fs::write(d.folder.downloads.join("Sample/sample.bin"), "ok").unwrap();
                d.cloud_event(both, finished());
                assert!(d.folder.root.join("Terminés/Sample/sample.bin").is_file());
                d.insert(add(4)).unwrap();
                d.act(Act::Place(Placement::Local), w, cx);
                assert!(matches!(rx.try_recv(), Ok(Command::Start { .. })));
                assert!(d.library.items[0].cloud.is_none());
                d.act(Act::Cloud(Action::Open), w, cx);
                let Command::Cloud {
                    request: list,
                    task,
                } = rx.try_recv().unwrap()
                else {
                    panic!()
                };
                assert_eq!(task["config"]["password"], "pass-only");
                d.cloud_event(
                    list,
                    CloudReply {
                        objects: vec![CloudObject {
                            key: "Rottent/unique/00000001.rottent-aes".into(),
                            name: Some("../dir/movie.mp4".into()),
                            size: 50,
                        }],
                        ..finished()
                    },
                );
                d.act(Act::Cloud(Action::Delete(0)), w, cx);
                assert!(rx.try_recv().is_err());
                d.act(Act::Cloud(Action::Cancel), w, cx);
                d.act(Act::Cloud(Action::Get(0)), w, cx);
                let Command::Cloud { request: get, task } = rx.try_recv().unwrap() else {
                    panic!()
                };
                let output = d
                    .folder
                    .downloads
                    .join(task["output"].as_str().unwrap())
                    .join("data");
                std::fs::write(&output, "test").unwrap();
                d.cloud_event(
                    get,
                    CloudReply {
                        name: Some("../dir/movie.mp4".into()),
                        ..finished()
                    },
                );
                assert_eq!(
                    std::fs::read(d.folder.root.join("Terminés/movie/movie.mp4")).unwrap(),
                    b"test"
                );
                assert!(!output.exists());
                d.act(Act::Cloud(Action::Delete(0)), w, cx);
                d.act(Act::Cloud(Action::Confirm), w, cx);
                assert!(
                    matches!(rx.try_recv(),Ok(Command::Cloud{task,..}) if task["action"]=="delete")
                );
            })
        });
    }
}
