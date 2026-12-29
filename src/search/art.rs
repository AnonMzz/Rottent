use super::{Url, allowed, feed::field};
use anyhow::{Result, ensure};
use gpui::RenderImage;
use image::{Frame, ImageFormat, ImageReader, Limits};
use regex::Regex;
use roxmltree::Node;
use std::{
    io::Cursor,
    sync::{Arc, LazyLock},
};

#[derive(Clone)]
pub struct Media {
    pub title: String,
    pub kind: &'static str,
    pub year: Option<u16>,
    pub quality: Option<String>,
    pub episode: Option<String>,
    pub language: Option<String>,
    pub cover: Option<Url>,
    pub imdb: Option<Url>,
}

// Do not treat the Torznab "poster" (often a username) as a relative fetch.
fn cover(base: &Url, item: Node<'_, '_>) -> Option<Url> {
    let attributes = [
        "coverurl",
        "posterurl",
        "imageurl",
        "cover",
        "poster",
        "image",
        "thumbnail",
    ]
    .into_iter()
    .filter_map(|name| {
        let value = field(item, name)?;
        let suffix = value.rsplit('.').next()?.to_ascii_lowercase();
        (name != "poster"
            || value.contains('/')
            || matches!(suffix.as_str(), "jpg" | "png" | "jpeg" | "webp"))
        .then_some(value)
    });
    let elements = item.descendants().filter(Node::is_element).filter_map(|n| {
        let image = n.attribute("medium") == Some("image")
            || n.attribute("type").is_some_and(|t| t.starts_with("image/"));
        match n.tag_name().name() {
            "thumbnail" | "image" => n
                .attribute("url")
                .or_else(|| n.attribute("href"))
                .or_else(|| field(n, "url"))
                .or_else(|| n.text()),
            "enclosure" | "content" if image => n.attribute("url"),
            _ => None,
        }
    });
    attributes
        .chain(elements)
        .chain(field(item, "backdropurl"))
        .find_map(|s| {
            let s = s.trim();
            if s.is_empty() || s.starts_with(['?', '#']) {
                return None;
            }
            let url = base.join(s).ok()?;
            allowed(base, &url).ok()?;
            Some(url)
        })
}

fn imdb_url(value: &str) -> Option<Url> {
    let id = value.strip_prefix("tt").unwrap_or(value);
    if id.len() > 10 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = id.parse::<u64>().ok().filter(|n| *n != 0)?;
    Url::parse(&format!(
        "https://images.metahub.space/poster/medium/tt{id:07}/img"
    ))
    .ok()
}

static YEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:18[89]|19\d|20\d)\d\b").unwrap());
static QUALITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:2160p?|1080[pi]?|720p?|480p|4k|uhd)\b").unwrap());
static EPISODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:s\d{1,2}(?:e\d{1,3})?|saison \d{1,2})\b").unwrap());
static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:truefrench|french|vostfr|multi|vf2|vff|vfq|vf)\b").unwrap()
});
static EDITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:web[ -]?(?:dl|rip)|blu[ -]?ray|b[dr]rip|dvdrip|remux|x26[45]|h[ .]?26[45]|hevc|hdr10?)\b").unwrap()
});

impl Media {
    pub(super) fn parse(base: &Url, node: Node<'_, '_>, raw: &str) -> Self {
        let imdb = field(node, "imdbid").and_then(imdb_url);
        let cleaned = raw.replace(['.', '_'], " ");
        let name = cleaned.trim();
        let year = YEAR.find_iter(name).filter(|m| m.start() > 0).last();
        let episode = EPISODE.find(name);
        let quality = QUALITY.find(name);
        let edition = EDITION.find(name);
        let language = LANGUAGE.find_iter(name).find(|m| {
            // Keep words such as “French” when they are part of the title.
            m.start() > 0 && year.is_none_or(|date| m.start() > date.start())
        });
        let category = node
            .children()
            .filter_map(|n| {
                let value = if n.has_tag_name("category") {
                    n.text()
                } else if n.attribute("name") == Some("category") {
                    n.attribute("value")
                } else {
                    None
                };
                let value = value?.trim();
                match value.to_lowercase().as_str() {
                    "film" | "films" | "movies" | "movie" => Some(2),
                    "tv" | "tv shows" | "series" | "séries" | "série" => Some(5),
                    "livre" | "livres" | "books" | "ebooks" => Some(7),
                    _ => value.parse::<u32>().ok().map(|n| n / 1000),
                }
            })
            .find(|v| (1..=8).contains(v));
        let ext = raw.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let kind = match category {
            Some(5) => "Série",
            Some(2) => "Film",
            Some(3) => "Audio",
            Some(7) => "Livre",
            _ if matches!(ext.as_str(), "pdf" | "epub" | "mobi" | "cbz") => "Livre",
            _ if episode.is_some() => "Série",
            _ if year.is_some_and(|date| {
                name[..date.start()].ends_with('(') && name[date.end()..].starts_with(')')
            }) =>
            {
                "Film"
            }
            _ if imdb.is_some()
                || quality.is_some()
                || matches!(ext.as_str(), "mkv" | "mp4" | "avi") =>
            {
                "Film"
            }
            _ => "Document",
        };
        let video = matches!(kind, "Film" | "Série");
        let title = if video {
            let end = [year, episode, quality, edition, language]
                .into_iter()
                .flatten()
                .map(|m| m.start())
                .filter(|&n| n > 0)
                .min()
                .unwrap_or(name.len());
            let prefix = name[..end].trim_end_matches([' ', '-', '[', '(', '|']);
            let short = if end == name.len() && matches!(ext.as_str(), "mkv" | "avi" | "mp4") {
                prefix.rsplit_once(' ').map_or(prefix, |(stem, _)| stem)
            } else {
                prefix
            };
            let short = field(node, "imdbtitle").unwrap_or(short);
            short.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            raw.to_owned()
        };
        let year = field(node, "year")
            .or_else(|| field(node, "imdbyear"))
            .and_then(|s| s.parse().ok())
            .filter(|v| (1880..2100).contains(v))
            .or_else(|| year.filter(|_| video)?.as_str().parse().ok());
        Self {
            title: if title.is_empty() {
                raw.into()
            } else {
                title.chars().take(200).collect()
            },
            year,
            kind,
            quality: quality.map(|m| match m.as_str().to_lowercase().as_str() {
                "2160p" | "2160" | "uhd" | "4k" => "4K".to_owned(),
                v => v.to_owned(),
            }),
            episode: episode.map(|m| m.as_str().to_uppercase()),
            language: language.filter(|_| video).map(|m| {
                match m.as_str().to_uppercase().as_str() {
                    "FRENCH" | "TRUEFRENCH" => "VF".into(),
                    value => value.to_owned(),
                }
            }),
            cover: cover(base, node),
            imdb,
        }
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Url> {
        self.cover.iter().chain(&self.imdb)
    }
}

pub(super) fn thumbnail(data: Vec<u8>) -> Result<Arc<RenderImage>> {
    resized(data, 380, 570)
}

pub(crate) fn resized(data: Vec<u8>, width: u32, height: u32) -> Result<Arc<RenderImage>> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    ensure!(matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    ));
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?;
    ensure!(image.width() >= 32 && image.height() >= 32);
    let mut pixels = image.thumbnail(width, height).into_rgba8();
    // GPUI expects BGRA in its texture atlas.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
}
