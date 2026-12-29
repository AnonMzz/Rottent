mod cloud;
mod fetch;
mod protocol;
mod rates;

use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use librqbit::{
    AddTorrent, AddTorrentOptions, DhtSessionConfig, Session, SessionOptions, TorrentStatsState,
    api::TorrentIdOrHash,
};
use protocol::{Command, Event, Progress, Source};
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
        if !matches!(jobs.remove(&id).unwrap().await, Ok(Ok(()))) {
            stop(session, jobs, &id).await?;
            send(Event::Failed { id });
        }
    }
    let handles = session.with_torrents(|iter| iter.map(|(_, h)| h.clone()).collect::<Vec<_>>());
    meters.retain(|id, _| handles.iter().any(|h| h.info_hash().as_string() == *id));
    for handle in handles {
        let id = handle.info_hash().as_string();
        let stats = handle.stats();
        if stats.error.is_some() {
            stop(session, jobs, &id).await?;
            send(Event::Failed { id });
            continue;
        }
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
    let session = Session::new_with_opts(
        "/downloads".into(),
        SessionOptions {
            bind_device_name: Some("tun0".into()),
            ipv4_only: true,
            disable_local_service_discovery: true,
            dht: Some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            }),
            ..Default::default()
        },
    )
    .await?;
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
                    Command::Cloud { request, task } => {
                        cloud.insert(request, cloud::start(request, task));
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
                cloud.retain(|_, tx| !tx.is_closed());
                report(&session, &mut jobs, &mut meters).await?;
            }
        }
    }
    for job in jobs.values() {
        job.abort();
    }
    session.stop().await;
    // tokio's stdin may still have a blocking read in progress.
    std::process::exit(0);
}
