pub fn extract_mod_numbers(s: &str) -> Vec<f64> {
    let mut nums = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_signed = (bytes[i] == b'+' || bytes[i] == b'-')
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit();
        if bytes[i].is_ascii_digit() || is_signed {
            let start = i;
            if bytes[i] == b'+' || bytes[i] == b'-' {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if let Ok(v) = s[start..i].parse::<f64>() {
                nums.push(v);
            }
        } else {
            i += s[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    nums
}

pub fn is_voices_empty_passives_mod(lower: &str) -> bool {
    lower.contains("small passive skill")
        && (lower.contains("which grant nothing") || lower.contains("which grants nothing"))
}

pub fn extract_voices_passive_count(explicit_mods: &[String]) -> Option<u8> {
    for m in explicit_mods {
        let l = m.to_ascii_lowercase();
        if l.starts_with("adds ") && is_voices_empty_passives_mod(&l) {
            if let Some(n) = extract_mod_numbers(m).first() {
                let c = n.round() as i32;
                if matches!(c, 1 | 3 | 5 | 7) {
                    return Some(c as u8);
                }
            }
        }
    }
    None
}

/// Splits a Viscera display/base name (e.g. `"Greater Shaper's Head"` or `"Lesser Champion's Banner"`)
/// into the canonical GGG Trade API `query.type` (`"Shaper's Head"`, `"Champion's Banner"`) and
/// optional tier prefix for `query.term` (`Some("Greater")`, `Some("Lesser")`, or `None`).
pub fn split_viscera_trade_type(raw_name: &str) -> (&str, Option<&'static str>) {
    let trimmed = raw_name.trim();
    if let Some(rest) = trimmed.strip_prefix("Greater ") {
        (rest.trim(), Some("Greater"))
    } else if let Some(rest) = trimmed.strip_prefix("Lesser ") {
        (rest.trim(), Some("Lesser"))
    } else {
        (trimmed, None)
    }
}

pub fn friendly_slot_label(inventory_id: &str) -> &'static str {
    match inventory_id {
        "Weapon" | "Weapon2" => "Weapon",
        "Offhand" | "Offhand2" => "Offhand",
        "Helm" => "Helm",
        "BodyArmour" => "Body",
        "Gloves" => "Gloves",
        "Boots" => "Boots",
        "Belt" => "Belt",
        "Amulet" => "Amulet",
        "Ring" => "Ring 1",
        "Ring2" => "Ring 2",
        "Ring3" => "Ring 3",
        "Trinket" => "Trinket",
        "Flask" => "Flask",
        "VisceraHead" => "Head",
        "VisceraBody" => "Body",
        "VisceraArm" => "Arm",
        "VisceraLeg" => "Leg",
        "Viscera" => "Viscera",
        _ => "Jewel",
    }
}
