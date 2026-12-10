pub fn decode_base64_flex(input: &str) -> Option<Vec<u8>> {
    let mut vals: Vec<u8> = Vec::with_capacity(input.len());
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i + 1 < vals.len() {
        let b0 = vals[i];
        let b1 = vals[i + 1];
        out.push((b0 << 2) | (b1 >> 4));
        if i + 2 < vals.len() {
            let b2 = vals[i + 2];
            out.push((b1 << 4) | (b2 >> 2));
            if i + 3 < vals.len() {
                let b3 = vals[i + 3];
                out.push((b2 << 6) | b3);
            }
        }
        i += 4;
    }
    Some(out)
}

/// Decodes a GGG `web.poecdn.com/gen/image/<base64>/...` URL into its native game-client
/// full-resolution `cdn.poedb.tw` (`78px/slot`) or `cdn.poe2db.tw` (`108px/slot`) asset URL.
/// Returns `None` for non-GGG URLs or items with GGG-composited visual overlays
/// (`shaper`, `elder`, `foil`, `relic`, `mutated`, `synthesised`, `gd`, conqueror influences).
pub fn derive_native_hd_icon_url(url: &str) -> Option<(String, Option<(u32, u32)>)> {
    if !url.contains("web.poecdn.com") {
        return None;
    }
    let marker = "/gen/image/";
    let after = &url[url.find(marker)? + marker.len()..];
    let b64 = after.split('/').next()?;
    if b64.is_empty() || b64.len() > 2048 {
        return None;
    }
    let decoded = decode_base64_flex(b64)?;
    let root: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    let obj = root.as_array()?.get(2)?.as_object()?;

    // Keep GGG's composite PNG whenever special visual overlays/tints are baked in
    const COMPOSITE_FLAGS: &[&str] = &[
        "shaper",
        "elder",
        "relic",
        "foil",
        "mutated",
        "synthesised",
        "crusader",
        "redeemer",
        "hunter",
        "warlord",
        "gd",
        "stackSize",
    ];
    for flag in COMPOSITE_FLAGS {
        if let Some(v) = obj.get(*flag) {
            let active = v.as_bool().unwrap_or(false)
                || v.as_u64().is_some_and(|n| n > 0)
                || v.as_str().is_some_and(|s| !s.is_empty());
            if active {
                return None;
            }
        }
    }

    let art_path = obj.get("f")?.as_str()?.trim();
    if !art_path.starts_with("2DItems/")
        || art_path.contains("..")
        || !art_path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'))
    {
        return None;
    }

    let expected_grid = match (
        obj.get("w").and_then(|v| v.as_u64()),
        obj.get("h").and_then(|v| v.as_u64()),
    ) {
        (Some(w), Some(h)) if (1..=4).contains(&w) && (1..=4).contains(&h) => {
            Some((w as u32, h as u32))
        }
        _ => None,
    };

    let is_poe2 = obj
        .get("realm")
        .and_then(|v| v.as_str())
        .is_some_and(|r| r.eq_ignore_ascii_case("poe2"));
    let host = if is_poe2 {
        "https://cdn.poe2db.tw"
    } else {
        "https://cdn.poedb.tw"
    };
    Some((format!("{host}/image/Art/{art_path}.webp"), expected_grid))
}

/// Deterministic 64-bit FNV-1a hex key for an icon URL.
pub fn icon_cache_key(url: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
