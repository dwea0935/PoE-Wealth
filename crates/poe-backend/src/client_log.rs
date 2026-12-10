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

#[cfg(unix)]
fn metadata_file_id(meta: &std::fs::Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

fn drain_complete_utf8_lines(
    partial: &mut Vec<u8>,
    parser: &mut ZoneParserState,
    is_live: bool,
    event_tx: &mpsc::UnboundedSender<ZoneEvent>,
) {
    if let Some(last_nl) = partial.iter().rposition(|&b| b == b'\n') {
        let complete = String::from_utf8_lossy(&partial[..=last_nl]);
        for ln in complete.lines() {
            if let Some(ev) = parser.parse_line(ln.trim(), is_live) {
                let _ = event_tx.send(ev);
            }
        }
        partial.drain(..=last_nl);
    } else if partial.len() > 1024 * 1024 {
        partial.clear();
    }
}

const TAIL_WINDOW_BYTES: u64 = 512 * 1024;

struct OpenLog {
    file: tokio::fs::File,
    len: u64,
    #[cfg(unix)]
    file_id: (u64, u64),
}

async fn open_log_file(path: &std::path::Path) -> Option<OpenLog> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let meta = file.metadata().await.ok()?;
    Some(OpenLog {
        file,
        len: meta.len(),
        #[cfg(unix)]
        file_id: metadata_file_id(&meta),
    })
}

pub fn spawn_client_log_watcher(
    path: PathBuf,
    event_tx: mpsc::UnboundedSender<ZoneEvent>,
) -> oneshot::Sender<()> {
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        let mut parser = ZoneParserState::default();
        let mut file_opt: Option<tokio::fs::File> = None;
        let mut offset: u64 = 0;
        #[cfg(unix)]
        let mut file_id: Option<(u64, u64)> = None;

        // If Client.txt already exists at startup, inspect its last 512 KB to initialize current zone.
        if let Some(mut opened) = open_log_file(&path).await {
            offset = opened.len;
            #[cfg(unix)]
            {
                file_id = Some(opened.file_id);
            }
            let tail_start = offset.saturating_sub(TAIL_WINDOW_BYTES);
            if opened.file.seek(SeekFrom::Start(tail_start)).await.is_ok() {
                let mut tail_bytes = Vec::new();
                if opened.file.read_to_end(&mut tail_bytes).await.is_ok() {
                    let text = String::from_utf8_lossy(&tail_bytes);
                    if let Some(ev) = text
                        .lines()
                        .filter_map(|ln| parser.parse_line(ln.trim(), false))
                        .last()
                    {
                        let _ = event_tx.send(ev);
                    }
                }
            }
            file_opt = Some(opened.file);
        }

        let (notify_tx, notify_rx) = mpsc::unbounded_channel::<()>();
        let mut watcher: Option<RecommendedWatcher> =
            notify::recommended_watcher(move |res: notify::Result<Event>| {
                if res.is_ok() {
                    let _ = notify_tx.send(());
                }
            })
            .ok();
        let watch_target = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| path.clone());
        let watched_ok = watcher.as_mut().is_some_and(|w| {
            w.watch(&watch_target, RecursiveMode::NonRecursive).is_ok()
                || w.watch(&path, RecursiveMode::NonRecursive).is_ok()
        });
        let fallback_ms = if watched_ok { 5_000 } else { 1_000 };
        let mut fallback_tick = tokio::time::interval(Duration::from_millis(fallback_ms));
        fallback_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let _keep_watcher_alive = watcher;
        // If OS watcher setup failed, `notify_tx` was dropped; gating `notify_rx` prevents
        // `recv()` from immediately resolving to `None` in a tight 100% CPU busy-spin.
        let mut notify_rx = watched_ok.then_some(notify_rx);

        let mut buf = vec![0u8; 32 * 1024];
        let mut partial: Vec<u8> = Vec::new();

        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                msg = async {
                    match notify_rx.as_mut() {
                        Some(rx) => rx.recv().await,
                        None => std::future::pending().await,
                    }
                }, if notify_rx.is_some() => {
                    if msg.is_none() {
                        notify_rx = None;
                    }
                }
                _ = fallback_tick.tick() => {},
            }

            if let Some(rx) = notify_rx.as_mut() {
                while rx.try_recv().is_ok() {}
            }

            let Ok(path_meta) = tokio::fs::metadata(&path).await else {
                continue;
            };

            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut need_reopen = file_opt.is_none() || path_meta.len() < offset;
            #[cfg(unix)]
            if Some(metadata_file_id(&path_meta)) != file_id {
                need_reopen = true;
            }

            if need_reopen {
                let Some(opened) = open_log_file(&path).await else {
                    continue;
                };
                #[cfg(unix)]
                {
                    file_id = Some(opened.file_id);
                }
                offset = opened.len.saturating_sub(TAIL_WINDOW_BYTES);
                partial.clear();
                file_opt = Some(opened.file);
            } else if path_meta.len() == offset {
                continue;
            }

            let Some(file) = file_opt.as_mut() else {
                continue;
            };
            if file.seek(SeekFrom::Start(offset)).await.is_err() {
                file_opt = None;
                continue;
            }

            loop {
                match file.read(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        offset += n as u64;
                        partial.extend_from_slice(&buf[..n]);
                        drain_complete_utf8_lines(&mut partial, &mut parser, true, &event_tx);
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

    #[test]
    fn preserves_multibyte_utf8_across_chunk_boundaries() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut parser = ZoneParserState::default();
        let mut partial = Vec::new();

        // Split multi-byte UTF-8 zone name ("Château Hideout", 'â' = [0xC3, 0xA2]) mid-codepoint!
        let line = "2026/12/04 18:00:00 [INFO Client 1] : You have entered Château Hideout.\n";
        let bytes = line.as_bytes();
        let split_at = line.find('â').unwrap() + 1;
        assert!(!line.is_char_boundary(split_at));

        partial.extend_from_slice(&bytes[..split_at]);
        drain_complete_utf8_lines(&mut partial, &mut parser, true, &tx);
        assert!(rx.try_recv().is_err());

        partial.extend_from_slice(&bytes[split_at..]);
        drain_complete_utf8_lines(&mut partial, &mut parser, true, &tx);
        let ev = rx.try_recv().expect("zone event");
        assert_eq!(ev.zone_name, "Château Hideout");
        assert!(ev.is_safe_zone);
        assert!(partial.is_empty());
    }
}
