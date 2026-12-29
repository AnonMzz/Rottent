use crate::{
    protocol::{CloudObject, Command, WebResponse},
    search::art,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use gpui::{App, RenderImage};
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::Duration,
};

#[derive(Clone, Hash, Eq, PartialEq)]
struct Query {
    title: String,
    year: Option<u16>,
    series: bool,
}

pub struct Clip {
    query: Query,
    pub episode: Option<String>,
    pub format: String,
    pub quality: Option<String>,
}

static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ix)\b(?:(?P<year>18[89]\d|19\d\d|20\d\d)|(?P<episode>s\d{1,2}(?:e\d{1,3})*|\d{1,2}x\d{1,3}|saison\s+\d+)|(?P<quality>2160p?|1080[pi]?|720p?|480p|4k|uhd)|web[ -]?(dl|rip)|blu[ -]?ray|b[dr]rip|dvdrip|remux|dts|x26[45]|h\s?26[45]|hevc|hdr10?|multi|vostfr|truefrench|vff|vfq|french|aac|av1|10bit)\b").unwrap()
});
static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:\[[^\]]+\]\s*)+").unwrap());

impl Clip {
    pub fn from_object(obj: &CloudObject) -> Option<Self> {
        let file = obj.name.as_ref().unwrap_or(&obj.key).rsplit('/').next()?;
        Self::from_name(file)
    }

    pub fn local_title(&self) -> String {
        match &self.episode {
            Some(ep) => format!("{} · {ep}", self.query.title),
            None => self.query.title.clone(),
        }
    }

    pub fn from_name(file: &str) -> Option<Self> {
        let (stem, ext) = file.rsplit_once('.')?;
        let format = ext.to_ascii_uppercase();
        if !matches!(
            format.as_str(),
            "MP4"
                | "M4V"
                | "F4V"
                | "MOV"
                | "QT"
                | "WEBM"
                | "MKV"
                | "MK3D"
                | "AVI"
                | "MPG"
                | "MPEG"
                | "VOB"
                | "M2V"
                | "TS"
                | "M2TS"
                | "MTS"
                | "OGV"
                | "OGM"
                | "3GP"
                | "3G2"
                | "WMV"
                | "ASF"
                | "FLV"
                | "DIVX"
        ) {
            return None;
        }
        let clean = stem.replace(['.', '_'], " ");
        let clean = GROUP.replace(&clean, "");
        let mut end = clean.len();
        let mut year = None;
        let mut episode = None;
        let mut quality = None;
        for tag in TAG.captures_iter(&clean) {
            let start = tag.get(0)?.start();
            if start == 0 {
                continue;
            }
            // In "Blade Runner 2049 (2017)" only the last year is a release date.
            if let Some(y) = tag.name("year") {
                if start < end {
                    year = Some((start, y.as_str().parse::<u16>().ok()));
                }
                continue;
            }
            end = end.min(start);
            if let Some(e) = tag.name("episode") {
                episode = Some(e.as_str().to_uppercase())
            }
            if let Some(q) = tag.name("quality") {
                quality = Some(match q.as_str().to_lowercase().as_str() {
                    "2160p" | "2160" | "4k" | "uhd" => "4K".to_owned(),
                    v => v.to_owned(),
                })
            }
        }
        let year = year.and_then(|(start, value)| {
            end = end.min(start);
            value
        });
        let title = clean[..end]
            .trim_matches([' ', '-', '[', '(', '|'])
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let title = if title.is_empty() {
            stem.to_owned()
        } else {
            title
        };
        let query = Query {
            title,
            year,
            series: episode.is_some(),
        };
        Some(Self {
            query,
            episode,
            format,
            quality,
        })
    }
}

#[derive(Deserialize)]
struct Matches {
    metas: Vec<Hit>,
}
#[derive(Deserialize)]
struct Hit {
    id: String,
    name: String,
    #[serde(rename = "releaseInfo", default)]
    release: Option<String>,
}
fn normalize(v: &str) -> String {
    v.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}
impl Hit {
    fn year(&self) -> Option<u16> {
        self.release.as_ref()?.get(..4)?.parse().ok()
    }
}
impl Query {
    fn url(&self) -> Option<String> {
        let title = self.title.trim();
        if title.is_empty()
            || title.len() > 140
            || !title.chars().any(char::is_alphabetic)
            || title.contains(['@', '/', '\\'])
            || title.chars().any(char::is_control)
        {
            return None;
        }
        let kind = if self.series { "series" } else { "movie" };
        let mut u =
            url::Url::parse(&format!("https://v3-cinemeta.strem.io/catalog/{kind}/top/")).ok()?;
        u.path_segments_mut()
            .ok()?
            .pop_if_empty()
            .push(&format!("search={title}.json"));
        Some(u.into())
    }
    fn best(&self, bytes: &[u8]) -> Option<Hit> {
        let matches: Matches = serde_json::from_slice(bytes).ok()?;
        let title = normalize(&self.title);
        let mut hits = matches.metas.into_iter().filter(|h| {
            !h.name.trim().is_empty()
                && h.name.len() <= 256
                && !h.name.chars().any(char::is_control)
                && h.id.strip_prefix("tt").is_some_and(|id| {
                    (7..=10).contains(&id.len()) && id.bytes().all(|c| c.is_ascii_digit())
                })
                && (self.series || self.year.is_none() || self.year == h.year())
        });
        let first = hits.next()?;
        if normalize(&first.name) == title {
            return Some(first);
        }
        // A unique localized match with a matching year is also useful.
        let second = hits.next();
        if second.is_none() && self.year.is_some() && self.year == first.year() {
            return Some(first);
        }
        second
            .into_iter()
            .chain(hits)
            .find(|h| normalize(&h.name) == title)
    }
}

struct Entry {
    hit: Hit,
    image: Option<Arc<RenderImage>>,
}
struct Lookup {
    query: Query,
    replies: Sender<WebResponse>,
    result: Receiver<Option<Entry>>,
}
impl Lookup {
    fn start(query: Query, id: u64, url: String, commands: Sender<Command>) -> Self {
        let (replies, rx) = mpsc::channel();
        let (done, result) = mpsc::channel();
        let q = query.clone();
        thread::spawn(move || {
            let fetch = |url| -> Option<Vec<u8>> {
                commands
                    .send(Command::Fetch {
                        request: id,
                        url,
                        torrent: false,
                    })
                    .ok()?;
                let WebResponse::Data(data) = rx.recv_timeout(Duration::from_secs(36)).ok()? else {
                    return None;
                };
                BASE64_STANDARD.decode(data).ok()
            };
            let entry = fetch(url).and_then(|b| q.best(&b)).map(|hit| {
                // Never follow a URL returned by a third-party metadata service.
                let image = fetch(format!(
                    "https://images.metahub.space/background/medium/{}/img",
                    hit.id
                ))
                .and_then(|b| art::resized(b, 680, 382).ok());
                Entry { hit, image }
            });
            let _ = done.send(entry);
        });
        Self {
            query,
            replies,
            result,
        }
    }
}

#[derive(Default)]
pub struct Cinema {
    active: HashMap<u64, Lookup>,
    cache: HashMap<Query, Option<Entry>>,
    wanted: Vec<Query>,
    next: u64,
}
impl Cinema {
    pub fn cancel(&mut self) {
        self.active.clear();
        self.wanted.clear();
    }
    pub fn clear(&mut self, cx: &mut App) {
        self.cancel();
        for entry in self.cache.drain().filter_map(|(_, v)| v) {
            if let Some(image) = entry.image {
                cx.drop_image(image, None)
            }
        }
    }
    pub fn begin_frame(&mut self) {
        self.wanted.clear()
    }
    pub fn want(&mut self, clip: &Clip) {
        self.wanted.push(clip.query.clone())
    }
    pub fn title(&self, clip: &Clip) -> String {
        self.cache
            .get(&clip.query)
            .and_then(Option::as_ref)
            .map_or_else(|| clip.query.title.clone(), |e| e.hit.name.clone())
    }
    pub fn year(&self, clip: &Clip) -> Option<u16> {
        clip.query
            .year
            .or_else(|| self.cache.get(&clip.query)?.as_ref()?.hit.year())
    }
    pub fn image(&self, clip: &Clip) -> Option<Arc<RenderImage>> {
        self.cache.get(&clip.query)?.as_ref()?.image.clone()
    }
    pub fn reply(&self, id: u64) -> Option<&Sender<WebResponse>> {
        self.active.get(&id).map(|job| &job.replies)
    }
    pub fn poll(&mut self, commands: &Sender<Command>, cx: &mut App) -> bool {
        let mut changed = false;
        self.active.retain(|_, job| {
            match job.result.try_recv() {
                Err(TryRecvError::Empty) => return true,
                res => {
                    self.cache.insert(job.query.clone(), res.ok().flatten());
                    changed = true;
                }
            }
            false
        });
        // Keep only a small working set of decoded frames in the GPU atlas.
        while self.cache.len() > 42 {
            let Some(old) = self
                .cache
                .keys()
                .find(|q| !self.wanted.contains(q))
                .cloned()
            else {
                break;
            };
            if let Some(Some(Entry {
                image: Some(image), ..
            })) = self.cache.remove(&old)
            {
                cx.drop_image(image, None)
            }
        }
        for q in &self.wanted {
            if self.active.len() >= 2 {
                break;
            }
            if self.cache.contains_key(q) || self.active.values().any(|j| j.query == *q) {
                continue;
            }
            if let Some(url) = q.url() {
                self.next += 1;
                let id = (1 << 48) + self.next;
                self.active
                    .insert(id, Lookup::start(q.clone(), id, url, commands.clone()));
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str) -> Option<Clip> {
        Clip::from_object(&CloudObject {
            key: "Rottent/private/42.rottent-aes".into(),
            size: 32000,
            name: Some(name.into()),
        })
    }
    #[test]
    fn only_query_public_title() {
        let c = file("Private folder/[Group] Blade.Runner.2049.2017.2160p.FRENCH.mKv").unwrap();
        assert_eq!(c.query.title, "Blade Runner 2049");
        assert_eq!(c.query.year, Some(2017));
        assert_eq!(c.quality.as_deref(), Some("4K"));
        assert_eq!(
            c.query.url().as_deref(),
            Some(
                "https://v3-cinemeta.strem.io/catalog/movie/top/search=Blade%20Runner%202049.json"
            )
        );
        let e = file("Dossier/Severance.S02E03.1080p.mp4").unwrap();
        assert_eq!(e.episode.as_deref(), Some("S02E03"));
        assert!(
            e.query
                .url()
                .unwrap()
                .ends_with("/series/top/search=Severance.json")
        );
        assert_eq!(file("1917.2019.MOV").unwrap().query.title, "1917");
        assert!(file("dossier/fichier.txt").is_none());
        assert!(file("video.avi.rottent-aes").is_none());
        assert!(file("alice@example.org.mp4").unwrap().query.url().is_none());
    }
    #[test]
    fn match_year_and_reject_unrelated_results() {
        let q = file("Dune.2021.mp4").unwrap().query;
        let hits=br#"{"metas":[{"id":"tt0087182","name":"Dune","releaseInfo":"1984"},{"id":"tt1160419","name":"Dune","releaseInfo":"2021"}]}"#;
        assert_eq!(q.best(hits).unwrap().id, "tt1160419");
        assert!(file("Home Video.mov").unwrap().query.best(hits).is_none());
        assert!(
            q.best(br#"{"metas":[{"id":"//other.test","name":"Dune","releaseInfo":"2021"}]}"#)
                .is_none()
        );
    }
}
