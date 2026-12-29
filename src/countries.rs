// Fixed-width, ascending, inclusive IPv4 ranges followed by ISO 3166-1 alpha-2.
// Lookup never opens a socket or sends an IP address to another service.
use objc2_foundation::{NSLocale, NSString};
use std::{collections::HashMap, net::IpAddr, sync::LazyLock};

const DATA: &[u8] = include_bytes!("../data/ipv4.bin");
pub const PRIVATE: &str = "--";
pub const UNKNOWN: &str = "??";

pub fn code(address: IpAddr) -> &'static str {
    let IpAddr::V4(ip) = address.to_canonical() else {
        return UNKNOWN;
    };
    if ip.is_private() || ip.is_link_local() || ip.is_loopback() {
        return PRIVATE;
    }
    if ip.is_unspecified() || ip.is_multicast() || ip.is_documentation() || ip.is_broadcast() {
        return UNKNOWN;
    }
    lookup::<10>(DATA, ip)
        .and_then(|row| std::str::from_utf8(&row[8..]).ok())
        .unwrap_or(UNKNOWN)
}

fn lookup<const N: usize>(data: &'static [u8], ip: std::net::Ipv4Addr) -> Option<&'static [u8; N]> {
    let n = u32::from(ip);
    let (rows, _) = data.as_chunks::<N>();
    let index =
        rows.partition_point(|entry| u32::from_be_bytes(entry[4..8].try_into().unwrap()) < n);
    rows.get(index)
        .filter(|row| u32::from_be_bytes(row[..4].try_into().unwrap()) <= n)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Network {
    pub asn: u32,
    pub name: &'static str,
}

pub fn network(address: IpAddr) -> Option<Network> {
    let IpAddr::V4(ip) = address.to_canonical() else {
        return None;
    };
    if ip.is_private() || ip.is_loopback() || ip.is_link_local() {
        return None;
    }
    let row = lookup::<12>(include_bytes!("../data/networks.bin"), ip)?;
    // The third field points into a deduplicated table of ASN, length and UTF-8 name.
    let index = u32::from_be_bytes(row[8..12].try_into().ok()?) as usize;
    let entry = include_bytes!("../data/operators.bin").get(index..)?;
    let asn = u32::from_be_bytes(entry.get(..4)?.try_into().ok()?);
    let len = u16::from_be_bytes(entry.get(4..6)?.try_into().ok()?) as usize;
    let name = std::str::from_utf8(entry.get(6..6 + len)?).ok()?;
    Some(Network { asn, name })
}

static NAMES: LazyLock<HashMap<&'static str, String>> = LazyLock::new(|| {
    let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str("fr_FR"));
    let mut names = HashMap::from([
        (PRIVATE, "Réseau privé".to_string()),
        (UNKNOWN, "Pays inconnu".to_string()),
    ]);
    for row in DATA.as_chunks::<10>().0 {
        let code = std::str::from_utf8(&row[8..]).unwrap();
        names.entry(code).or_insert_with(|| {
            locale
                .localizedStringForCountryCode(&NSString::from_str(code))
                .map(|s| s.to_string())
                .unwrap_or_else(|| code.to_string())
        });
    }
    names
});

pub fn name(country: &str) -> &'static str {
    NAMES.get(country).map_or("Pays inconnu", String::as_str)
}

pub fn flag(country: &str) -> String {
    if matches!(country, PRIVATE | UNKNOWN) {
        return String::new();
    }
    country
        .bytes()
        .filter(u8::is_ascii_uppercase)
        .filter_map(|b| char::from_u32(0x1f1e6 + (b - b'A') as u32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_networks() {
        let find = |s: &str| network(s.parse().unwrap());
        assert_eq!(
            find("8.8.8.8"),
            Some(Network {
                asn: 15169,
                name: "Google LLC"
            })
        );
        assert_eq!(find("1.0.0.1").unwrap().asn, 13335);
        assert_eq!(find("10.44.0.1"), None);
        assert_eq!(find("192.0.2.1"), None);
        assert_eq!(find("::1"), None);
    }

    #[test]
    fn local_geoip() {
        let lookup = |s: &str| code(s.parse().unwrap());
        assert_eq!(lookup("1.0.0.0"), "AU");
        assert_eq!(lookup("1.0.0.255"), "AU");
        assert_eq!(lookup("1.0.1.0"), "CN");
        assert_eq!(lookup("10.44.0.1"), PRIVATE);
        assert_eq!(lookup("192.0.2.1"), UNKNOWN);
        assert_eq!(flag("FR"), "🇫🇷");
        assert_eq!(name("FR"), "France");
        assert_eq!(name("DE"), "Allemagne");
    }
}
