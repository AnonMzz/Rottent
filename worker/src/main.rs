mod cloud;
mod fetch;
mod protocol;
mod rates;

use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, ManagedTorrentState, Session, SessionOptions,
    TorrentStatsState, api::TorrentIdOrHash,
};
use protocol::{Command, Event, Failure, Progress, Source};
use rates::RateBook;
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    task::JoinHandle,
    time::{Instant, interval, timeout},
};

fn send(event: Event) {
    println!("{}", serde_json::to_string(&event).unwrap());
}

// librqbit uses nix::pwritev for vectored writes, not std::io::Error.
fn failure(error: &anyhow::Error) -> Failure {
    use nix::errno::Errno;
    match error.downcast_ref::<Errno>().copied() {
        Some(Errno::ENOSPC | Errno::EDQUOT) => Failure::DiskFull,
        _ => Failure::from_error(error),
    }
}

async fn start(
    session: Arc<Session>,
    id: String,
    source: Source,
    directory: String,
    volume: Option<usize>,
) -> Result<()> {
    ensure!(
        !directory.is_empty()
            && !directory.starts_with('.')
            && !directory.contains(['/', '\\', '\0'])
    );
    let directory = match volume {
        Some(index) => format!("{index}/{directory}"),
        None => directory,
    };
    let dir = std::path::Path::new("/downloads").join(&directory);
    ensure!(dir.is_dir() && !dir.is_symlink());
    let input = match source {
        Source::Magnet(url) => {
            ensure!(url.starts_with("magnet:?"));
            ensure!(
                librqbit::Magnet::parse(&url)?
                    .as_id20()
                    .context("Missing v1 info hash")?
                    .as_string()
                    == id
            );
            AddTorrent::from_url(url)
        }
        Source::Torrent(data) => {
            let bytes = BASE64_STANDARD.decode(data)?;
            ensure!(librqbit::torrent_from_bytes(&bytes)?.info_hash.as_string() == id);
            AddTorrent::from_bytes(bytes)
        }
    };
    let opts = AddTorrentOptions {
        // Each torrent owns a separate directory. On resume rqbit checks the pieces.
        sub_folder: Some(directory),
        overwrite: true,
        ..Default::default()
    };
    timeout(
        Duration::from_secs(180),
        session.add_torrent(input, Some(opts)),
    )
    .await??;
    Ok(())
}

type Jobs = HashMap<String, JoinHandle<Result<()>>>;

async fn stop(session: &Session, jobs: &mut Jobs, id: &str) -> Result<()> {
    if let Some(task) = jobs.remove(id) {
        task.abort();
        let _ = task.await;
    }
    let key = TorrentIdOrHash::Hash(id.parse()?);
    if session.get(key).is_some() {
        session.delete(key, false).await?;
    }
    Ok(())
}

async fn report(
    session: &Session,
    jobs: &mut Jobs,
    meters: &mut HashMap<String, RateBook>,
) -> Result<()> {
    let resolved: Vec<_> = jobs
        .iter()
        .filter(|(_, job)| job.is_finished())
        .map(|(id, _)| id.clone())
        .collect();
    for id in resolved {
        let reason = match jobs.remove(&id).unwrap().await {
            Ok(Ok(())) => continue,
            Ok(Err(err)) => failure(&err),
            Err(_) => Failure::Other,
        };
        stop(session, jobs, &id).await?;
        send(Event::Failed { id, reason });
    }
    let handles = session.with_torrents(|iter| iter.map(|(_, h)| h.clone()).collect::<Vec<_>>());
    meters.retain(|id, _| handles.iter().any(|h| h.info_hash().as_string() == *id));
    for handle in handles {
        let id = handle.info_hash().as_string();
        let stats = handle.stats();
        if stats.error.is_some() {
            let reason = handle.with_state(|state| match state {
                ManagedTorrentState::Error(err) => failure(err),
                _ => Failure::Other,
            });
            stop(session, jobs, &id).await?;
            send(Event::Failed { id, reason });
            continue;
        }
        let files = if !meters.contains_key(&id) && (handle.live().is_some() || stats.finished) {
            handle
                .with_metadata(|m| {
                    m.info
                        .iter_file_details()
                        .filter(|f| !f.attrs().padding)
                        .map(|f| f.filename.to_vec().join("/"))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let (download, upload) = stats
            .live
            .as_ref()
            .map(|l| (l.download_speed.as_bytes(), l.upload_speed.as_bytes()))
            .unwrap_or_default();
        let peers = if let Some(live) = handle.live() {
            let peers = live.per_peer_stats_snapshot(Default::default()).peers;
            meters.entry(id.clone()).or_default().update(
                peers.into_iter().filter_map(|(address, p)| {
                    let c = p.counters;
                    Some((address.parse().ok()?, c.fetched_bytes, c.uploaded_bytes))
                }),
                std::time::Instant::now(),
            )
        } else {
            Vec::new()
        };
        let checking = matches!(stats.state, TorrentStatsState::Initializing { .. });
        let finished = !checking && stats.finished;
        if finished {
            stop(session, jobs, &id).await?;
        }
        send(Event::Progress(Progress {
            files,
            id,
            name: handle.name(),
            total: stats.total_bytes,
            done: stats.progress_bytes,
            download,
            upload,
            peers,
            checking,
            finished,
        }));
    }
    Ok(())
}

async fn torrent_session(disable_upload: bool) -> Result<Arc<Session>> {
    Session::new_with_opts(
        "/downloads".into(),
        SessionOptions {
            bind_device_name: Some("tun0".into()),
            disable_upload,
            ipv4_only: true,
            disable_local_service_discovery: true,
            dht: Some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await
}

// The macOS guest has one local session and one Go process per S3 transfer.
// Share the global receive budget and return unused shares on completion.
fn share_download(session: &Session, jobs: &Jobs, cloud: &HashMap<u64, cloud::Job>, bps: u32) {
    let local = !jobs.is_empty() || session.with_torrents(|it| it.next().is_some());
    let uploads = cloud.values().filter_map(|job| job.download.as_ref());
    let (local_bps, share) = rates::download_shares(bps, local, uploads.clone().count() as u32);
    let limit = std::num::NonZeroU32::new(local_bps);
    if session.ratelimits.get_download_bps() != limit {
        session.ratelimits.set_download_bps(limit);
    }
    for tx in uploads {
        tx.send_if_modified(|rate| {
            let changed = *rate != share;
            *rate = share;
            changed
        });
    }
}

#[tokio::main(worker_threads = 3)]
async fn main() -> Result<()> {
    // Refuse to start directly on the host or with effective capabilities.
    let status = std::fs::read_to_string("/proc/self/status")?;
    ensure!(
        status
            .lines()
            .find(|s| s.starts_with("Uid:"))
            .is_some_and(|s| s.split_whitespace().skip(1).all(|id| id != "0"))
    );
    ensure!(status.lines().any(|s| s == "CapEff:\t0000000000000000"));
    ensure!(std::path::Path::new("/sys/class/net/tun0").exists());
    let mut no_upload = false;
    let mut download = 0;
    let mut session = torrent_session(no_upload).await?;
    let mut jobs = Jobs::new();
    let mut cloud = HashMap::new();
    let mut meters = HashMap::<String, RateBook>::new();
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut tick = interval(Duration::from_millis(750));
    let mut last = Instant::now();
    send(Event::Ready);
    loop {
        tokio::select! {
            line = input.next_line() => {
                let Some(line) = line? else { break };
                last = Instant::now();
                match serde_json::from_str::<Command>(&line)? {
                    Command::Ping => (),
                    Command::Limits {download: down, upload, no_upload: disabled} => {
                        if disabled != no_upload {
                            // This flag is immutable in librqbit. The UI stops the local
                            // queue first, then resubmits those jobs after this command.
                            ensure!(jobs.is_empty() && session.with_torrents(|it| it.next().is_none()));
                            session.stop().await;
                            no_upload = disabled;
                            session = torrent_session(no_upload).await?;
                        }
                        download = down;
                        session.ratelimits.set_upload_bps(std::num::NonZeroU32::new(upload));
                    }
                    Command::Cloud { request, task } => {
                        cloud.insert(request, cloud::start(request, task, download));
                    }
                    Command::VideoRead {request,offset,cache_only} => {
                        if let Some(tx)=cloud.get(&request) && tx.reads.try_send((offset,cache_only)).is_err(){cloud.remove(&request);}
                    }
                    Command::CancelCloud { request } => { cloud.remove(&request); }
                    Command::Fetch { request, url, torrent } => {
                        tokio::spawn(async move {
                            let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
                            let response = fetch::get(client, &url, torrent).await;
                            send(Event::Fetched { request, response });
                        });
                    }
                    Command::Quit => break,
                    Command::Release { id } => {
                        meters.remove(&id);
                        stop(&session, &mut jobs, &id).await?;
                        send(Event::Released { id });
                    }
                    Command::Stop { id } => {meters.remove(&id); stop(&session, &mut jobs, &id).await?;},
                    Command::Start { id, source, directory, volume } => {
                        meters.remove(&id);
                        stop(&session, &mut jobs, &id).await?;
                        jobs.insert(id.clone(), tokio::spawn(start(session.clone(), id, source, directory, volume)));
                    }
                }
            },
            _ = tick.tick() => {
                if last.elapsed() > Duration::from_secs(15) { break; }
                cloud.retain(|_, tx| !tx.reads.is_closed());
                report(&session, &mut jobs, &mut meters).await?;
            }
        }
        share_download(&session, &jobs, &cloud, download);
    }
    for job in jobs.values() {
        job.abort();
    }
    session.stop().await;
    // tokio's stdin may still have a blocking read in progress.
    std::process::exit(0);
}
