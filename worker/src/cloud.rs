use crate::{
    protocol::{CloudReply, Command, Event},
    send,
};
use anyhow::{Result, ensure};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command as Process,
    sync::{mpsc, watch},
};

pub struct Job {
    pub reads: mpsc::Sender<(u64, bool)>,
    pub download: Option<watch::Sender<u32>>,
}

pub fn start(request: u64, task: serde_json::Value, rate: u32) -> Job {
    let (tx, rx) = mpsc::channel(1);
    let put = task["action"] == "put";
    let (limits, changes) = watch::channel(rate);
    tokio::spawn(async move {
        if forward(request, task, rx, put.then_some(changes))
            .await
            .is_err()
        {
            send(Event::Cloud {
                request,
                reply: CloudReply {
                    finished: true,
                    error: Some("Le moteur S3 s’est arrêté.".into()),
                    ..Default::default()
                },
            });
        }
    });
    Job {
        reads: tx,
        download: put.then_some(limits),
    }
}

// Keep credentials off the command line. Closing stdin asks the helper to
// cancel the transfer. Cloud-only multipart sessions survive cancellation.
async fn forward(
    request: u64,
    mut task: serde_json::Value,
    mut reads: mpsc::Receiver<(u64, bool)>,
    mut changes: Option<watch::Receiver<u32>>,
) -> Result<()> {
    let mut child = Process::new("/bin/rottent-cloud")
        .env("GOMEMLIMIT", "160MiB")
        .env("GOMAXPROCS", "2")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    {
        if let Some(limits) = &mut changes {
            task["download"] = serde_json::json!(*limits.borrow_and_update());
        }
        let payload = serde_json::to_vec(&Command::Cloud { request, task })?;
        stdin.write_all(&payload).await?;
        stdin.write_all(b"\n").await?;
    }
    let mut input = Some(stdin);
    loop {
        tokio::select! {
          value=async { changes.as_mut().unwrap().changed().await }, if changes.is_some() && input.is_some()=>{
            if value.is_err() {
                input.take();
            } else {
                let rate = *changes.as_ref().unwrap().borrow();
                input.as_mut().unwrap().write_all(format!("{rate}\n").as_bytes()).await?;
            }
          }
          off=reads.recv(), if input.is_some()=>{
            if let Some((offset, cache_only)) = off {
                let read = serde_json::json!({"offset": offset, "cache_only": cache_only});
                input.as_mut().unwrap().write_all(format!("{read}\n").as_bytes()).await?;
            } else {
                input.take();
            }
          }
          line=lines.next_line()=>{
            let Some(line)=line? else {anyhow::bail!("missing cloud result")};
            let Event::Cloud{request:id,reply}=serde_json::from_str(&line)? else {anyhow::bail!("unexpected cloud event")};
            ensure!(id==request);
            let finished=reply.finished;
            send(Event::Cloud{request,reply});
            if finished{break}
          }
        }
    }
    drop(input);
    let _ = child.wait().await;
    Ok(())
}
