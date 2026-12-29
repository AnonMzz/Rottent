use crate::{
    model::Credentials,
    protocol::{Command, Event},
    vpn::{Handshake, Profile},
};
use anyhow::{Context, Result, ensure};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

fn runtime() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .context("Installation de Rottent introuvable.")?;
    if cfg!(windows) {
        return Ok(dir.to_owned());
    }
    if dir.ends_with("Contents/MacOS") {
        return Ok(dir.join("../Resources/Session"));
    }
    Ok(dir.join("../native"))
}

pub struct Engine {
    pub commands: Sender<Command>,
    pub events: Receiver<Event>,
    pub ready: bool,
    // Keep ownership on the UI side so enabling the kill switch can stop
    // all direct sockets before reporting a protected session.
    direct_child: Option<Child>,
}

impl Engine {
    #[cfg(test)]
    pub(crate) fn mock(commands: Sender<Command>, events: Receiver<Event>, ready: bool) -> Self {
        Self {
            commands,
            events,
            ready,
            direct_child: None,
        }
    }

    pub fn direct(roots: Vec<PathBuf>) -> Result<Self> {
        ensure!(!roots.is_empty(), "Dossier de téléchargement introuvable.");
        let executable = if cfg!(windows) {
            "RottentSession.exe"
        } else {
            "RottentDirect"
        };
        let mut process = Process::new(runtime()?.join(executable));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            process.creation_flags(0x08000000);
        }
        #[cfg(not(windows))]
        process.env_clear();
        let mut child = process
            .arg("--direct")
            .args(roots)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("Moteur direct introuvable. Extrais l’archive complète.")?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (commands, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        thread::spawn(move || {
            let reason = exchange(
                stdin,
                stdout,
                zeroize::Zeroizing::new("direct-v1\n".into()),
                rx,
                &tx,
            );
            let _ = tx.send(Event::Fatal { reason });
        });
        Ok(Self {
            commands,
            events,
            ready: false,
            direct_child: Some(child),
        })
    }

    pub fn connect(
        profile: std::sync::Arc<Profile>,
        login: Credentials,
        roots: Vec<PathBuf>,
    ) -> Self {
        Self::spawn(roots, move || {
            let header = profile.handshake(&login.username, &login.password)?;
            Ok((runtime()?, header))
        })
    }

    fn spawn(
        roots: Vec<PathBuf>,
        prepare: impl FnOnce() -> Result<(PathBuf, Handshake)> + Send + 'static,
    ) -> Self {
        let (commands, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        thread::spawn(move || {
            let result = (|| {
                let (dir, header) = prepare()?;
                // Before Ready, only Quit can be queued (e.g. cancellation during DNS).
                if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                    return Ok(());
                }
                run(&dir, &roots, header, rx, &tx)
            })();
            if let Err(e) = result {
                let _ = tx.send(Event::Fatal {
                    reason: e.to_string(),
                });
            }
        });
        Self {
            commands,
            events,
            ready: false,
            direct_child: None,
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(mut child) = self.direct_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run(
    dir: &Path,
    roots: &[PathBuf],
    header: Handshake,
    rx: Receiver<Command>,
    tx: &Sender<Event>,
) -> Result<()> {
    let (root, previous) = roots
        .split_first()
        .context("Dossier de téléchargement introuvable.")?;
    #[cfg(not(windows))]
    ensure!(
        dir.join("Image").is_file() && dir.join("guest.gz").is_file(),
        "Moteur intégré manquant. Reconstruis Rottent."
    );
    #[cfg(not(windows))]
    let mut process = {
        let mut p = Process::new(dir.join("RottentSession"));
        p.arg(dir.join("Image"))
            .arg(dir.join("guest.gz"))
            .env_clear();
        p
    };
    #[cfg(windows)]
    let mut process = {
        use std::os::windows::process::CommandExt;
        let exe = dir.join("RottentSession.exe");
        ensure!(
            exe.is_file(),
            "RottentSession.exe est absent. Extrais l’archive complète."
        );
        let mut p = Process::new(exe);
        p.creation_flags(0x08000000); // CREATE_NO_WINDOW
        p
    };
    let mut child = process
        .arg(root)
        .arg(header.server.to_string())
        .arg(header.port.to_string())
        .arg(header.proto)
        .args(previous)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Impossible de démarrer la session VPN intégrée.")?;
    let reason = exchange(
        child.stdin.take().unwrap(),
        child.stdout.take().unwrap(),
        header.data,
        rx,
        tx,
    );
    let _ = child.kill();
    let _ = child.wait();
    anyhow::bail!(reason)
}

fn exchange(
    mut stdin: ChildStdin,
    stdout: ChildStdout,
    header: zeroize::Zeroizing<String>,
    rx: Receiver<Command>,
    tx: &Sender<Event>,
) -> String {
    let writer = thread::spawn(move || -> Result<()> {
        stdin.write_all(header.as_bytes())?;
        drop(header);
        let mut last = Instant::now();
        loop {
            let command = match rx.recv_timeout(Duration::from_millis(300)) {
                Ok(cmd) => cmd,
                Err(mpsc::RecvTimeoutError::Disconnected) => Command::Quit,
                // Detect a dead session even when the GUI is idle.
                Err(_) if last.elapsed() > Duration::from_secs(3) => Command::Ping,
                Err(_) => continue,
            };
            let mut line = serde_json::to_vec(&command)?;
            line.push(b'\n');
            stdin.write_all(&line)?;
            last = Instant::now();
            if matches!(command, Command::Quit) {
                return Ok(());
            }
        }
    });
    let mut connected = false;
    let mut failure = None;
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Ok(event) = serde_json::from_str::<Event>(&line) else {
            break;
        };
        // Report one terminal event, after the old guest has released the files.
        if let Event::Fatal { reason } = event {
            failure = Some(reason);
            break;
        }
        connected |= matches!(event, Event::Ready);
        if tx.send(event).is_err() {
            break;
        }
    }
    drop(writer);
    let fallback = if connected {
        "disconnected"
    } else {
        "unavailable"
    };
    failure.unwrap_or_else(|| fallback.to_owned())
}

#[cfg(test)]
#[path = "../tests/support/recovery.rs"]
mod recovery;

pub fn can_retry(reason: &str) -> bool {
    matches!(
        reason,
        "disconnected" | "timeout" | "resolve" | "openvpn" | "unavailable"
    )
}

pub fn explain(reason: &str) -> String {
    match reason {
        "virtualization" => {
            "La virtualisation Apple est indisponible. Vérifie la signature de Rottent."
        }
        "unsupported" => "Profil Windows incompatible. Utilise TUN IPv4, un chiffrement AEAD et tls-crypt ou tls-auth.",
        "auth" => "Identifiants OpenVPN refusés.",
        "cert" => "Le certificat du serveur VPN a été refusé.",
        "timeout" => "Le serveur VPN ne répond pas.",
        "resolve" => "Résolution du serveur VPN impossible.",
        "unavailable" => "Moteur indisponible. Vérifie l’accès au dossier de téléchargement.",
        "disconnected" => "VPN interrompu. Les transferts sont bloqués.",
        "setup" | "route" | "ipv6" | "dns" => "Isolation réseau indisponible. Connexion refusée.",
        "openvpn" | "profile" => "Échec OpenVPN. Vérifie le serveur et le profil.",
        _ => reason,
    }
    .to_owned()
}
