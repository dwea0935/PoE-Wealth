//! Shared `poedb.tw` and `poe2db.tw` item tooltip HTML fetcher, popup scorer, and mod sanitizer.

use anyhow::{Context, Result};
use poe_core::models::goal::{is_exchange_category, GoalDetailsPayload};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PoedbSite {
    Poe1,
    Poe2,
}

impl PoedbSite {
    fn base_url(self) -> &'static str {
        match self {
            Self::Poe1 => "https://poedb.tw/us/",
            Self::Poe2 => "https://poe2db.tw/us/",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Poe1 => "poedb",
            Self::Poe2 => "poe2db",
        }
    }
}

pub(super) async fn fetch_poedb_site_tooltip_by_slug(
    client: &reqwest::Client,
    site: PoedbSite,
    slug: &str,
    raw_category: &str,
    want_foulborn: bool,
    variant: &str,
) -> Result<PoedbTooltipData> {
    if slug.is_empty() {
        anyhow::bail!("Empty {} slug", site.label());
    }
    let url = format!("{}{}", site.base_url(), urlencoding::encode(slug));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("{} returned HTTP {}", site.label(), resp.status());
    }
    let html = resp.text().await?;
    parse_poedb_popup_html_for_category(&html, raw_category, want_foulborn, variant)
        .with_context(|| format!("No usable newItemPopup in {} HTML", site.label()))
}

#[derive(Default)]
pub(super) struct PoedbTooltipData {
    pub(super) icon: String,
    pub(super) base_type: String,
    pub(super) level_required: Option<u32>,
    pub(super) properties: Vec<String>,
    pub(super) implicit_mods: Vec<String>,
    pub(super) explicit_mods: Vec<String>,
    pub(super) mutated_mods: Vec<String>,
    pub(super) foulborn_replaced_mods: Vec<String>,
    pub(super) sec_descr: String,
    pub(super) corrupted: bool,
    pub(super) flavour_text: String,
    pub(super) description: String,
}

pub(super) fn poedb_candidate_slugs(name: &str, base_type: &str, raw_category: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |raw: &str| {
        let s = poedb_slug(raw);
        if !s.is_empty() && !out.iter().any(|x| x == &s) {
            out.push(s);
        }
    };

    if raw_category == "ScryingOrb" {
        push_unique("Scrying Orb");
        return out;
    }

    let trimmed = name.trim();
    if let Some(stripped) = trimmed
        .strip_prefix("Foulborn ")
        .or_else(|| trimmed.strip_prefix("foulborn "))
    {
        push_unique(stripped);
    }

    // Transfigured Vaal gems on poe.ninja: `"Vaal Ice Nova (Ice Nova of Deep Freeze)"`
    if matches!(raw_category, "SkillGem" | "ImbuedGem") {
        if let Some(open) = trimmed.find('(') {
            if let Some(close) = trimmed[open + 1..].find(')') {
                let inner = trimmed[open + 1..open + 1 + close].trim();
                let outer = trimmed[..open].trim();
                if !inner.is_empty() {
                    push_unique(inner);
                }
                if !outer.is_empty() {
                    push_unique(outer);
                }
            }
        }
    }

    // Incursion Temple rooms: `"Apex of Ascension (Tier 3)"` -> `"Apex of Ascension"`
    if raw_category == "IncursionTemple" {
        if let Some(open) = trimmed.find("(Tier") {
            push_unique(trimmed[..open].trim());
        }
        push_unique("Chronicle of Atzoatl");
    }

    // Conqueror / Guardian Maps: `"Drox Vaal Temple Map"` -> `"Vaal Temple Map"`
    if raw_category == "Map" && !base_type.is_empty() && !base_type.eq_ignore_ascii_case(trimmed) {
        push_unique(base_type);
    }

    if matches!(raw_category, "BlightedMap" | "BlightRavagedMap") {
        return out;
    }

    push_unique(trimmed);
    out
}

pub(super) fn poedb_slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.trim().chars() {
        match ch {
            ' ' => out.push('_'),
            '\'' | '\u{2019}' | ',' | '"' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Extracts every balanced `<div ... class="newItemPopup ...">...</div>` block in `html`
/// without ever bleeding across sibling popups or page tables below the tooltip.
fn extract_all_poedb_popups(html: &str) -> Vec<&str> {
    let mut popups = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = html[search_from..].find("class=\"newItemPopup") {
        let marker_pos = search_from + rel;
        let div_start = html[..marker_pos].rfind("<div").unwrap_or(marker_pos);
        let mut depth = 0i32;
        let mut pos = div_start;
        let mut found_end = None;
        while pos < html.len() {
            let next_open = html[pos..].find("<div").map(|i| pos + i);
            let next_close = html[pos..].find("</div>").map(|i| pos + i);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    pos = o + 4;
                }
                (_, Some(c)) => {
                    depth -= 1;
                    pos = c + 6;
                    if depth <= 0 {
                        found_end = Some(pos);
                        break;
                    }
                }
                _ => break,
            }
        }
        if let Some(end) = found_end {
            popups.push(&html[div_start..end]);
            search_from = end;
        } else {
            let fallback_end = html.floor_char_boundary(html.len().min(div_start + 4_500));
            popups.push(&html[div_start..fallback_end]);
            break;
        }
    }
    popups
}

fn score_poedb_popup(popup: &str, raw_category: &str) -> i32 {
    if popup.contains("id=\"craftPopup\"") || popup.contains("Crafting Project") {
        return -1000;
    }
    let header_slice = &popup[..popup.floor_char_boundary(popup.len().min(200))];
    let is_unique = header_slice.contains("UniquePopup");
    let is_gem = header_slice.contains("GemPopup");
    let is_currency = header_slice.contains("CurrencyPopup");
    let is_monster = header_slice.contains("monster");
    let is_normal = header_slice.contains("NormalPopup") && !is_monster;
    let is_normal_item = header_slice.contains("NormalItemPopup");
    let is_quest = header_slice.contains("QuestPopup");
    let is_asc = header_slice.contains("ascendancyPassivePopup");
    let is_magic = header_slice.contains("MagicPopup");

    if raw_category.starts_with("Unique") || raw_category == "ShrineBelt" {
        if is_unique {
            return 100;
        }
        if is_normal_item {
            return -50;
        }
        return 10;
    }
    if matches!(raw_category, "SkillGem" | "ImbuedGem") {
        if is_gem {
            return if popup.contains("class=\"property\"") {
                110
            } else {
                60
            };
        }
        return 10;
    }
    if raw_category == "Flask" {
        if is_gem {
            return -100;
        }
        return if is_normal { 100 } else { 20 };
    }
    if raw_category == "Corpse" {
        if is_normal {
            return 100;
        }
        return if is_monster { 30 } else { 10 };
    }
    if raw_category == "Invitation" {
        if is_normal && popup.contains("Misc Map Items") {
            return 100;
        }
        if is_quest {
            return 40;
        }
        return if is_normal { 80 } else { 10 };
    }
    if raw_category == "ForbiddenJewel" {
        return if is_asc { 100 } else { 10 };
    }
    if raw_category == "Beast" {
        return if is_monster { 100 } else { 10 };
    }
    if raw_category == "IncursionTemple" {
        return if is_magic || is_normal { 100 } else { 10 };
    }
    if is_exchange_category(raw_category) {
        if is_currency {
            return 100;
        }
        if is_normal {
            return 90;
        }
        return 10;
    }
    if is_unique {
        60
    } else if is_currency || is_normal {
        50
    } else if is_gem {
        40
    } else if is_normal_item {
        20
    } else {
        10
    }
}

fn is_poedb_internal_stat(raw_inner_html: &str, cleaned_text: &str) -> bool {
    let trim_html = raw_inner_html.trim();
    if trim_html.starts_with("<span class=\"secondary\">")
        || trim_html.starts_with("<span class='secondary'>")
    {
        return true;
    }
    let t = cleaned_text.trim();
    // Raw internal snake_case stat keys (e.g. `critical_strike_chance_+%`, `base_movement_velocity_+%`)
    if !t.contains(' ') && t.contains('_') && t.chars().any(|c| c.is_ascii_lowercase()) {
        return true;
    }
    // PoE 2 datamined internal/hidden/visual stat strings always start lowercase and end with `[<int>]`
    // (e.g. `local jewel effect base radius [1000]`, `unique blink sand [1]`, `mace fire skills are blue [1]`).
    if t.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && t.ends_with(']') {
        if let Some(open) = t.rfind('[') {
            let inside = t[open + 1..t.len() - 1].trim();
            if !inside.is_empty()
                && inside
                    .strip_prefix('-')
                    .unwrap_or(inside)
                    .chars()
                    .all(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

fn unwrap_poe_inline_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(']') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inside = &after_open[..close];
        if let Some((_, display)) = inside.split_once('|') {
            out.push_str(display.trim());
        } else {
            out.push('[');
            out.push_str(inside);
            out.push(']');
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_trailing_bracket_range(input: &str) -> &str {
    let t = input.trim();
    if t.ends_with(']') {
        if let Some(open) = t.rfind('[') {
            let inside = t[open + 1..t.len() - 1].trim();
            if !inside.is_empty()
                && inside
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | ' '))
                && inside.chars().any(|c| c.is_ascii_digit())
            {
                return t[..open].trim_end();
            }
        }
    }
    t
}

pub(super) fn clean_mod_line(line: &str) -> String {
    let mut s = unwrap_poe_inline_brackets(line.trim());
    if let Some(stripped) = s.strip_suffix("(Hidden)") {
        s = stripped.trim_end().to_string();
    }
    s = strip_trailing_bracket_range(&s).to_string();
    let t = s.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() > 2 && !t[1..t.len() - 1].contains('[') {
        s = t[1..t.len() - 1].trim().to_string();
    }
    // Normalize common PoE 2 datamined placeholder tokens cleanly
    let low = s.to_ascii_lowercase();
    match low.as_str() {
        "custom desecrated prefix" => return "Random Desecrated Prefix".to_string(),
        "custom desecrated suffix" => return "Random Desecrated Suffix".to_string(),
        "lich's desecrated prefix" => return "Lich's Desecrated Prefix".to_string(),
        "lich's desecrated suffix" => return "Lich's Desecrated Suffix".to_string(),
        "can gain 1 custom desecrated modifiers" => {
            return "Can gain 1 Custom Desecrated Modifier".to_string()
        }
        "2 random jewel modifiers" => return "Rolls 2 Random Jewel Modifiers".to_string(),
        "3 random socket modifiers" => return "Rolls 3 Random Socket Modifiers".to_string(),
        "random 1 keystone passive skill" => {
            return "Allocates 1 Random Keystone Passive Skill".to_string()
        }
        _ => {}
    }
    s = s
        .replace(
            "Spirit Of The [Azmeri Spirit]",
            "Spirit of a Random Azmeri Spirit",
        )
        .replace("[Azmeri Spirit]", "Random Azmeri Spirit")
        .replace("[Random Curse]", "Random Curse")
        .replace(
            "[Random socketable equipment type]",
            "Random Socketable Equipment Type",
        )
        .replace("(20-10)% less [random stat]", "(10-20)% less of a Random Stat")
        .replace("[random stat]", "Random Stat");
    s.trim().to_string()
}

fn extract_poedb_foulborn_mutations(html: &str, variant: &str) -> (Vec<String>, Vec<String>) {
    let Some(hdr) = html.find("Foulborn Uniques") else {
        return (Vec::new(), Vec::new());
    };
    let max_end = html.floor_char_boundary(html.len().min(hdr + 12_000));
    let section = &html[hdr..max_end];
    let sec_end = section
        .find("class=\"row row-cols-")
        .unwrap_or(section.len());
    let table = &section[..sec_end];

    let mut pairs: Vec<(String, String)> = Vec::new();
    let mut pos = 0usize;
    while let Some(tr_rel) = table[pos..].find("<tr") {
        let tr_start = pos + tr_rel;
        let Some(tr_end_rel) = table[tr_start..].find("</tr>") else {
            break;
        };
        let tr = &table[tr_start..tr_start + tr_end_rel];
        pos = tr_start + tr_end_rel + 5;
        if !tr.contains("mutatedMod") {
            continue;
        }
        let replaced = extract_div_blocks(tr, "class=\"explicitMod\">")
            .into_iter()
            .flat_map(split_html_lines)
            .next()
            .unwrap_or_default();
        let mutated = if let Some(m_idx) = tr.find("class=\"mutatedMod\"") {
            let after_marker = &tr[m_idx..];
            if let Some(gt) = after_marker.find('>') {
                let inner_start = m_idx + gt + 1;
                let mut depth = 1i32;
                let mut p = inner_start;
                let mut span_end = tr.len();
                while p < tr.len() {
                    let next_open = tr[p..].find("<span").map(|i| p + i);
                    let next_close = tr[p..].find("</span>").map(|i| p + i);
                    match (next_open, next_close) {
                        (Some(o), Some(c)) if o < c => {
                            depth += 1;
                            p = o + 5;
                        }
                        (_, Some(c)) => {
                            depth -= 1;
                            if depth <= 0 {
                                span_end = c;
                                break;
                            }
                            p = c + 7;
                        }
                        _ => break,
                    }
                }
                split_html_lines(&tr[inner_start..span_end])
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        if !mutated.is_empty() {
            pairs.push((replaced, mutated));
        }
    }

    if pairs.is_empty() {
        return (Vec::new(), Vec::new());
    }
    if pairs.len() == 1 {
        let (rep, mut_txt) = pairs.remove(0);
        let reps = if rep.is_empty() { Vec::new() } else { vec![rep] };
        return (reps, vec![mut_txt]);
    }
    // Multiple Foulborn variants exist on this unique (e.g. Fleshcrafter / Aegis Aurora):
    // match by variant keyword tokens when available.
    let var_tokens: Vec<String> = variant
        .split(',')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| t.len() >= 2)
        .collect();
    if !var_tokens.is_empty() {
        if let Some((rep, mut_txt)) = pairs.iter().max_by_key(|(_, m)| {
            let ml = m.to_ascii_lowercase();
            var_tokens.iter().filter(|t| ml.contains(t.as_str())).count()
        }) {
            let score = var_tokens
                .iter()
                .filter(|t| mut_txt.to_ascii_lowercase().contains(t.as_str()))
                .count();
            if score > 0 {
                let reps = if rep.is_empty() {
                    Vec::new()
                } else {
                    vec![rep.clone()]
                };
                return (reps, vec![mut_txt.clone()]);
            }
        }
    }
    let (rep, mut_txt) = pairs.remove(0);
    let reps = if rep.is_empty() { Vec::new() } else { vec![rep] };
    (reps, vec![mut_txt])
}

#[cfg(test)]
pub(super) fn parse_poedb_popup_html(html: &str) -> Option<PoedbTooltipData> {
    parse_poedb_popup_html_for_category(html, "", false, "")
}

pub(super) fn parse_poedb_popup_html_for_category(
    html: &str,
    raw_category: &str,
    is_foulborn: bool,
    variant: &str,
) -> Option<PoedbTooltipData> {
    let popups = extract_all_poedb_popups(html);
    let (_, popup) = popups
        .into_iter()
        .enumerate()
        .filter(|(_, p)| score_poedb_popup(p, raw_category) > -500)
        .max_by_key(|(idx, p)| {
            (
                score_poedb_popup(p, raw_category),
                p.contains("class=\"property\""),
                std::cmp::Reverse(*idx),
            )
        })?;

    let mut data = PoedbTooltipData::default();

    // Header title & base type (single-line popups only have `itemName typeLine` holding the name)
    let has_separate_name = popup.contains("<div class=\"itemName\">");
    if has_separate_name {
        if let Some(bt_idx) = popup.find("itemName typeLine") {
            if let Some(lc_rel) = popup[bt_idx..].find("class=\"lc\">") {
                let s = bt_idx + lc_rel + "class=\"lc\">".len();
                if let Some(e_rel) = popup[s..].find("</span>") {
                    data.base_type = clean_html_text(&popup[s..s + e_rel]);
                }
            }
        }
    }

    // Properties (skip synthetic PoEDB Quality preview and internal `id:` rows)
    for raw in extract_div_blocks(popup, "class=\"property\">") {
        let txt = clean_html_text(raw);
        let low = txt.to_ascii_lowercase();
        if !txt.is_empty()
            && !txt.starts_with("Quality:")
            && !low.starts_with("id:")
            && !low.starts_with("act:")
        {
            data.properties.push(txt);
        }
    }

    // Level requirement (supports PoE 1 `Requires Level 44`, `Requires Level (12-70)`,
    // and PoE 2 `Requires: Level 50`)
    for raw in extract_div_blocks(popup, "class=\"requirements\">") {
        let txt = clean_html_text(raw);
        let rest_opt = txt
            .split("Requires Level")
            .nth(1)
            .or_else(|| {
                txt.contains("Requires")
                    .then(|| txt.split("Level").nth(1))
                    .flatten()
            });
        if let Some(rest) = rest_opt {
            let trimmed = rest
                .trim()
                .trim_start_matches(':')
                .trim()
                .trim_start_matches('(');
            let digits: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(lv) = digits.parse::<u32>() {
                data.level_required = Some(lv);
            }
        }
    }

    // Secondary description (Skill Gem / Support Gem / Tincture innate description)
    for raw in extract_div_blocks(popup, "class=\"secDescrText\">") {
        let lines = split_html_lines(raw);
        let joined = lines.join("\n");
        if !joined.is_empty() {
            data.sec_descr = joined;
            break;
        }
    }

    // Implicit & utility modifiers (including single-quoted Flask `class='utilityMod'`,
    // skipping PoEDB internal datamined stats)
    for marker in [
        "class=\"implicitMod\">",
        "class='implicitMod'>",
        "class=\"utilityMod\">",
        "class='utilityMod'>",
    ] {
        for raw in extract_div_blocks(popup, marker) {
            for line in split_html_mod_lines(raw) {
                if !line.is_empty() && !is_poedb_internal_stat(raw, &line) {
                    data.implicit_mods.push(clean_mod_line(&line));
                }
            }
        }
    }

    // Explicit modifiers (skipping PoEDB internal datamined stats)
    for raw in extract_div_blocks(popup, "class=\"explicitMod\">") {
        for line in split_html_mod_lines(raw) {
            if !line.is_empty() && !is_poedb_internal_stat(raw, &line) {
                data.explicit_mods.push(clean_mod_line(&line));
            }
        }
    }

    // Corrupted indicator (e.g. The Adorned)
    if popup.contains("class=\"corrupted\"") {
        data.corrupted = true;
    }

    // Flavour text
    for raw in extract_div_blocks(popup, "class=\"FlavourText\">") {
        let lines = split_html_lines(raw);
        let joined = lines.join("\n");
        if !joined.is_empty() {
            data.flavour_text = joined;
            break;
        }
    }

    // Usage / helper description (e.g. Right click this item...)
    for raw in extract_div_blocks(popup, "class=\"default fst-italic\">") {
        let lines: Vec<String> = split_html_lines(raw)
            .into_iter()
            .filter(|l| !l.eq_ignore_ascii_case("Shift click to unstack."))
            .collect();
        if !lines.is_empty() {
            data.description = lines.join("\n");
            break;
        }
    }

    // Foulborn unique mutation table from base unique's PoEDB page
    if is_foulborn {
        let (reps, muts) = extract_poedb_foulborn_mutations(html, variant);
        data.foulborn_replaced_mods = reps;
        data.mutated_mods = muts;
    }

    // Fallback official WebP artwork from PoEDB (skip Hidden1x1 placeholder sprites)
    if let Some(img_idx) = html.find("class=\"itemboximage\"") {
        let end_img = html.floor_char_boundary(html.len().min(img_idx + 600));
        let after = &html[img_idx..end_img];
        if let Some(src_idx) = after.find("src=\"https://") {
            let s = src_idx + 5;
            if let Some(q) = after[s..].find('"') {
                let candidate = &after[s..s + q];
                if !candidate.contains("Hidden1x1") {
                    data.icon = candidate.to_string();
                }
            }
        }
    }

    Some(data)
}

pub(super) fn adapt_flask_count_mods(mods: &mut [String], variant: &str) {
    let head = variant.split(',').next().unwrap_or("").trim();
    let Some(num_str) = head.strip_suffix(" Flasks").map(str::trim) else {
        return;
    };
    let Ok(flask_n) = num_str.parse::<u32>() else {
        return;
    };
    if !(1..=5).contains(&flask_n) {
        return;
    }
    for m in mods.iter_mut() {
        for side in ["Leftmost", "Rightmost"] {
            for pat in [
                format!("{side} (2-4) Magic Utility Flasks"),
                format!("{side} 2 Magic Utility Flasks"),
                format!("{side} 3 Magic Utility Flasks"),
                format!("{side} 4 Magic Utility Flasks"),
            ] {
                if m.contains(&pat) {
                    *m = m.replace(&pat, &format!("{side} {flask_n} Magic Utility Flasks"));
                    break;
                }
            }
        }
    }
}

pub(super) fn apply_category_enrichment(
    payload: &mut GoalDetailsPayload,
    name: &str,
    variant: &str,
    raw_category: &str,
) {
    match raw_category {
        "ClusterJewel" => {
            if payload.properties.is_empty() {
                payload.properties.push("Cluster Jewel".to_string());
            }
            for part in variant.split(',').map(str::trim) {
                let low = part.to_ascii_lowercase();
                if let Some(n_str) = low.strip_suffix(" passives").map(str::trim) {
                    if let Ok(n) = n_str.parse::<u32>() {
                        payload
                            .enchant_mods
                            .push(format!("Adds {n} Passive Skills"));
                    }
                } else if let Ok(ilvl) = part.trim_end_matches('+').parse::<u32>() {
                    if ilvl >= 50 {
                        payload.properties.push(format!("Item Level: {ilvl}"));
                    }
                }
            }
            if !name.is_empty() {
                payload
                    .enchant_mods
                    .push(format!("Added Small Passive Skills grant: {name}"));
            }
            if payload.description.is_empty() {
                payload.description = "Place into an allocated Jewel Socket on the Passive Skill Tree. Added passives do not interact with jewel radiuses. Right click to remove from the Socket.".to_string();
            }
        }
        "ForbiddenJewel" => {
            let var_low = variant.to_ascii_lowercase();
            let (this_half, other_half) = if var_low.contains("forbidden flame") {
                ("Forbidden Flame", "Forbidden Flesh")
            } else if var_low.contains("forbidden flesh") {
                ("Forbidden Flesh", "Forbidden Flame")
            } else {
                ("Forbidden Jewel", "the matching Forbidden Jewel")
            };
            if payload.base_type.is_empty() {
                payload.base_type = this_half.to_string();
            } else if !payload.base_type.to_ascii_lowercase().contains("forbidden") {
                payload.base_type = format!("{this_half} ({})", payload.base_type);
            }
            if !payload.properties.iter().any(|p| p.starts_with("Limited To")) {
                payload.properties.insert(0, "Limited To: 1".to_string());
            }
            let alloc = format!(
                "Allocates {name} if you have the matching modifier on {other_half}"
            );
            if !payload
                .explicit_mods
                .iter()
                .any(|m| m.eq_ignore_ascii_case(&alloc))
            {
                payload.explicit_mods.insert(0, alloc);
            }
            if payload.description.is_empty() {
                payload.description = "Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.".to_string();
            }
        }
        "ImbuedGem" => {
            if !variant.is_empty() {
                payload
                    .enchant_mods
                    .push(format!("Imbued Support: {}", variant.trim()));
            }
        }
        "ScryingOrb" => {
            payload.base_type = "Scrying Orb".to_string();
            if !name.is_empty() && !name.eq_ignore_ascii_case("Scrying Orb") {
                payload
                    .enchant_mods
                    .push(format!("Scryed Map: {}", name.trim()));
            }
            if payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Scries a Map on your Atlas".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Right click on this item then left click on a Map on your Atlas to replace its Divination Card drops with those of the scryed Map.".to_string();
            }
        }
        "Viscera" => {
            if payload.properties.is_empty() {
                payload.properties.push("Viscera".to_string());
            }
            if payload.description.is_empty() {
                payload.description =
                    "Can be placed into a Viscera slot to grant its effects.".to_string();
            }
        }
        "Beast" => {
            if payload.base_type.contains('|') {
                let parts: Vec<&str> = payload.base_type.split('|').map(str::trim).collect();
                if payload.properties.is_empty() {
                    if let Some(&g) = parts.first().filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Genus: {g}"));
                    }
                    if let Some(&grp) = parts.get(1).filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Group: {grp}"));
                    }
                    if let Some(&fam) = parts.get(2).filter(|s| !s.is_empty()) {
                        payload.properties.push(format!("Family: {fam}"));
                    }
                }
                payload.base_type = "Bestiary Orb".to_string();
            } else if payload.base_type.is_empty() {
                payload.base_type = "Bestiary Orb".to_string();
            }
            if payload.description.is_empty() {
                payload.description = "Right-click to add this to your bestiary.".to_string();
            }
        }
        "ValdoMap" => {
            let trimmed_var = variant.trim();
            if !trimmed_var.is_empty() && !trimmed_var.eq_ignore_ascii_case("T0") {
                payload
                    .enchant_mods
                    .push(format!("Reward: {trimmed_var}"));
            }
            if payload.properties.is_empty() {
                payload.properties.push("Valdo's Puzzle Map".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Travel to this Map by using it in a personal Map Device. Maps can only be used once.".to_string();
            }
        }
        "Map" | "BlightedMap" | "BlightRavagedMap" => {
            if !payload.properties.iter().any(|p| p.starts_with("Map Tier:")) {
                if let Some(t_idx) = name.find("(Tier ") {
                    let digits: String = name[t_idx + 6..]
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if !digits.is_empty() {
                        payload.properties.push(format!("Map Tier: {digits}"));
                    }
                }
            }
            for boss in [
                "Drox",
                "Al-Hezmin",
                "Baran",
                "Veritania",
                "The Constrictor",
                "The Enslaver",
                "The Eradicator",
                "The Purifier",
            ] {
                if name.starts_with(boss) {
                    payload
                        .enchant_mods
                        .push(format!("Area is influenced by {boss}"));
                    break;
                }
            }
            if raw_category == "BlightedMap" && payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Area is infested with Fungal Growths".to_string());
                payload.explicit_mods.push(
                    "Map's Item Quantity Modifiers also affect Blight Chest count at 20% value"
                        .to_string(),
                );
            } else if raw_category == "BlightRavagedMap" && payload.explicit_mods.is_empty() {
                payload
                    .explicit_mods
                    .push("Area is infested with Fungal Growths".to_string());
                payload
                    .explicit_mods
                    .push("Blight-ravaged Map (up to 9 Oils can be Anointed)".to_string());
            }
            if payload.description.is_empty() {
                payload.description = "Travel to this Map by using it in a personal Map Device. Maps can only be used once.".to_string();
            }
        }
        "IncursionTemple" => {
            if payload.base_type.is_empty() {
                payload.base_type = "Chronicle of Atzoatl".to_string();
            }
            if payload.description.is_empty() {
                payload.description = "Open a portal to the Temple of Atzoatl by using this item in a personal Map Device.".to_string();
            }
        }
        "Invitation" if payload.description.is_empty() => {
            payload.description =
                "Open portals to this Boss encounter by using this item in a personal Map Device."
                    .to_string();
        }
        _ => {}
    }
}

pub(super) fn dedup_preserve_order(items: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::with_capacity(items.len());
    items.retain(|s| {
        let key = s.trim().to_ascii_lowercase();
        if key.is_empty() || seen.iter().any(|x| x == &key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

fn extract_div_blocks<'a>(html: &'a str, open_marker: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find(open_marker) {
        let content_start = pos + rel + open_marker.len();
        if let Some(close_rel) = html[content_start..].find("</div>") {
            out.push(&html[content_start..content_start + close_rel]);
            pos = content_start + close_rel + "</div>".len();
        } else {
            break;
        }
    }
    out
}

fn split_html_lines(raw: &str) -> Vec<String> {
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\n' {
            let line = clean_html_text(&raw[seg_start..i]);
            if !line.is_empty() {
                out.push(line);
            }
            i += 1;
            seg_start = i;
            continue;
        }
        if b == b'<' && i + 4 <= len {
            let rem = &bytes[i..];
            let br_len = if rem.starts_with(b"<br>") {
                Some(4)
            } else if rem.starts_with(b"<br/>") {
                Some(5)
            } else if rem.starts_with(b"<br />") {
                Some(6)
            } else {
                None
            };
            if let Some(bl) = br_len {
                let line = clean_html_text(&raw[seg_start..i]);
                if !line.is_empty() {
                    out.push(line);
                }
                i += bl;
                seg_start = i;
                continue;
            }
        }
        i += 1;
    }
    let line = clean_html_text(&raw[seg_start..len]);
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// Splits an HTML mod block on `<br/>`, joining mid-sentence continuation lines that begin with
/// a lowercase ASCII letter (e.g. `Yoke of Suffering` / `The Adorned`) back onto the preceding
/// mod line with a single space.
fn split_html_mod_lines(raw: &str) -> Vec<String> {
    let lines = split_html_lines(raw);
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        if let Some(prev) = out.last_mut() {
            if line.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && !prev.ends_with('.')
                && !prev.ends_with(':')
            {
                prev.push(' ');
                prev.push_str(&line);
                continue;
            }
        }
        out.push(line);
    }
    out
}

fn clean_html_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    let mut pending_space = false;
    let mut i = 0usize;
    let bytes = raw.as_bytes();
    let len = bytes.len();

    while i < len {
        let b = bytes[i];
        if in_tag {
            if b == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        if b == b'<' {
            in_tag = true;
            i += 1;
            continue;
        }
        let (ch, next_i) = if b == b'&' {
            let rest = &raw[i..];
            if rest.starts_with("&amp;") {
                ('&', i + 5)
            } else if rest.starts_with("&quot;") {
                ('"', i + 6)
            } else if rest.starts_with("&apos;") {
                ('\'', i + 6)
            } else if rest.starts_with("&#39;") {
                ('\'', i + 5)
            } else if rest.starts_with("&#x27;") {
                ('\'', i + 6)
            } else if rest.starts_with("&lt;") {
                ('<', i + 4)
            } else if rest.starts_with("&gt;") {
                ('>', i + 4)
            } else if rest.starts_with("&nbsp;") {
                (' ', i + 6)
            } else {
                ('&', i + 1)
            }
        } else {
            let c = raw[i..].chars().next().unwrap();
            (c, i + c.len_utf8())
        };
        i = next_i;

        let mapped = match ch {
            '\u{2014}' | '\u{2013}' => '-',
            '\r' => continue,
            c => c,
        };
        if mapped.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(mapped);
        }
    }
    out
}

