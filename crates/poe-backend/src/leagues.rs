//! Shared league classification and ranking helpers used across PoE 1 (`pricing`)
//! and PoE 2 (`poe2_api`, `poe2_pricing`).

pub use poe_core::league::is_private_league_name;

pub fn is_private_league(name: &str) -> bool {
    is_private_league_name(name)
}

pub fn permanent_league_rank(lc: &str) -> Option<u8> {
    match lc {
        "standard" => Some(0),
        "hardcore" => Some(1),
        "solo self-found" | "ssf standard" => Some(2),
        "hardcore ssf" | "hc ssf" | "hc ssf standard" | "hardcore solo self-found"
        | "ssf hardcore" => Some(3),
        "ruthless" | "ruthless standard" => Some(4),
        "hardcore ruthless" | "hc ruthless" | "hc ruthless standard" => Some(5),
        "ssf ruthless" | "ssf r" | "ssf ruthless standard" | "ssf r standard" => Some(6),
        "hardcore ssf ruthless" | "hc ssf ruthless" | "hc ssf r" | "hardcore ssf r" => Some(7),
        _ => None,
    }
}

pub fn is_permanent_poe2_league(league: &str) -> bool {
    let l = league.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "standard"
            | "hardcore"
            | "ssf standard"
            | "ssf hardcore"
            | "solo self-found"
            | "hardcore ssf"
    )
}

pub fn is_hardcore_league(lc: &str) -> bool {
    lc == "hardcore"
        || lc.starts_with("hardcore ")
        || lc.starts_with("hc ")
        || lc.contains(" hardcore")
        || lc.contains(" hc ")
}

pub fn is_ssf_league(lc: &str) -> bool {
    lc == "solo self-found"
        || lc.starts_with("ssf ")
        || lc.contains(" ssf")
        || lc.contains("solo self-found")
}

pub fn is_ruthless_league(lc: &str) -> bool {
    lc == "ruthless"
        || lc.starts_with("ruthless ")
        || lc.contains(" ruthless")
        || lc.contains(" r ")
        || lc.starts_with("ssf r ")
        || lc.starts_with("hc ssf r ")
}

pub fn is_void_league(lc: &str) -> bool {
    lc == "void" || lc.starts_with("void ") || lc.contains("(void)")
}

pub fn current_variation_subrank(lc: &str, cur_lc: &str) -> Option<u8> {
    if lc == cur_lc {
        return Some(0);
    }
    let suffix = format!(" {cur_lc}");
    let prefix = format!("{cur_lc} ");
    if !lc.ends_with(&suffix) && !lc.starts_with(&prefix) && !lc.contains(&suffix) {
        return None;
    }
    let hc = is_hardcore_league(lc);
    let ssf = is_ssf_league(lc);
    let ruth = is_ruthless_league(lc);
    let rank = match (ruth, ssf, hc) {
        (false, false, false) => 0,
        (false, false, true) => 1,
        (false, true, false) => 2,
        (false, true, true) => 3,
        (true, false, false) => 4,
        (true, false, true) => 5,
        (true, true, false) => 6,
        (true, true, true) => 7,
    };
    Some(rank)
}

pub fn detect_current_challenge_name(
    ninja_economy: &[String],
    official_active: &[String],
) -> Option<String> {
    for l in ninja_economy {
        let lc = l.trim().to_ascii_lowercase();
        if !lc.is_empty()
            && permanent_league_rank(&lc).is_none()
            && !is_hardcore_league(&lc)
            && !is_ssf_league(&lc)
            && !is_ruthless_league(&lc)
            && !is_private_league_name(l)
        {
            return Some(l.trim().to_string());
        }
    }
    for l in official_active {
        let lc = l.trim().to_ascii_lowercase();
        if !lc.is_empty()
            && permanent_league_rank(&lc).is_none()
            && !is_hardcore_league(&lc)
            && !is_ssf_league(&lc)
            && !is_ruthless_league(&lc)
            && !is_private_league_name(l)
            && !is_void_league(&lc)
        {
            return Some(l.trim().to_string());
        }
    }
    None
}
