use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::io::SeekFrom;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{mpsc, oneshot};

const MINE_ENCAMPMENT_AREA_LEVEL: u32 = 34;

#[derive(Debug, Clone)]
pub struct ZoneEvent {
    pub zone_name: String,
    pub is_safe_zone: bool,
    #[allow(dead_code)]
    pub is_live: bool,
    #[allow(dead_code)]
    pub instance_seed: Option<u64>,
}

#[derive(Default)]
struct ZoneParserState {
    pending_generated_area: Option<(u32, String, Option<u64>)>,
    in_delve_camp: bool,
}

impl ZoneParserState {
    fn parse_line(&mut self, line: &str, is_live: bool) -> Option<ZoneEvent> {
        if let Some(gen) = parse_generating_area(line) {
            self.pending_generated_area = Some(gen);
            return None;
        }
        let raw_zone = parse_entered_zone(line)?;
        let pending = self.pending_generated_area.take();
        let instance_seed = pending.as_ref().and_then(|(_, _, seed)| *seed);
        let (zone_name, is_safe_zone, now_in_camp) =
            resolve_zone_entry(&raw_zone, pending, self.in_delve_camp);
        self.in_delve_camp = now_in_camp;
        Some(ZoneEvent {
            zone_name,
            is_safe_zone,
            is_live,
            instance_seed,
        })
    }
}

pub fn spawn_client_log_watcher(
    path: PathBuf,
    event_tx: mpsc::UnboundedSender<ZoneEvent>,
) -> oneshot::Sender<()> {
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        let Ok(mut file) = tokio::fs::File::open(&path).await else {
            return;
        };
        let Ok(meta) = file.metadata().await else {
            return;
        };
        let mut offset = meta.len();
        let mut parser = ZoneParserState::default();

        // Inspect last 512 KB of Client.txt to initialize current zone cleanly
        let tail_start = offset.saturating_sub(512 * 1024);
        if file.seek(SeekFrom::Start(tail_start)).await.is_ok() {
            let mut tail_bytes = Vec::new();
            if file.read_to_end(&mut tail_bytes).await.is_ok() {
                let text = String::from_utf8_lossy(&tail_bytes);
                let mut last_ev = None;
                for ln in text.lines() {
                    if let Some(ev) = parser.parse_line(ln.trim(), false) {
                        last_ev = Some(ev);
                    }
                }
                if let Some(ev) = last_ev {
                    let _ = event_tx.send(ev);
                }
            }
        }

        let (notify_tx, mut notify_rx) = mpsc::unbounded_channel::<()>();
        let mut watcher: Option<RecommendedWatcher> =
            notify::recommended_watcher(move |res: notify::Result<Event>| {
                if res.is_ok() {
                    let _ = notify_tx.send(());
                }
            })
            .ok();
        if let Some(w) = watcher.as_mut() {
            let _ = w.watch(&path, RecursiveMode::NonRecursive);
        }
        let fallback_ms = if watcher.is_some() { 5_000 } else { 1_000 };
        let mut fallback_tick = tokio::time::interval(Duration::from_millis(fallback_ms));
        let _keep_watcher_alive = watcher;

        let mut buf = vec![0u8; 32 * 1024];
        let mut partial = String::new();

        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                _ = notify_rx.recv() => {},
                _ = fallback_tick.tick() => {},
            }

            while notify_rx.try_recv().is_ok() {}

            if let Ok(m) = file.metadata().await {
                let len = m.len();
                if len == offset {
                    continue;
                }
                if len < offset {
                    offset = 0;
                    partial.clear();
                }
            }

            if file.seek(SeekFrom::Start(offset)).await.is_err() {
                continue;
            }

            loop {
                match file.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        offset += n as u64;
                        partial.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if let Some(last_nl) = partial.rfind('\n') {
                            let complete = &partial[..=last_nl];
                            for ln in complete.lines() {
                                if let Some(ev) = parser.parse_line(ln.trim(), true) {
                                    let _ = event_tx.send(ev);
                                }
                            }
                            partial.drain(..=last_nl);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    });

    stop_tx
}

pub fn parse_generating_area(line: &str) -> Option<(u32, String, Option<u64>)> {
    let marker = "] Generating level ";
    let idx = line.find(marker)?;
    let rest = &line[idx + marker.len()..];
    let (lvl_str, after_lvl) = rest.split_once(" area \"")?;
    let level: u32 = lvl_str.trim().parse().ok()?;
    let (area_id, tail) = after_lvl.split_once('"')?;
    if area_id.is_empty() {
        return None;
    }
    let seed = tail
        .split_once("with seed ")
        .and_then(|(_, s)| s.split_whitespace().next())
        .and_then(|digits| digits.parse::<u64>().ok());
    Some((level, area_id.to_string(), seed))
}

pub fn parse_entered_zone(line: &str) -> Option<String> {
    let marker = ": You have entered ";
    let idx = line.find(marker)?;
    let zone = line[idx + marker.len()..].trim().trim_end_matches('.');
    if zone.is_empty() {
        None
    } else {
        Some(zone.to_string())
    }
}

pub fn is_safe_zone_name(zone: &str) -> bool {
    let z = zone.trim().to_ascii_lowercase();
    if z.contains("hideout") || z.contains("guild") {
        return true;
    }
    matches!(
        z.as_str(),
        "lioneye's watch"
            | "the forest encampment"
            | "the sarn encampment"
            | "highgate"
            | "overseer's tower"
            | "the bridge encampment"
            | "oriath docks"
            | "oriath"
            | "karui shores"
            | "the rogue harbour"
            | "the menagerie"
            | "kingsmarch"
            | "aspirants' plaza"
            | "azurite mine"
            | "tane's laboratory"
    )
}

pub fn resolve_zone_entry(
    raw_zone: &str,
    pending_gen: Option<(u32, String, Option<u64>)>,
    was_in_delve_camp: bool,
) -> (String, bool, bool) {
    if raw_zone.eq_ignore_ascii_case("Azurite Mine") {
        if let Some((lvl, area_id, _)) = pending_gen {
            if area_id.eq_ignore_ascii_case("Delve_Main") {
                if lvl == MINE_ENCAMPMENT_AREA_LEVEL && !was_in_delve_camp {
                    return ("Azurite Mine (Camp)".to_string(), true, true);
                }
                return (format!("Azurite Mine (Delve Lv {lvl})"), false, false);
            }
        }
        return ("Azurite Mine (Camp)".to_string(), true, true);
    }
    let safe = is_safe_zone_name(raw_zone);
    (raw_zone.to_string(), safe, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_delve_camp_from_active_mine_and_maps() {
        let mut p = ZoneParserState::default();
        let ev1 = p
            .parse_line(
                "2026/12/04 17:42:37 [DEBUG Client 1] Generating level 34 area \"Delve_Main\" with seed 123",
                true,
            );
        assert!(ev1.is_none());
        let ev2 = p
            .parse_line(
                "2026/12/04 17:42:39 [INFO Client 1] : You have entered Azurite Mine.",
                true,
            )
            .unwrap();
        assert_eq!(ev2.zone_name, "Azurite Mine (Camp)");
        assert!(ev2.is_safe_zone);

        p.parse_line(
            "2026/12/04 17:42:51 [DEBUG Client 1] Generating level 83 area \"Delve_Main\" with seed 456",
            true,
        );
        let ev3 = p
            .parse_line(
                "2026/12/04 17:42:52 [INFO Client 1] : You have entered Azurite Mine.",
                true,
            )
            .unwrap();
        assert_eq!(ev3.zone_name, "Azurite Mine (Delve Lv 83)");
        assert!(!ev3.is_safe_zone);
        assert_eq!(ev3.instance_seed, Some(456));

        let ev4 = p
            .parse_line(
                "2026/12/04 17:50:00 [INFO Client 1] : You have entered Arcane Isle Hideout.",
                true,
            )
            .unwrap();
        assert!(ev4.is_safe_zone);
    }
}
