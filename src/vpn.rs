// Treat imported profiles as data, never as executable OpenVPN configuration.
// Rebuild a small subset and keep routing, scripts and transport under our control.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, ToSocketAddrs},
    path::Path,
};
use zeroize::Zeroizing;

pub struct Handshake {
    pub server: Ipv4Addr,
    pub port: u16,
    pub proto: &'static str,
    pub data: Zeroizing<String>,
}

pub struct Profile {
    pub fingerprint: String,
    pub host: String,
    pub port: u16,
    pub proto: &'static str,
    pub auth: bool,
    config: Zeroizing<String>,
}

fn transport(value: &str) -> Result<&'static str> {
    match value {
        "tcp" | "tcp4" | "tcp-client" | "tcp4-client" => Ok("tcp"),
        "udp" | "udp4" => Ok("udp"),
        _ => bail!("Choisis un profil OpenVPN TCP ou UDP en IPv4."),
    }
}

impl Profile {
    pub fn load(path: &Path) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ovpn")),
            "Choisis un fichier .ovpn."
        );
        let bytes = Zeroizing::new(crate::model::read_limited(path, 1024 * 1024)?);
        Self::parse(std::str::from_utf8(&bytes).context("Le profil doit être en UTF-8.")?)
    }

    fn parse(text: &str) -> Result<Self> {
        let mut lines = text.trim_start_matches('\u{feff}').lines();
        let mut config = Zeroizing::new(String::new());
        let mut blocks = Vec::new();
        let mut auth = false;
        let mut remote = None;
        let mut port = 1194u16;
        let mut proto = "udp";
        while let Some(line) = lines.next() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['#', ';']) {
                continue;
            }
            if line.starts_with('<') {
                let tag = match line {
                    "<ca>" | "<cert>" | "<key>" | "<tls-auth>" | "<tls-crypt>"
                    | "<tls-crypt-v2>" | "<extra-certs>" => &line[1..line.len() - 1],
                    _ => bail!(
                        "Bloc OpenVPN non pris en charge. Utilise un profil autonome avec certificats intégrés."
                    ),
                };
                ensure!(!blocks.contains(&tag), "Bloc OpenVPN en double.");
                blocks.push(tag);
                let end = format!("</{tag}>");
                config.push_str(line);
                config.push('\n');
                loop {
                    let part = lines.next().context("Certificat ou clé incomplet.")?.trim();
                    ensure!(
                        part.len() < 2048
                            && !part.contains(['\0', '\r'])
                            && (part == end || !part.contains(['<', '>'])),
                        "Contenu du profil invalide."
                    );
                    ensure!(
                        !part.contains("ENCRYPTED PRIVATE KEY"),
                        "Les clés protégées par phrase secrète ne sont pas prises en charge."
                    );
                    config.push_str(part);
                    config.push('\n');
                    if part == end {
                        break;
                    }
                }
                continue;
            }

            let words: Vec<_> = line
                .split_ascii_whitespace()
                .take_while(|w| !w.starts_with([';', '#']))
                .collect();
            let key = words[0];
            let args = &words[1..];
            let arg = || {
                args.first()
                    .copied()
                    .context("Directive OpenVPN incomplète.")
            };
            match key {
                "remote" => {
                    // One pinned endpoint per connection. Never rotate to another
                    // address behind the firewall's back.
                    if remote.is_none() {
                        let host = arg()?;
                        ensure!(
                            host.len() <= 253
                                && host
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')),
                            "Nom du serveur IPv4 incorrect."
                        );
                        let port = args
                            .get(1)
                            .map(|p| p.parse::<u16>())
                            .transpose()
                            .context("Port VPN invalide.")?;
                        let proto = args.get(2).map(|p| transport(p)).transpose()?;
                        remote = Some((host.to_owned(), port, proto));
                    }
                }
                "port" | "rport" => port = arg()?.parse().context("Port VPN invalide.")?,
                "proto" => proto = transport(arg()?)?,
                "dev" | "dev-type" => ensure!(
                    matches!(arg()?, "tun" | "tun0"),
                    "Un profil TUN est requis."
                ),
                "auth-user-pass" => auth = true,
                "remote-cert-tls" => ensure!(arg()? == "server", "Certificat serveur requis."),
                "auth"
                | "cipher"
                | "data-ciphers"
                | "data-ciphers-fallback"
                | "ncp-ciphers"
                | "key-direction"
                | "tls-version-min"
                | "tls-version-max"
                | "tls-cipher"
                | "tls-ciphersuites"
                | "verify-x509-name"
                | "remote-cert-eku"
                | "remote-cert-ku"
                | "tun-mtu"
                | "mssfix"
                | "sndbuf"
                | "rcvbuf"
                | "explicit-exit-notify"
                | "reneg-sec"
                | "hand-window"
                | "replay-window"
                | "tls-cert-profile"
                | "tls-groups"
                | "tls-timeout"
                | "auth-retry"
                | "peer-fingerprint" => {
                    ensure!(
                        line.len() < 240
                            && args.iter().all(|s| s
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_:.@,+/=".contains(&b))),
                        "Paramètre {key} non pris en charge."
                    );
                    // The Windows userspace stack manages packet sizes and socket buffers.
                    let managed = cfg!(windows)
                        && matches!(
                            key,
                            "tun-mtu" | "mssfix" | "sndbuf" | "rcvbuf" | "hand-window"
                        );
                    if key != "auth-retry" && !managed {
                        config.push_str(&words.join(" "));
                        config.push('\n');
                    }
                }
                // Locally managed options, including the peer's route and DNS.
                "client"
                | "tls-client"
                | "pull"
                | "nobind"
                | "persist-key"
                | "persist-tun"
                | "remote-random"
                | "resolv-retry"
                | "connect-retry"
                | "connect-retry-max"
                | "connect-timeout"
                | "verb"
                | "mute"
                | "mute-replay-warnings"
                | "auth-nocache"
                | "redirect-gateway"
                | "redirect-private"
                | "route"
                | "route-ipv6"
                | "route-delay"
                | "dhcp-option"
                | "register-dns"
                | "block-outside-dns"
                | "ignore-unknown-option"
                | "setenv"
                | "setenv-safe"
                | "fast-io"
                | "keepalive"
                | "ping"
                | "ping-restart"
                | "ping-timer-rem"
                | "disable-dco"
                | "script-security"
                | "user"
                | "group"
                | "socket-flags"
                | "auth-token"
                | "pull-filter"
                | "route-nopull" => (),
                "ca" | "cert" | "key" | "tls-auth" | "tls-crypt" | "pkcs12" => {
                    bail!("Utilise un .ovpn avec les clés et certificats intégrés au fichier.")
                }
                _ => bail!("Directive OpenVPN non prise en charge à l’import ({key})."),
            }
        }
        let (host, remote_port, remote_proto) =
            remote.context("Serveur « remote » absent du profil.")?;
        let port = remote_port.unwrap_or(port);
        ensure!(
            port != 0 && blocks.contains(&"ca"),
            "Le profil doit inclure un port valide et un bloc <ca>."
        );
        ensure!(
            blocks.contains(&"cert") == blocks.contains(&"key"),
            "Certificat ou clé client manquant."
        );
        Ok(Self {
            fingerprint: format!("{:x}", Sha256::digest(text.as_bytes())),
            host,
            port,
            proto: remote_proto.unwrap_or(proto),
            auth,
            config,
        })
    }

    pub fn endpoint(&self) -> String {
        format!(
            "{}:{}  ·  {}",
            self.host,
            self.port,
            self.proto.to_uppercase()
        )
    }

    // The host resolves the VPN endpoint and the separate S3 upload
    // endpoint. Tracker and peer lookups stay in the tunnel.
    pub fn handshake(&self, user: &str, password: &str) -> Result<Handshake> {
        let ip: Ipv4Addr = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .context("resolve")?
            .find_map(|s| {
                if let std::net::IpAddr::V4(ip) = s.ip() {
                    Some(ip)
                } else {
                    None
                }
            })
            .context("Le serveur VPN doit avoir une adresse IPv4.")?;
        ensure!(
            !ip.is_loopback() && !ip.is_multicast() && !ip.is_unspecified() && !ip.is_broadcast(),
            "Adresse VPN invalide."
        );
        let mut data = Zeroizing::new(format!("{}\n", self.proto));
        BASE64_STANDARD.encode_string(self.config.as_bytes(), &mut data);
        data.push('\n');
        if self.auth {
            Self::validate_login(user, password)?;
            let credentials = Zeroizing::new(format!("{user}\n{password}\n"));
            BASE64_STANDARD.encode_string(credentials.as_bytes(), &mut data);
        }
        data.push('\n');
        Ok(Handshake {
            server: ip,
            port: self.port,
            proto: self.proto,
            data,
        })
    }

    pub fn validate_login(user: &str, password: &str) -> Result<()> {
        ensure!(
            [user, password]
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 255 && !s.contains(['\r', '\n', '\0'])),
            "Renseigne ton identifiant et ton mot de passe OpenVPN (255 octets maximum par champ)."
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASIC: &str =
        "client\nremote 192.0.2.2 443 tcp-client\nremote second 80\n<ca>\ntest\n</ca>\n";

    #[test]
    fn normalizes_and_pins() {
        let p = Profile::parse(&format!(
            "{BASIC}auth-user-pass secret.txt\nroute 0.0.0.0\nverb 5\n"
        ))
        .unwrap();
        assert_eq!(p.endpoint(), "192.0.2.2:443  ·  TCP");
        assert_eq!(p.config.as_str(), "<ca>\ntest\n</ca>\n");
        assert!(p.handshake("", "").is_err());
        assert!(p.handshake("x", "pw\nbad").is_err());
        assert!(p.handshake("user", "pw").unwrap().data.starts_with("tcp\n"));
    }

    #[test]
    fn rejects_unsafe_or_incomplete_profiles() {
        for line in [
            "script-security 2\nup /tmp/x",
            "plugin a",
            "config other.ovpn",
            "ca file",
            "auth SHA256\\\nup x",
            "auth SHA256\0",
            "dev tap",
            "<key>\nabc",
            "<cert>\n</cert>\0\nup x\n</cert>",
        ] {
            assert!(Profile::parse(&format!("{BASIC}{line}")).is_err());
        }
        assert!(Profile::parse("client\nremote host").is_err());
    }
}
