pub const POE2SCOUT_API_BASE: &str = "https://api.poe2scout.com";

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
