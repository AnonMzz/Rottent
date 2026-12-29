use super::*;
use crate::search::local;
use gpui::RenderImage;
use std::collections::{HashMap, HashSet};
use url::Url;

const MAX_ACTIVE: usize = 3;
const CACHE_SIZE: usize = 48;

#[derive(Default)]
pub struct Posters {
    pub jobs: Vec<(Url, Job)>,
    wanted: Vec<(Url, usize)>,
    cache: HashMap<Url, (Arc<RenderImage>, u64)>,
    failed: HashSet<Url>,
    tick: u64,
}

impl Posters {
    pub fn cancel(&mut self) {
        self.jobs.clear();
        self.wanted.clear();
        self.failed.clear();
    }

    pub fn begin_frame(&mut self) {
        self.wanted.clear();
    }

    // Only the visible rows request images. Identical editions share a request,
    // a texture and any failed attempts before falling back to the next provider.
    pub fn for_hit(&mut self, hit: &Hit) -> Option<Arc<RenderImage>> {
        for picture in hit.media.pictures() {
            if let Some((image, tick)) = self.cache.get_mut(picture) {
                self.tick += 1;
                *tick = self.tick;
                return Some(image.clone());
            }
            if !self.failed.contains(picture) {
                self.wanted.push((picture.clone(), hit.source));
                break;
            }
        }
        None
    }

    pub(super) fn clear_cache(&mut self, window: &mut Window, cx: &mut App) {
        for (_, (image, _)) in self.cache.drain() {
            cx.drop_image(image, Some(window));
        }
    }

    pub(super) fn poll(
        &mut self,
        sources: &[Indexer],
        next_id: &mut u64,
        engine: Option<&Engine>,
        cx: &mut App,
    ) -> bool {
        let mut changed = false;
        for i in (0..self.jobs.len()).rev() {
            let result = self.jobs[i].1.result.try_recv();
            if matches!(result, Err(TryRecvError::Empty)) {
                continue;
            }
            let (key, _) = self.jobs.swap_remove(i);
            changed = true;
            if let Ok(Ok(Outcome::Picture(image))) = result {
                if self.cache.len() >= CACHE_SIZE
                    && let Some(oldest) = self
                        .cache
                        .iter()
                        .min_by_key(|(_, (_, tick))| *tick)
                        .map(|(k, _)| k.clone())
                    && let Some((old, _)) = self.cache.remove(&oldest)
                {
                    cx.drop_image(old, None);
                }
                self.tick += 1;
                self.cache.insert(key, (image, self.tick));
            } else {
                self.failed.insert(key);
            }
        }
        for (key, source) in &self.wanted {
            if self.jobs.len() >= MAX_ACTIVE {
                break;
            }
            if (!local(key) && !engine.is_some_and(|e| e.ready))
                || self.cache.contains_key(key)
                || self.failed.contains(key)
                || self.jobs.iter().any(|(k, _)| k == key)
            {
                continue;
            }
            *next_id += 1;
            let job = Job::spawn(
                *next_id,
                *source,
                sources[*source].clone(),
                Task::Picture(key.clone()),
                engine,
            );
            self.jobs.push((key.clone(), job));
        }
        changed
    }
}
