use crate::{
    protocol::{CloudReply, Command, Event},
    send,
};
use anyhow::{Result, ensure};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command as Process,
    sync::oneshot,
};

pub fn start(request: u64, task: serde_json::Value) -> oneshot::Sender<()> {
    let (tx, rx) = oneshot::channel();
    tokio::spawn(async move {
        if forward(request, task, rx).await.is_err() {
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
    tx
}

// Keep credentials off the command line. Closing stdin asks the helper to
// cancel the transfer and abort any open multipart upload before exiting.
async fn forward(
    request: u64,
    task: serde_json::Value,
    mut cancel: oneshot::Receiver<()>,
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
        let payload = serde_json::to_vec(&Command::Cloud { request, task })?;
        stdin.write_all(&payload).await?;
        stdin.write_all(b"\n").await?;
    }
    let mut input = Some(stdin);
    loop {
        tokio::select! {
          _=&mut cancel, if input.is_some()=>{input.take();}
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
