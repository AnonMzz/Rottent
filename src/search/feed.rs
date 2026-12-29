use super::{Hit, Item, Url, allowed};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::{Document, Node, ParsingOptions};

pub(super) fn parse(source: usize, base: &Url, bytes: &[u8], filter: &str) -> Result<Vec<Hit>> {
    let xml = std::str::from_utf8(bytes).context("Flux illisible. Utilise un flux RSS UTF-8.")?;
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
        },
    )
    .context("Réponse XML invalide. Vérifie l’URL du flux.")?;
    let root = doc.root_element();
    if let Some(error) = root.descendants().find(|n| n.has_tag_name("error")) {
        match error.attribute("code") {
            Some("100" | "101" | "102") => bail!("Accès refusé. Vérifie la clé API."),
            Some("910") => bail!("Limite de requêtes atteinte. Réessaie plus tard."),
            _ => bail!("L’indexeur a refusé la recherche. Vérifie sa configuration."),
        }
    }
    let channel = root
        .children()
        .find(|n| n.has_tag_name("channel"))
        .filter(|_| root.has_tag_name("rss"))
        .context("Cette URL ne renvoie pas de flux RSS.")?;
    let filter = filter.to_lowercase();
    let mut hits = Vec::new();
    let mut matched = false;
    for node in channel.children().filter(|n| n.has_tag_name("item")) {
        let Some(title) = field(node, "title") else {
            continue;
        };
        let lower = title.to_lowercase();
        if !filter.split_whitespace().all(|word| lower.contains(word)) {
            continue;
        }
        matched = true;
        if let Some(hit) = entry(source, base, node, title) {
            hits.push(hit);
            if hits.len() == 100 {
                break;
            }
        }
    }
    ensure!(
        !matched || !hits.is_empty(),
        "Aucun lien magnet v1 ou .torrent compatible dans ces résultats."
    );
    Ok(hits)
}

// Match by local name so RSS extensions need not use a specific prefix.
pub(super) fn field<'a>(item: Node<'a, '_>, name: &str) -> Option<&'a str> {
    item.children()
        .filter(Node::is_element)
        .find_map(|node| {
            let tag = node.tag_name().name();
            if tag.eq_ignore_ascii_case(name) {
                node.text()
            } else if tag == "attr"
                && node
                    .attribute("name")
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            {
                node.attribute("value")
            } else {
                None
            }
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn entry(source: usize, base: &Url, node: Node<'_, '_>, raw: &str) -> Option<Hit> {
    let title: String = raw.chars().filter(|c| !c.is_control()).take(200).collect();
    let enclosure = node.children().find(|n| {
        n.has_tag_name("enclosure") && n.attribute("type").is_none_or(|t| !t.starts_with("image/"))
    });
    let number = |name| field(node, name)?.parse::<u64>().ok();
    let size = number("size")
        .or_else(|| number("contentlength"))
        .or_else(|| enclosure?.attribute("length")?.parse().ok())
        .filter(|v| *v > 0);
    let seeds = number("seeders").or_else(|| number("seeds"));
    let leeches = number("leechers").or_else(|| number("peers")?.checked_sub(seeds?));
    let mut hash = field(node, "infohash")
        .filter(|s| s.len() == 40 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase);
    let mut download = None;
    for raw in [
        field(node, "magneturl"),
        field(node, "magneturi"),
        enclosure.and_then(|n| n.attribute("url")),
        field(node, "link"),
        field(node, "guid").filter(|s| s.starts_with("magnet:?")),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .filter(|s| !s.is_empty())
    {
        if raw.starts_with("magnet:?") {
            if let Ok(item) = Item::from_magnet(raw)
                && hash.as_ref().is_none_or(|h| h == &item.id)
            {
                hash = Some(item.id);
                download = Url::parse(raw).ok();
                break;
            }
        } else if download.is_none()
            && let Ok(url) = base.join(raw)
            && allowed(base, &url).is_ok()
        {
            download = Some(url);
        }
    }
    let link = download.or_else(|| {
        let mut magnet = Url::parse(&format!("magnet:?xt=urn:btih:{}", hash.as_ref()?)).ok()?;
        magnet.query_pairs_mut().append_pair("dn", &title);
        Some(magnet)
    })?;
    Some(Hit {
        source,
        media: super::art::Media::parse(base, node, &title),
        title,
        size,
        seeds,
        leeches,
        hash,
        link,
    })
}
