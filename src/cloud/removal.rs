use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Choose,
    Release,
    StopUpload(u64),
    Purge(u64),
    Disk,
}

pub struct Removal {
    pub id: String,
    pub local: bool,
    pub remote: bool,
    pub remote_removed: bool,
    phase: Phase,
}

impl Removal {
    pub fn status(&self) -> Option<&'static str> {
        match self.phase {
            Phase::Choose => None,
            Phase::Release | Phase::StopUpload(_) => Some("Arrêt du transfert…"),
            Phase::Purge(_) => Some("Suppression sur S3…"),
            Phase::Disk => Some("Suppression sur le disque…"),
        }
    }
}

impl Desk {
    pub fn choose_removal(&mut self, i: usize) {
        if let Some(item) = self.library.items.get(i) {
            self.removal = Some(Removal {
                id: item.id.clone(),
                local: false,
                remote: false,
                remote_removed: false,
                phase: Phase::Choose,
            });
            self.panel = Some(Panel::Removal);
            self.transition += 1;
        }
    }

    fn removal_index(&self) -> Result<usize> {
        let selection = self.removal.as_ref().context("Sélection indisponible.")?;
        self.library
            .items
            .iter()
            .position(|i| i.id == selection.id)
            .context("Ce transfert a déjà été retiré.")
    }

    fn original_bucket(&self, index: usize) -> Result<&Config> {
        let t = self.library.items[index]
            .cloud
            .as_ref()
            .context("Ce transfert n’utilise pas S3.")?;
        let cfg = self
            .drive
            .config
            .as_ref()
            .filter(|c| c.bucket == t.bucket && c.endpoint == t.endpoint)
            .context("Relie le bucket d’origine pour supprimer cette copie.")?;
        ensure!(self.online(), "Connecte le VPN pour supprimer la copie S3.");
        ensure!(!self.drive.busy(), "Attends la fin de l’opération S3.");
        ensure!(
            !self
                .library
                .items
                .iter()
                .enumerate()
                .any(|(i, item)| i != index
                    && item
                        .cloud
                        .as_ref()
                        .is_some_and(|other| other.prefix == t.prefix)),
            "Ce dossier S3 est partagé entre plusieurs transferts."
        );
        Ok(cfg)
    }

    fn purge_task(&self, index: usize) -> Result<Value> {
        let cfg = self.original_bucket(index)?;
        let item = &self.library.items[index];
        let t = item.cloud.as_ref().unwrap();
        let mut task = cfg.task("purge");
        task["config"]["encrypt"] = json!(t.encrypted);
        task["prefix"] = json!(t.prefix);
        task["completed"] = json!(t.completed);
        if let Some(saved) = &t.resume {
            task["resume"] = json!({"id":saved.id});
        }
        let mut files = item.removal_files()?;
        // Encrypted keys are numbered. Never send decrypted file names or
        // the AES key to delete these objects, including pre-manifest jobs.
        if t.encrypted {
            let count = if files.is_empty() {
                t.completed.saturating_add(usize::from(!item.finished))
            } else {
                files.len()
            };
            ensure!(count <= 1_000_000, "Nombre de fichiers S3 invalide.");
            files = vec![String::new(); count.min(t.completed.saturating_add(1))];
        }
        ensure!(
            !files.is_empty(),
            "Liste des fichiers indisponible. Vérifie les objets dans le gestionnaire S3."
        );
        files.truncate(t.completed.saturating_add(1));
        task["files"] = json!(files);
        Ok(task)
    }

    fn forget_removed(&mut self, i: usize) -> Result<()> {
        let item = self.library.items.remove(i);
        if let Err(e) = self.folder.save(&self.library) {
            self.library.items.insert(i, item);
            return Err(e);
        }
        if item.cloud.is_some() || item.card.running {
            self.stop_transfer(item.id, item.cloud.is_some());
        }
        self.removal = None;
        self.panel = None;
        self.pump_transfers();
        Ok(())
    }

    fn start_removal(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let i = self.removal_index()?;
        let r = self.removal.as_ref().unwrap();
        if !r.local && !r.remote {
            return self.forget_removed(i);
        }
        if r.remote {
            self.original_bucket(i)?;
        }
        let id = r.id.clone();
        let local = r.local;
        let item = &mut self.library.items[i];
        ensure!(
            !local || item.has_local_files(),
            "Aucune copie locale pour ce transfert."
        );
        let release = item.cloud.is_none() && !item.finished;
        let paused = item.paused;
        item.paused = true;
        if let Err(e) = self.folder.save(&self.library) {
            self.library.items[i].paused = paused;
            return Err(e);
        }
        self.library.items[i].idle();
        // Wait for the final receipt before reading completed / resume.
        if let Some(upload) = self.drive.uploads.iter_mut().find(|a| a.id == id) {
            let request = upload.request;
            if !upload.stopping {
                self.engine
                    .as_ref()
                    .context("Session indisponible.")?
                    .commands
                    .send(Command::CancelCloud { request })
                    .map_err(|_| anyhow::anyhow!("Session S3 indisponible."))?;
                upload.stopping = true;
            }
            self.removal.as_mut().unwrap().phase = Phase::StopUpload(request);
        } else if release && let Some(engine) = self.engine.as_ref().filter(|e| e.ready) {
            engine
                .commands
                .send(Command::Release { id })
                .map_err(|_| anyhow::anyhow!("Session indisponible."))?;
            self.removal.as_mut().unwrap().phase = Phase::Release;
        } else {
            self.delete_copies(cx)?;
        }
        Ok(())
    }

    fn delete_copies(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let index = self.removal_index()?;
        let r = self.removal.as_ref().unwrap();
        if r.remote {
            // Reject unavailable local destinations before deleting the S3 copy.
            if r.local {
                self.folder
                    .local_removal(&self.library, index)?
                    .validate()?;
            }
            let request = self.send_cloud(self.purge_task(index)?)?;
            self.removal.as_mut().unwrap().phase = Phase::Purge(request);
            return Ok(());
        }
        if !r.local {
            return self.forget_removed(index);
        }
        let plan = self.folder.local_removal(&self.library, index)?;
        self.removal.as_mut().unwrap().phase = Phase::Disk;
        let deletion = cx.background_spawn(async move { plan.run() });
        cx.spawn(async move |this, cx| {
            let result = deletion.await;
            let _ = this.update(cx, |d, cx| {
                let result = result
                    .and_then(|_| d.removal_index())
                    .and_then(|i| d.forget_removed(i));
                d.removal_result(result);
                d.refresh(None, cx);
            });
        })
        .detach();
        Ok(())
    }

    fn removal_result(&mut self, result: Result<()>) {
        if let Err(err) = result {
            if let Some(r) = &mut self.removal {
                r.phase = Phase::Choose;
            }
            let message = Failure::message(&err);
            self.message = Some(if self.removal.as_ref().is_some_and(|r| r.remote_removed) {
                format!("Copie S3 supprimée. {message}")
            } else {
                message
            });
        }
    }

    pub fn confirm_removal(&mut self, cx: &mut Context<Self>) {
        let result = self.start_removal(cx);
        self.removal_result(result);
    }

    pub fn released(&mut self, id: &str, cx: &mut Context<Self>) {
        if self
            .removal
            .as_ref()
            .is_some_and(|r| r.id == id && r.phase == Phase::Release)
        {
            let result = self.delete_copies(cx);
            self.removal_result(result);
        }
    }

    pub fn removal_cloud_event(
        &mut self,
        request: u64,
        reply: CloudReply,
        cx: &mut Context<Self>,
    ) -> Option<Mood> {
        let phase = self.removal.as_ref().map(|r| r.phase);
        if phase == Some(Phase::Purge(request)) {
            if reply.finished {
                let result = if let Some(message) = reply.error {
                    Err(anyhow::anyhow!(message))
                } else if reply.cancelled {
                    Err(anyhow::anyhow!("Suppression S3 interrompue."))
                } else {
                    self.drive.objects.clear();
                    self.drive.loaded = false;
                    let r = self.removal.as_mut().unwrap();
                    r.remote = false;
                    r.remote_removed = true;
                    self.delete_copies(cx)
                };
                self.removal_result(result);
            }
            return None;
        }
        let stopped = reply.finished && phase == Some(Phase::StopUpload(request));
        let mood = self.cloud_event(request, reply);
        if stopped {
            let result = self.delete_copies(cx);
            self.removal_result(result);
        }
        mood
    }

    pub fn interrupt_removal(&mut self) {
        if let Some(r) = &mut self.removal
            && matches!(
                r.phase,
                Phase::Release | Phase::StopUpload(_) | Phase::Purge(_)
            )
        {
            r.phase = Phase::Choose;
            self.message =
                Some("Connexion interrompue. Vérifie les copies avant de réessayer.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Act, CloudReply, Command, Desk, Engine, Event, Item, Multipart, Placement, Root, Store,
        json,
    };
    use gpui::{TestAppContext, prelude::*};
    use std::{fs, sync::mpsc};

    #[gpui::test]
    fn remove_choices_and_error_recovery(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        let (commands, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let mut handle = None;
        let (_, cx) = cx.add_window_view(|w, cx| {
            let view =
                cx.new(|cx| {
                    let mut d = Desk::new(store, library, w, cx);
                    d.engine = Some(Engine {
                        commands,
                        events,
                        ready: true,
                    });
                    d.drive.config=Some(serde_json::from_value(json!({
                    "endpoint":"https://demo.example.test","bucket":"fixture","region":"auto",
                    "access":"test","secret":"test","password":"secret","encrypt":true
                })).unwrap());
                    d
                });
            handle = Some(view.clone());
            Root::new(view, w, cx)
        });
        let desk = handle.unwrap();
        for (n, (local, remote)) in [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .enumerate()
        {
            let path = cx.update(|w, cx| {
                desk.update(cx, |d, cx| {
                    let mut item =
                        Item::from_magnet(&format!("magnet:?xt=urn:btih:{n:040x}")).unwrap();
                    item.name = format!("Season {n}");
                    item.cloud = d.drive.target(Placement::Both);
                    item.files = vec!["Series/episode.mkv".into()];
                    item.cloud.as_mut().unwrap().completed = 1;
                    d.library.items.push(item);
                    d.folder.allocate(&mut d.library, 0).unwrap();
                    d.library.items[0].finished = true;
                    d.folder.finish(&mut d.library, 0).unwrap();
                    let path = d
                        .folder
                        .open_path(Some(&d.library.items[0]))
                        .unwrap()
                        .join("episode.mkv");
                    fs::write(&path, "fixture").unwrap();
                    d.act(Act::Remove(0), w, cx);
                    d.act(Act::RemoveLocal, w, cx);
                    d.act(Act::Close, w, cx);
                    assert!(d.removal.is_none() && path.exists() && d.library.items.len() == 1);
                    d.act(Act::Remove(0), w, cx);
                    if local {
                        d.act(Act::RemoveLocal, w, cx);
                    }
                    if remote {
                        d.act(Act::RemoveRemote, w, cx);
                    }
                    d.act(Act::ConfirmRemoval, w, cx);
                    if remote {
                        for fail in [true, false] {
                            let Command::Cloud { request, task } = rx.try_recv().unwrap() else {
                                panic!()
                            };
                            assert_eq!(task["action"], "purge");
                            assert_eq!(task["files"], json!([""]));
                            assert_eq!(task["config"]["password"], "");
                            assert_eq!(
                                task["prefix"],
                                d.library.items[0].cloud.as_ref().unwrap().prefix
                            );
                            tx.send(Event::Cloud {
                                request,
                                reply: CloudReply {
                                    finished: true,
                                    error: fail.then(|| "Accès refusé".into()),
                                    ..Default::default()
                                },
                            })
                            .unwrap();
                            d.poll(cx);
                            if fail {
                                assert!(
                                    path.exists()
                                        && d.library.items.len() == 1
                                        && d.message.is_some()
                                );
                                d.act(Act::ConfirmRemoval, w, cx);
                            }
                        }
                    }
                    path
                })
            });
            cx.run_until_parked();
            cx.update(|_, cx| {
                let d = desk.read(cx);
                assert!(
                    d.library.items.is_empty() && d.panel.is_none(),
                    "{:?}",
                    d.message
                );
                assert_eq!(path.exists(), !local);
                assert!(rx.try_recv().is_err());
            });
        }
    }

    #[gpui::test]
    fn cloud_removal_waits_for_last_receipt_and_rejects_another_bucket(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let (store, library) = Store::open(home.path()).unwrap();
        cx.update(gpui_component::init);
        let (commands, rx) = mpsc::channel();
        let (_tx, events) = mpsc::channel();
        cx.add_window_view(|w, cx| {
            let view = cx.new(|cx| {
                let mut d = Desk::new(store, library, w, cx);
                d.engine = Some(Engine {
                    commands,
                    events,
                    ready: true,
                });
                d.drive.config = Some(
                    serde_json::from_value(json!({
                        "endpoint":"https://demo.example.test","bucket":"fixture","region":"auto",
                        "access":"test","secret":"test","password":"","encrypt":false
                    }))
                    .unwrap(),
                );
                d.insert(Item::from_magnet(&format!("magnet:?xt=urn:btih:{:040x}", 10)).unwrap())
                    .unwrap();
                d.place(Placement::Cloud);
                let Command::Cloud { request, .. } = rx.try_recv().unwrap() else {
                    panic!()
                };
                d.act(Act::Remove(0), w, cx);
                d.act(Act::RemoveRemote, w, cx);
                d.drive.config.as_mut().unwrap().bucket = "other".into();
                d.act(Act::ConfirmRemoval, w, cx);
                assert!(d.message.is_some() && rx.try_recv().is_err());
                d.drive.config.as_mut().unwrap().bucket = "fixture".into();
                d.act(Act::ConfirmRemoval, w, cx);
                assert!(matches!(rx.try_recv(),Ok(Command::CancelCloud{request:n}) if n==request));
                d.removal_cloud_event(
                    request,
                    CloudReply {
                        completed: 1,
                        files: vec!["a".into(), "b".into()],
                        resume: Some(Box::new(Multipart {
                            id: "last".into(),
                            ..Default::default()
                        })),
                        ..Default::default()
                    },
                    cx,
                );
                assert!(rx.try_recv().is_err());
                d.removal_cloud_event(
                    request,
                    CloudReply {
                        finished: true,
                        ..Default::default()
                    },
                    cx,
                );
                let Command::Cloud { task, .. } = rx.try_recv().unwrap() else {
                    panic!()
                };
                assert_eq!(task["completed"], 1);
                assert_eq!(task["files"], json!(["a", "b"]));
                assert_eq!(task["resume"], json!({"id":"last"}));
                d
            });
            Root::new(view, w, cx)
        });
    }
}
