use parking_lot::Mutex;
use reqwest::header::HeaderMap;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A single GGG rate-limit window parsed from `X-Rate-Limit-Account` / `X-Rate-Limit-Account-State`.
#[derive(Debug, Clone)]
pub struct RateLimitWindow {
    pub max_hits: u32,
    pub period_secs: u64,
    pub server_hits: u32,
    /// Local timestamps of requests we sent inside this window to stay conservatively below `max_hits`.
    pub local_hits: VecDeque<Instant>,
}

#[derive(Debug, Clone, Default)]
pub struct QuotaSnapshot {
    pub rules: Vec<(u32, u32, u64)>, // (used, max, period_secs)
    pub waiting_secs: f32,
    pub pacing_reason: Option<String>,
    pub total_requests_sent: u64,
    pub total_429s: u64,
}

#[derive(Debug)]
struct LimiterInner {
    windows: Vec<RateLimitWindow>,
    blocked_until: Option<Instant>,
    pacing_until: Option<Instant>,
    pacing_reason: Option<String>,
    last_request_at: Option<Instant>,
    last_server_update: Option<Instant>,
    min_spacing: Duration,
    total_requests_sent: u64,
    total_429s: u64,
}

/// Dynamic GGG API rate-limit pacer that parses `X-Rate-Limit-Account`,
/// `X-Rate-Limit-Account-State`, `X-Rate-Limit-Ip`, `X-Rate-Limit-Ip-State`, and `Retry-After`
/// headers on every response so personal refreshes stay well below GGG's caps with zero 429 bursts.
#[derive(Clone, Debug)]
pub struct GggRateLimiter {
    inner: Arc<Mutex<LimiterInner>>,
}

impl Default for GggRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl GggRateLimiter {
    pub fn new() -> Self {
        // Conservative initial defaults matching GGG's character-window endpoints before the
        // first real response headers arrive and overwrite them with exact server limits.
        let defaults = vec![
            RateLimitWindow {
                max_hits: 15,
                period_secs: 10,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
            RateLimitWindow {
                max_hits: 40,
                period_secs: 60,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
        ];
        Self {
            inner: Arc::new(Mutex::new(LimiterInner {
                windows: defaults,
                blocked_until: None,
                pacing_until: None,
                pacing_reason: None,
                last_request_at: None,
                last_server_update: None,
                min_spacing: Duration::from_millis(850),
                total_requests_sent: 0,
                total_429s: 0,
            })),
        }
    }

    /// Dedicated conservative pacer for GGG Trade Search API (`POST /api/trade/search/...`),
    /// matching GGG's `5:10:60, 15:60:300, 30:300:1800` IP limits until real headers arrive.
    pub fn new_trade_search() -> Self {
        let defaults = vec![
            RateLimitWindow {
                max_hits: 5,
                period_secs: 10,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
            RateLimitWindow {
                max_hits: 15,
                period_secs: 60,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
            RateLimitWindow {
                max_hits: 30,
                period_secs: 300,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
        ];
        Self {
            inner: Arc::new(Mutex::new(LimiterInner {
                windows: defaults,
                blocked_until: None,
                pacing_until: None,
                pacing_reason: None,
                last_request_at: None,
                last_server_update: None,
                min_spacing: Duration::from_millis(2200),
                total_requests_sent: 0,
                total_429s: 0,
            })),
        }
    }

    /// Dedicated conservative pacer for GGG Trade Fetch API (`GET /api/trade/fetch/...`).
    pub fn new_trade_fetch() -> Self {
        let defaults = vec![
            RateLimitWindow {
                max_hits: 6,
                period_secs: 4,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
            RateLimitWindow {
                max_hits: 16,
                period_secs: 12,
                server_hits: 0,
                local_hits: VecDeque::new(),
            },
        ];
        Self {
            inner: Arc::new(Mutex::new(LimiterInner {
                windows: defaults,
                blocked_until: None,
                pacing_until: None,
                pacing_reason: None,
                last_request_at: None,
                last_server_update: None,
                min_spacing: Duration::from_millis(850),
                total_requests_sent: 0,
                total_429s: 0,
            })),
        }
    }

    /// Slow-mode cancellable wait: sleeps cleanly until any active 429 penalty or GGG rolling window
    /// expires, exposing live countdown seconds via `snapshot()`, and returning `false` immediately
    /// if `cancel` is triggered.
    pub async fn acquire_cancellable(&self, cancel: Option<&AtomicBool>) -> bool {
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                let mut g = self.inner.lock();
                g.pacing_until = None;
                g.pacing_reason = None;
                return false;
            }

            let sleep_dur = {
                let mut g = self.inner.lock();
                let now = Instant::now();
                let last_srv = g.last_server_update;

                let blocked_wait = if let Some(until) = g.blocked_until {
                    if until > now {
                        Some((until.duration_since(now), "GGG Retry-After cooldown".to_string()))
                    } else {
                        g.blocked_until = None;
                        None
                    }
                } else {
                    None
                };

                let chosen = blocked_wait.or_else(|| {
                    if let Some(last) = g.last_request_at {
                        let elapsed = now.saturating_duration_since(last);
                        if elapsed < g.min_spacing {
                            return Some((g.min_spacing - elapsed, String::new()));
                        }
                    }
                    let mut wait: Option<(Duration, String)> = None;
                    for win in &mut g.windows {
                        let cutoff = now
                            .checked_sub(Duration::from_secs(win.period_secs))
                            .unwrap_or(now);
                        while win.local_hits.front().is_some_and(|&t| t <= cutoff) {
                            win.local_hits.pop_front();
                        }
                        // Decay stale server_hits once the full rolling window has passed since the last response.
                        if last_srv.is_some_and(|t| {
                            now.saturating_duration_since(t) >= Duration::from_secs(win.period_secs)
                        }) {
                            win.server_hits = 0;
                        }
                        // Leave a 2-request safety buffer on larger windows (or 1 on tiny windows)
                        // so simultaneous trading/browser activity on the same account never trips 429.
                        let safety = if win.max_hits >= 10 { 2 } else { 1 };
                        let budget = win.max_hits.saturating_sub(safety).max(1);
                        let effective_used = (win.local_hits.len() as u32).max(win.server_hits);
                        if effective_used >= budget {
                            let release_wait = if win.local_hits.len() as u32 >= budget {
                                // We own the oldest hits in this rolling window -> exact expiry time.
                                win.local_hits
                                    .front()
                                    .map(|&oldest| {
                                        let release_at = oldest
                                            + Duration::from_secs(win.period_secs)
                                            + Duration::from_millis(350);
                                        release_at.saturating_duration_since(now)
                                    })
                                    .unwrap_or(Duration::from_secs(3))
                            } else {
                                // Older hits came from a prior session/browser: don't blindly sleep
                                // an entire 1800s window from our newest local hit; wait a bounded
                                // probe interval (up to 60s) and decay stale server_hits once elapsed.
                                let probe = Duration::from_secs(win.period_secs.min(60));
                                let waited = last_srv
                                    .map(|t| now.saturating_duration_since(t))
                                    .unwrap_or(Duration::ZERO);
                                if waited >= probe {
                                    win.server_hits = win.server_hits.saturating_sub(1);
                                    Duration::ZERO
                                } else {
                                    probe - waited
                                }
                            };
                            if release_wait.is_zero() {
                                continue;
                            }
                            let w = release_wait.max(Duration::from_millis(500));
                            let reason = format!("GGG {}s window", win.period_secs);
                            let replace = wait.as_ref().is_none_or(|(prev, _)| w > *prev);
                            if replace {
                                wait = Some((w, reason));
                            }
                        }
                    }
                    if wait.is_none() {
                        g.pacing_until = None;
                        g.pacing_reason = None;
                        g.last_request_at = Some(now);
                        g.total_requests_sent += 1;
                        for win in &mut g.windows {
                            win.local_hits.push_back(now);
                        }
                    }
                    wait
                });

                if let Some((dur, reason)) = chosen {
                    if dur >= Duration::from_millis(1200) && !reason.is_empty() {
                        g.pacing_until = Some(now + dur);
                        g.pacing_reason = Some(reason);
                    }
                    Some(dur)
                } else {
                    None
                }
            };

            match sleep_dur {
                Some(dur) => {
                    // Sleep in 250ms slices so cancellation is instant and idle CPU stays ~0%.
                    let step = dur.min(Duration::from_millis(250));
                    tokio::time::sleep(step).await;
                }
                None => return true,
            }
        }
    }

    /// Updates internal rate-limit rules and current hit counts from GGG HTTP response headers.
    pub fn record_response_headers(&self, headers: &HeaderMap, status_code: u16) {
        let now = Instant::now();
        let mut g = self.inner.lock();
        g.last_server_update = Some(now);
        g.pacing_until = None;
        g.pacing_reason = None;

        if status_code == 429 {
            g.total_429s += 1;
            let retry_secs = headers
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(15)
                .clamp(2, 300);
            let until = now + Duration::from_secs(retry_secs + 1);
            g.blocked_until = Some(g.blocked_until.map_or(until, |prev| prev.max(until)));
        }

        // Check both Account and IP rate-limit rules; merge the strictest windows.
        let mut parsed_windows: Vec<(u32, u64, u64, u32, u64)> = Vec::new();
        for (limit_hdr, state_hdr) in [
            ("x-rate-limit-account", "x-rate-limit-account-state"),
            ("x-rate-limit-ip", "x-rate-limit-ip-state"),
        ] {
            if let (Some(lim_s), Some(st_s)) = (
                headers.get(limit_hdr).and_then(|v| v.to_str().ok()),
                headers.get(state_hdr).and_then(|v| v.to_str().ok()),
            ) {
                let lims = parse_triplets(lim_s);
                let states = parse_triplets(st_s);
                for (lim, st) in lims.into_iter().zip(states) {
                    parsed_windows.push((lim.0, lim.1 as u64, lim.2 as u64, st.0, st.2 as u64));
                    if st.2 > 0 {
                        let until = now + Duration::from_secs(st.2 as u64 + 1);
                        g.blocked_until =
                            Some(g.blocked_until.map_or(until, |prev| prev.max(until)));
                    }
                }
            }
        }

        if !parsed_windows.is_empty() {
            let mut next_windows = Vec::with_capacity(parsed_windows.len());
            for (max_hits, period_secs, _penalty_secs, server_hits, _active_penalty_secs) in
                parsed_windows
            {
                let prev_hits = g
                    .windows
                    .iter()
                    .find(|w| w.period_secs == period_secs && w.max_hits == max_hits)
                    .map(|w| w.local_hits.clone())
                    .unwrap_or_default();
                next_windows.push(RateLimitWindow {
                    max_hits: max_hits.max(1),
                    period_secs: period_secs.max(1),
                    server_hits,
                    local_hits: prev_hits,
                });
            }
            g.windows = next_windows;
        }
    }

    pub fn snapshot(&self) -> QuotaSnapshot {
        let mut g = self.inner.lock();
        let now = Instant::now();
        let blocked_secs = g
            .blocked_until
            .and_then(|u| u.checked_duration_since(now))
            .map(|d| d.as_secs_f32())
            .unwrap_or(0.0);
        let pacing_secs = g
            .pacing_until
            .and_then(|u| u.checked_duration_since(now))
            .map(|d| d.as_secs_f32())
            .unwrap_or(0.0);
        let waiting_secs = blocked_secs.max(pacing_secs);
        let pacing_reason = if waiting_secs > 0.2 {
            g.pacing_reason
                .clone()
                .or_else(|| (blocked_secs > 0.0).then(|| "GGG cooldown".to_string()))
        } else {
            None
        };

        let last_req = g.last_request_at;
        let last_srv = g.last_server_update;
        let mut rules = Vec::new();
        for win in &mut g.windows {
            let cutoff = now
                .checked_sub(Duration::from_secs(win.period_secs))
                .unwrap_or(now);
            while win.local_hits.front().is_some_and(|&t| t <= cutoff) {
                win.local_hits.pop_front();
            }
            // Decay server_hits once the window has fully elapsed since the last server response
            let srv_expired = last_srv
                .or(last_req)
                .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_secs(win.period_secs));
            let used = if win.local_hits.is_empty() && srv_expired {
                0
            } else {
                (win.local_hits.len() as u32).max(if srv_expired { 0 } else { win.server_hits })
            };
            rules.push((used, win.max_hits, win.period_secs));
        }

        QuotaSnapshot {
            rules,
            waiting_secs,
            pacing_reason,
            total_requests_sent: g.total_requests_sent,
            total_429s: g.total_429s,
        }
    }
}

fn parse_triplets(raw: &str) -> Vec<(u32, u32, u32)> {
    raw.split(',')
        .filter_map(|chunk| {
            let mut it = chunk.trim().split(':');
            let a = it.next()?.trim().parse::<u32>().ok()?;
            let b = it.next()?.trim().parse::<u32>().ok()?;
            let c = it.next()?.trim().parse::<u32>().ok()?;
            Some((a, b, c))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn parses_ggg_rate_limit_headers_and_tracks_penalty() {
        let limiter = GggRateLimiter::new();
        let mut hdrs = HeaderMap::new();
        hdrs.insert(
            "x-rate-limit-account",
            HeaderValue::from_static("15:10:60,45:60:120"),
        );
        hdrs.insert(
            "x-rate-limit-account-state",
            HeaderValue::from_static("4:10:0,12:60:0"),
        );
        limiter.record_response_headers(&hdrs, 200);
        let snap = limiter.snapshot();
        assert_eq!(snap.rules, vec![(4, 15, 10), (12, 45, 60)]);
        assert_eq!(snap.waiting_secs, 0.0);
        assert_eq!(snap.total_429s, 0);

        let mut hdrs_429 = HeaderMap::new();
        hdrs_429.insert("retry-after", HeaderValue::from_static("8"));
        limiter.record_response_headers(&hdrs_429, 429);
        let snap2 = limiter.snapshot();
        assert_eq!(snap2.total_429s, 1);
        assert!(snap2.waiting_secs >= 7.0);
    }

    #[tokio::test]
    async fn cancellable_acquire_stops_immediately_when_cancelled() {
        let limiter = GggRateLimiter::new();
        let mut hdrs_429 = HeaderMap::new();
        hdrs_429.insert("retry-after", HeaderValue::from_static("45"));
        limiter.record_response_headers(&hdrs_429, 429);

        let cancel = AtomicBool::new(true);
        let t0 = Instant::now();
        let granted = limiter.acquire_cancellable(Some(&cancel)).await;
        assert!(!granted);
        assert!(t0.elapsed() < Duration::from_millis(200));
    }
}
