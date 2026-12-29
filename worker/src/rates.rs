use crate::protocol::Peer;
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    time::Instant,
};

// The local engine's token bucket must hold a whole BitTorrent block.
// The S3 helpers can consume a 16 KiB block over several seconds instead.
pub fn download_shares(bps: u32, local: bool, uploads: u32) -> (u32, u32) {
    let local_bps = if local {
        (bps / (uploads + 1)).max(16 * 1024).min(bps)
    } else {
        0
    };
    (local_bps, (bps - local_bps) / uploads.max(1))
}

struct Sample {
    at: Instant,
    down: u64,
    up: u64,
}

#[derive(Default)]
pub struct RateBook(HashMap<SocketAddr, VecDeque<Sample>>);

impl RateBook {
    /// Four 750 ms intervals smooth out piece bursts. Actual monotonic elapsed
    /// time is used. A new connection has no rate until its second sample.
    pub fn update(
        &mut self,
        peers: impl Iterator<Item = (SocketAddr, u64, u64)>,
        at: Instant,
    ) -> Vec<Peer> {
        let mut current = HashMap::new();
        let peers = peers
            .map(|(address, down, up)| {
                let mut queue = self.0.remove(&address).unwrap_or_default();
                if queue.back().is_some_and(|s| s.down > down || s.up > up) {
                    queue.clear();
                }
                let rates = queue.front().and_then(|s| {
                    let elapsed = at.duration_since(s.at).as_secs_f64();
                    if elapsed < 0.01 {
                        return None;
                    }
                    Some((
                        ((down - s.down) as f64 / elapsed) as u64,
                        ((up - s.up) as f64 / elapsed) as u64,
                    ))
                });
                queue.push_back(Sample { at, down, up });
                if queue.len() > 4 {
                    queue.pop_front();
                }
                current.insert(address, queue);
                Peer {
                    address,
                    received: down,
                    download: rates.map(|r| r.0),
                    upload: rates.map(|r| r.1),
                }
            })
            .collect();
        self.0 = current;
        peers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_busy_cloud_queue_leaves_room_for_a_local_block() {
        let cap = 64 * 1024;
        for n in 1..=99 {
            let (local, remote) = download_shares(cap, true, n);
            assert!(local >= 16384 && remote > 0);
            assert!(local + n * remote <= cap);
            assert_eq!(download_shares(cap, false, n), (0, cap / n));
            assert_eq!(download_shares(0, true, n), (0, 0));
        }
        assert_eq!(download_shares(cap, true, 0).0, cap);
    }

    #[test]
    fn rates_follow_live_counters_and_reset_on_reconnect() {
        let mut book = RateBook::default();
        let start = Instant::now();
        let peer = "10.44.0.1:6881".parse().unwrap();
        let mut update = |ms, counters: Option<(u64, u64)>| {
            book.update(
                counters.into_iter().map(|(down, up)| (peer, down, up)),
                start + Duration::from_millis(ms),
            )
        };
        assert_eq!(update(0, Some((500, 300)))[0].download, None);
        let sample = &update(750, Some((2000, 1050)))[0];
        assert_eq!((sample.download, sample.upload), (Some(2000), Some(1000)));
        assert_eq!(update(1500, Some((2000, 1050)))[0].download, Some(1000));
        assert_eq!(update(2250, Some((0, 0)))[0].download, None);
        assert!(update(3000, None).is_empty());
        assert_eq!(update(3750, Some((5000, 0)))[0].download, None);
    }
}
