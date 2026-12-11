pub const POE2SCOUT_API_BASE: &str = "https://api.poe2scout.com";
pub const POEWEALTH_ECONOMY_API_BASE: &str = "https://poewealth.cc/api/economy/v1";

/// Converts a Path of Exile 1 or 2 league name into a canonical lowercase URL slug
/// matching `poewealth.cc/api/economy/v1/*/prices/{slug}` (e.g. `"Hardcore Covens"` -> `"hardcore-covens"`).
pub fn league_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_dash = true;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn is_private_league_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    for i in 0..bytes.len().saturating_sub(4) {
        if bytes[i] == b'('
            && bytes[i + 1].eq_ignore_ascii_case(&b'p')
            && bytes[i + 2].eq_ignore_ascii_case(&b'l')
            && bytes[i + 3].is_ascii_digit()
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn league_slug_canonicalizes_poe1_and_poe2_names() {
        assert_eq!(league_slug("Standard"), "standard");
        assert_eq!(league_slug("Hardcore Covens"), "hardcore-covens");
        assert_eq!(league_slug("Fate of the Vaal"), "fate-of-the-vaal");
        assert_eq!(league_slug("  HC Fate of the Vaal! "), "hc-fate-of-the-vaal");
        assert!(crate::app_info::USER_AGENT.contains("poewealth.cc"));
        assert!(crate::app_info::USER_AGENT.contains("dwea@poewealth.cc"));
        assert_eq!(crate::config::AppConfig::default().auto_price_refresh_mins, 15);
    }
}
