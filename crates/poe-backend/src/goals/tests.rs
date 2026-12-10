use super::*;
use super::poedb::{
    adapt_flask_count_mods, apply_category_enrichment, parse_poedb_popup_html,
    parse_poedb_popup_html_for_category, poedb_candidate_slugs,
};
use chrono::{Duration as ChronoDuration, Utc};

#[test]
fn estimates_farming_eta_from_recent_db_snapshots() {
    let now = Utc::now();
    let snaps = vec![
        NetWorthPoint {
            timestamp: now - ChronoDuration::minutes(120),
            total_chaos: 10_000.0,
            divine_chaos: 190.0,
            stash_chaos: 10_000.0,
            backpack_chaos: 0.0,
            item_count: 10,
        },
        NetWorthPoint {
            timestamp: now,
            total_chaos: 14_000.0,
            divine_chaos: 190.0,
            stash_chaos: 14_000.0,
            backpack_chaos: 0.0,
            item_count: 15,
        },
    ];
    let est = estimate_goal_eta(20_000.0, 14_000.0, &snaps, 0.0);
    assert!((est.chaos_per_hour.unwrap() - 2000.0).abs() < 1.0);
    assert!((est.eta_hours.unwrap() - 3.0).abs() < 0.05);
    assert_eq!(format_eta_hours(est.eta_hours.unwrap()), "~3h");
    assert!((est.progress_frac - 0.7).abs() < 0.01);
    assert_eq!(format_eta_hours(0.0), "Can buy now");

    // Short 3-minute snapshot span (+190c) must normalize over 1h (190 c/hr), NOT 3800 c/hr!
    let short_snaps = vec![
        NetWorthPoint {
            timestamp: now - ChronoDuration::minutes(3),
            total_chaos: 10_000.0,
            divine_chaos: 190.0,
            stash_chaos: 10_000.0,
            backpack_chaos: 0.0,
            item_count: 10,
        },
        NetWorthPoint {
            timestamp: now,
            total_chaos: 10_190.0,
            divine_chaos: 190.0,
            stash_chaos: 10_190.0,
            backpack_chaos: 0.0,
            item_count: 11,
        },
    ];
    let short_est = estimate_goal_eta(12_090.0, 10_190.0, &short_snaps, 0.0);
    assert!((short_est.chaos_per_hour.unwrap() - 190.0).abs() < 0.1);
    assert!((short_est.eta_hours.unwrap() - 10.0).abs() < 0.05);
    assert_eq!(short_est.basis, EtaBasis::SnapshotRate { count: 2 });

    // Flat/negative last-hour snapshots with 2+ intervals report NoRecentGain (not NeedSnapshots)
    let flat_snaps = vec![
        NetWorthPoint {
            timestamp: now - ChronoDuration::minutes(40),
            total_chaos: 10_000.0,
            divine_chaos: 190.0,
            stash_chaos: 10_000.0,
            backpack_chaos: 0.0,
            item_count: 10,
        },
        NetWorthPoint {
            timestamp: now,
            total_chaos: 9_980.0,
            divine_chaos: 190.0,
            stash_chaos: 9_980.0,
            backpack_chaos: 0.0,
            item_count: 10,
        },
    ];
    let flat_est = estimate_goal_eta(20_000.0, 9_980.0, &flat_snaps, 0.0);
    assert!(flat_est.eta_hours.is_none());
    assert_eq!(flat_est.basis, EtaBasis::NoRecentGain);

    let single_est = estimate_goal_eta(20_000.0, 9_980.0, &flat_snaps[..1], 0.0);
    assert!(single_est.eta_hours.is_none());
    assert_eq!(single_est.basis, EtaBasis::NeedSnapshots);
}

#[test]
fn parses_poedb_popup_for_uniques_currencies_and_div_cards() {
    let mirror_html = r#"
    <div class="newItemPopup CurrencyPopup  ">
      <div class="itemHeader singleLine">
        <div class="itemName typeLine"><span class="lc">Mirror of Kalandra</span></div>
      </div>
      <div class="content">
        <div class="Stats">
          <div class="property">Stackable Currency</div><div class="property">Stack Size: <span class='colourDefault'>1 / 10</span></div><div class="separator"></div><div class="explicitMod">Creates a mirrored copy of an item</div>
        </div>
        <div class="separator"></div>
        <div class="default fst-italic">
          Right click this item then left click an equipable non-unique item to apply it. Mirrored copies cannot be modified.
          Shift click to unstack.
        </div>
      </div>
    </div>
    <div class="itemboximage"><img src="https://cdn.poedb.tw/image/Art/2DItems/Currency/CurrencyDuplicate.webp"/></div>
    "#;
    let m = parse_poedb_popup_html(mirror_html).expect("parse mirror");
    assert_eq!(m.properties, vec!["Stackable Currency", "Stack Size: 1 / 10"]);
    assert_eq!(m.explicit_mods, vec!["Creates a mirrored copy of an item"]);
    assert!(m.description.contains("Right click this item"));
    assert!(!m.description.contains("Shift click"));
    assert!(m.icon.ends_with("CurrencyDuplicate.webp"));

    let mb_html = r#"
    <div class="newItemPopup UniquePopup  ">
      <div class="itemHeader doubleLine">
        <div class="itemName"><span class="lc">Mageblood</span></div>
        <div class="itemName typeLine"><span class="lc">Heavy Belt</span></div>
      </div>
      <div class="content">
        <div class="Stats">
          <div class="property">Belts</div>
          <div class="requirements">Requires Level <span class="colourDefault">44</span></div>
          <div class="implicitMod"><span class='mod-value'>+(25<span class="ndash">—</span>35)</span> to Strength</div>
          <div class="explicitMod">Magic Utility Flasks cannot be Used</div>
          <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
        </div>
        <div class="FlavourText">Rivers of power course through your veins.</div>
      </div>
    </div>
    "#;
    let mb = parse_poedb_popup_html(mb_html).expect("parse mageblood");
    assert_eq!(mb.base_type, "Heavy Belt");
    assert_eq!(mb.level_required, Some(44));
    assert_eq!(mb.implicit_mods, vec!["+(25-35) to Strength"]);
    assert_eq!(mb.explicit_mods.len(), 2);
    assert_eq!(mb.flavour_text, "Rivers of power course through your veins.");

    // Regression test: multi-byte UTF-8 characters (`—` = 3 bytes) straddling byte 600 & 12,000 must never panic
    let mut padded = String::from("<div class=\"newItemPopup UniquePopup\"><div class=\"itemName\"><span class=\"lc\">Mageblood</span></div><div class=\"itemName typeLine\"><span class=\"lc\">Heavy Belt</span></div></div><div class=\"itemboximage\">");
    while padded.len() < 12_050 {
        padded.push('—');
    }
    let parsed_padded = parse_poedb_popup_html(&padded).expect("multibyte boundary safe");
    assert_eq!(parsed_padded.base_type, "Heavy Belt");
}

#[test]
fn parses_foulborn_multi_popup_gems_corrupted_and_filters_internal_poedb_stats() {
    // 1. Mageblood page with Foulborn Uniques table underneath must NOT duplicate Leftmost mod
    //    on normal Mageblood, AND must extract Foulborn Rightmost mutated mod when is_foulborn=true!
    let mb_with_foulborn = r#"
    <div class="newItemPopup UniquePopup  ">
      <div class="itemHeader doubleLine">
        <div class="itemName"><span class="lc">Mageblood</span></div>
        <div class="itemName typeLine"><span class="lc">Heavy Belt</span></div>
      </div>
      <div class="content">
        <div class="Stats">
          <div class="property">Belts</div>
          <div class="requirements">Requires Level <span class="colourDefault">44</span></div>
          <div class="implicitMod">+(25-35) to Strength</div>
          <div class="explicitMod">Magic Utility Flasks cannot be Used</div>
          <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
        </div>
        <div class="FlavourText">Rivers of power course through your veins.</div>
      </div>
    </div>
    <div class="card mb-2">
      <h5 class="card-header">Foulborn Uniques /1 </h5>
      <table><tbody><tr><td>
        <div class="explicitMod">Leftmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div>
        <div><span class="mutatedMod"><div>Rightmost <span class='mod-value'>(2<span class="ndash">—</span>4)</span> Magic Utility Flasks constantly apply their Flask Effects to you</div></span></div>
      </td></tr></tbody></table>
    </div>
    "#;
    let normal_mb = parse_poedb_popup_html_for_category(
        mb_with_foulborn,
        "UniqueAccessory",
        false,
        "5 Flasks, Heavy Belt",
    )
    .expect("normal mageblood");
    assert_eq!(normal_mb.explicit_mods.len(), 2, "must not scrape Foulborn table into normal popup");
    assert!(normal_mb.mutated_mods.is_empty());

    let mut foulborn_mb = parse_poedb_popup_html_for_category(
        mb_with_foulborn,
        "UniqueAccessory",
        true,
        "5 Flasks, Heavy Belt",
    )
    .expect("foulborn mageblood");
    assert_eq!(
        foulborn_mb.foulborn_replaced_mods,
        vec!["Leftmost (2-4) Magic Utility Flasks constantly apply their Flask Effects to you"]
    );
    adapt_flask_count_mods(&mut foulborn_mb.mutated_mods, "5 Flasks, Heavy Belt");
    assert_eq!(
        foulborn_mb.mutated_mods,
        vec!["Rightmost 5 Magic Utility Flasks constantly apply their Flask Effects to you"]
    );

    // 2. Multi-popup pages: Diamond Flask skips GemPopup buff; Screaming Invitation skips craftPopup;
    //    Cortex picks UniquePopup over NormalItemPopup.
    let flask_html = r#"
    <div class="newItemPopup GemPopup  "><div class="content"><div class="Stats"><div class="secDescrText">Buff</div><div class="explicitMod">critical_strike_chance_+%</div></div></div></div>
    <div class="newItemPopup NormalPopup  "><div class="content"><div class="Stats"><div class="property">Utility Flasks</div><div class="property">Lasts 6 Seconds</div><div class="explicitMod">100% increased Global Critical Strike Chance</div></div></div></div>
    "#;
    let fl = parse_poedb_popup_html_for_category(flask_html, "Flask", false, "85+")
        .expect("diamond flask");
    assert_eq!(fl.properties, vec!["Utility Flasks", "Lasts 6 Seconds"]);
    assert_eq!(
        fl.explicit_mods,
        vec!["100% increased Global Critical Strike Chance"]
    );

    let inv_html = r#"
    <div id="craftPopup" class="newItemPopup normalPopup  "><div class="itemName typeLine"><span class="lc">Crafting Project</span></div></div>
    <div class="newItemPopup NormalPopup  "><div class="content"><div class="Stats"><div class="property">Misc Map Items</div><div class="property">Area Level: 84</div></div><div class="default fst-italic">Open portals to The Eater of Worlds.</div></div></div>
    "#;
    let inv = parse_poedb_popup_html_for_category(inv_html, "Invitation", false, "")
        .expect("screaming invitation");
    assert_eq!(inv.properties, vec!["Misc Map Items", "Area Level: 84"]);
    assert!(inv.description.contains("Eater of Worlds"));

    // 3. Tabula Rasa filters internal `<span class="secondary">` stats and cleans `[Six Linked]`
    let tabula_html = r#"
    <div class="newItemPopup UniquePopup  ">
      <div class="itemHeader doubleLine"><div class="itemName"><span class="lc">Tabula Rasa</span></div><div class="itemName typeLine"><span class="lc">Simple Robe</span></div></div>
      <div class="content"><div class="Stats">
        <div class="property">Body Armours</div>
        <div class="explicitMod"><span class="secondary">local six linked white sockets [1]</span></div>
        <div class="explicitMod">[Six Linked]</div>
        <div class="explicitMod">[Sockets are White]</div>
      </div></div>
    </div>
    "#;
    let tab = parse_poedb_popup_html_for_category(tabula_html, "UniqueArmour", false, "")
        .expect("tabula");
    assert_eq!(tab.explicit_mods, vec!["Six Linked", "Sockets are White"]);

    // 4. Skill Gem secDescrText & The Adorned corrupted flag
    let gem_html = r#"
    <div class="newItemPopup GemPopup  ">
      <div class="content"><div class="Stats">
        <div class="property">Spell, AoE, Chaos</div>
        <div class="requirements">Requires Level (12-70)</div>
        <div class="secDescrText">Releases a delayed burst of chaos and lightning damage.</div>
        <div class="explicitMod">Deals 22 to 440 Chaos Damage</div>
        <div class="corrupted">Corrupted</div>
      </div></div>
    </div>
    "#;
    let gem = parse_poedb_popup_html_for_category(gem_html, "SkillGem", false, "21/23c")
        .expect("skill gem");
    assert_eq!(gem.level_required, Some(12));
    assert!(gem.sec_descr.contains("delayed burst"));
    assert!(gem.corrupted);

    // 5. Category synthesis & candidate slugs across all special categories
    assert!(is_exchange_category("Astrolabe"));
    assert!(is_exchange_category("Thread"));
    assert_eq!(
        poedb_candidate_slugs("Foulborn Mageblood", "Heavy Belt", "UniqueAccessory"),
        vec!["Mageblood", "Foulborn_Mageblood"]
    );
    assert_eq!(
        poedb_candidate_slugs(
            "Vaal Ice Nova (Ice Nova of Deep Freeze)",
            "",
            "SkillGem"
        )[0],
        "Ice_Nova_of_Deep_Freeze"
    );
    assert_eq!(
        poedb_candidate_slugs("Defiled Cathedral", "Scrying Orb", "ScryingOrb"),
        vec!["Scrying_Orb"]
    );

    let mut cj = GoalDetailsPayload {
        icon: String::new(),
        base_type: "Small Cluster Jewel".to_string(),
        level_required: None,
        item_class: 2,
        properties: Vec::new(),
        enchant_mods: Vec::new(),
        implicit_mods: Vec::new(),
        explicit_mods: Vec::new(),
        mutated_mods: Vec::new(),
        sec_descr: String::new(),
        corrupted: false,
        flavour_text: String::new(),
        description: String::new(),
        tooltip_rev: GOAL_TOOLTIP_REV,
        listing_count: 0,
        last_unit_chaos: 500.0,
        history: Vec::new(),
    };
    apply_category_enrichment(
        &mut cj,
        "6% increased Mana Reservation Efficiency of Skills",
        "3 passives, 84",
        "ClusterJewel",
    );
    assert!(cj.properties.iter().any(|p| p == "Item Level: 84"));
    assert!(cj.enchant_mods.iter().any(|m| m == "Adds 3 Passive Skills"));
    assert!(cj
        .enchant_mods
        .iter()
        .any(|m| m.contains("Mana Reservation Efficiency")));
    assert!(cj.description.contains("Passive Skill Tree"));
}

#[test]
fn canonical_item_class_matches_every_poe_item_type_including_foil_uniques() {
    // Death's Door / Foil / Foulborn uniques (`itemClass: 10` in poe.ninja) must resolve to Unique (`3`)
    assert_eq!(canonical_item_class("UniqueArmour", Some(10)), 3);
    assert_eq!(canonical_item_class("UniqueAccessory", Some(9)), 3);
    assert_eq!(canonical_item_class("UniqueWeapon", Some(3)), 3);
    assert_eq!(canonical_item_class("UniqueMap", Some(10)), 3);
    assert_eq!(canonical_item_class("ForbiddenJewel", None), 3);
    // Skill Gems & Imbued Gems -> Gem (`4`)
    assert_eq!(canonical_item_class("SkillGem", None), 4);
    assert_eq!(canonical_item_class("ImbuedGem", Some(5)), 4);
    // Divination Cards -> DivCard (`6`), Viscera -> Viscera (`15`)
    assert_eq!(canonical_item_class("DivinationCard", None), 6);
    assert_eq!(canonical_item_class("Viscera", None), 15);
    assert_eq!(canonical_item_class("Viscera", Some(15)), 15);
    // Valdo's Maps, Cluster Jewels, Beasts -> Rare (`2`)
    assert_eq!(canonical_item_class("ValdoMap", None), 2);
    assert_eq!(canonical_item_class("ClusterJewel", None), 2);
    // Standard Maps / Blighted / Invitations -> Normal (`0`) unless reported Magic/Rare/Unique
    assert_eq!(canonical_item_class("Map", None), 0);
    assert_eq!(canonical_item_class("BlightedMap", None), 0);
    assert_eq!(canonical_item_class("Map", Some(2)), 2);
    // Currencies & Exchange stackables -> Currency (`5`)
    assert_eq!(canonical_item_class("Currency", None), 5);
    assert_eq!(canonical_item_class("Fragment", None), 5);
    assert_eq!(canonical_item_class("Scarab", None), 5);
    // PoE 2 exchange & gem categories
    assert_eq!(canonical_item_class("Soul Core", None), 5);
    assert_eq!(canonical_item_class("Uncut Gem", None), 4);
    assert_eq!(canonical_item_class("Lineage Support", None), 4);
}

#[test]
fn parses_poe2_exchange_details_history_and_poe2db_item_popups() {
    let hist_json = r#"{
        "pairs": [
            {
                "id": "divine",
                "rate": 0.5,
                "history": [
                    {"timestamp": "2026-12-08T00:00:00Z", "rate": 0.50, "volumePrimaryValue": 42.0},
                    {"timestamp": "2026-12-06T00:00:00Z", "rate": 0.40, "volumePrimaryValue": 31.0}
                ]
            }
        ]
    }"#;
    let pts = parse_poe2_exchange_details_history(hist_json, 1000.0);
    assert_eq!(pts.len(), 2);
    // Sorted chronologically (Dec 6 then Dec 8) and converted to Exalted Orbs
    assert!((pts[0].chaos_value - 400.0).abs() < 0.01);
    assert!((pts[1].chaos_value - 500.0).abs() < 0.01);
    assert_eq!(pts[1].listing_count, 42);

    let scout_daily = r#"{
        "DailyStats": [
            {"Time": "2026-12-07", "Close": 81976.0, "Average": 81000.0, "Volume": 4537},
            {"Time": "2026-11-08", "Close": 79232.0, "Average": 79000.0, "Volume": 7075}
        ]
    }"#;
    let scout_pts = parse_poe2scout_daily_stats_history(scout_daily, 2.0);
    assert_eq!(scout_pts.len(), 2);
    assert!((scout_pts[0].chaos_value - 158_464.0).abs() < 0.1);
    assert!((scout_pts[1].chaos_value - 163_952.0).abs() < 0.1);
    assert_eq!(scout_pts[1].listing_count, 4537);

    let scout_raw = r#"{
        "PriceHistory": [
            {"Price": 14277.0, "Time": "2026-12-07T01:27:53Z", "Quantity": 1124},
            {"Price": 14318.0, "Time": "2026-12-06T19:27:53Z", "Quantity": 1116}
        ]
    }"#;
    let raw_pts = parse_poe2scout_item_history(scout_raw, 1.0);
    assert_eq!(raw_pts.len(), 2);
    assert!((raw_pts[0].chaos_value - 14318.0).abs() < 0.1);
    assert!((raw_pts[1].chaos_value - 14277.0).abs() < 0.1);
    assert_eq!(raw_pts[1].listing_count, 1124);

    let poe2db_html = r#"
    <div class="newItemPopup CurrencyPopup item-popup--poe2">
        <div class="itemHeader singleLine">
            <div class="itemName typeLine"><span class="lc">Soul Core of Azcapa</span></div>
        </div>
        <div class="content">
            <div class="Stats">
                <div class="property">Soul Core</div>
                <div class="property">Stack Size: <span class="colourDefault">1 / 10</span></div>
                <div class="separator"></div>
                <div class="implicitMod">Martial Weapon: <span class="mod-value">+15</span> to Spirit</div>
                <div class="implicitMod">Gloves: <span class="mod-value">10</span>% increased Quantity of Gold Dropped by Slain Enemies</div>
            </div>
            <div class="separator"></div>
            <div class="default fst-italic">Place into an empty Rune Socket to apply its bonus.</div>
        </div>
    </div>
    <div class="itemboximage"><img src="https://cdn.poe2db.tw/image/Art/2DItems/Currency/SoulCoreAzcapa.webp"/></div>
    "#;
    let tip = parse_poedb_popup_html_for_category(poe2db_html, "Soul Core", false, "")
        .expect("poe2db Soul Core popup must parse cleanly");
    assert!(tip.properties.iter().any(|p| p.contains("Stack Size")));
    assert_eq!(tip.implicit_mods.len(), 2);
    assert!(tip.implicit_mods[0].contains("+15 to Spirit"));
    assert!(tip.description.contains("Rune Socket"));
}

#[test]
fn poe2_mageblood_affix_codec_and_trade2_query_and_price_parser_work() {
    let slots = [
        Some("Quicksilver"),
        Some("Silver"),
        Some("Quicksilver"),
        None,
    ];
    let variant = format_poe2_mageblood_variant(&slots);
    assert_eq!(variant, "2x Quicksilver, Silver");
    assert_eq!(poe2_mageblood_duplicate_count(&slots), 1);

    let parsed = parse_poe2_mageblood_slots(&variant);
    assert_eq!(
        parsed,
        [
            Some("Quicksilver"),
            Some("Quicksilver"),
            Some("Silver"),
            None
        ]
    );

    let q = build_poe2_mageblood_trade_query(&parsed);
    assert_eq!(q["query"]["name"], "Mageblood");
    assert_eq!(q["query"]["type"], "Utility Belt");
    let filters = q["query"]["stats"][0]["filters"].as_array().unwrap();
    assert_eq!(filters.len(), 2);
    assert_eq!(filters[0]["id"], "explicit.stat_264262054|8");
    assert_eq!(filters[0]["value"]["min"], 2);
    assert_eq!(filters[1]["id"], "explicit.stat_264262054|11");
    assert_eq!(filters[1]["value"]["min"], 1);

    // 5 listings: skips single lowest price-fixer outlier (500 div), takes median of [888, 900, 987, 988] = 943.5 div
    let fetch_json = r#"{
        "result": [
            {"listing": {"price": {"amount": 500, "currency": "divine"}}},
            {"listing": {"price": {"amount": 888, "currency": "divine"}}},
            {"listing": {"price": {"amount": 900, "currency": "divine"}}},
            {"listing": {"price": {"amount": 987, "currency": "divine"}}},
            {"listing": {"price": {"amount": 988, "currency": "divine"}}}
        ]
    }"#;
    let est_ex = parse_poe2_trade2_fetch_exalted(fetch_json, 1492.0, 20.0, 800.0).unwrap();
    assert!((est_ex - 943.5 * 1492.0).abs() < 1.0);
}

#[test]
fn poe2_unique_tooltip_parser_cleans_internal_stats_placeholders_duplicates_and_level_req() {
    // 1. Mageblood with 4x repeated "Legacy of Mage's Legacy" + PoE 2 "Requires: Level 68"
    let mb_html = concat!(
        "<div class=\"newItemPopup UniquePopup item-popup--poe2\">",
        "<div class=\"itemHeader doubleLine\">",
        "<div class=\"itemName\"><span class=\"lc\">Mageblood</span></div>",
        "<div class=\"itemName typeLine\"><span class=\"lc\">Utility Belt</span></div>",
        "</div>",
        "<div class=\"content\"><div class=\"Stats\">",
        "<div class=\"requirements\">Requires: <span class='colourDefault'>Level 68</span></div>",
        "<div class=\"implicitMod\">Has (1<span class=\"ndash\">\u{2014}</span>3) Charm Slots</div>",
        "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
        "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
        "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
        "<div class=\"explicitMod\">Legacy of Mage's Legacy</div>",
        "<div class=\"explicitMod\">All Mage's Legacies have (25<span class=\"ndash\">\u{2014}</span>50)% increased effect per duplicate Mage's Legacy you have</div>",
        "</div></div></div>"
    );
    let tip = parse_poedb_popup_html_for_category(mb_html, "UniqueAccessory", false, "")
        .expect("Mageblood popup must parse");
    assert_eq!(tip.level_required, Some(68));

    // Base Mageblood (no variant): collapses 4x placeholder into clear summary
    let mut imp_base = tip.implicit_mods.clone();
    let mut exp_base = tip.explicit_mods.clone();
    normalize_poe2_unique_mods("Mageblood", "", &mut imp_base, &mut exp_base);
    assert_eq!(exp_base.len(), 2);
    assert!(exp_base[0].contains("Rolls 4 Random Mage's Legacies"));
    assert!(exp_base[1].contains("(25-50)% increased effect per duplicate"));

    // Custom Mageblood (2x Quicksilver, Silver): shows exact selected Legacies & bonuses
    let mut imp_custom = tip.implicit_mods.clone();
    let mut exp_custom = tip.explicit_mods.clone();
    normalize_poe2_unique_mods(
        "Mageblood",
        "2x Quicksilver, Silver",
        &mut imp_custom,
        &mut exp_custom,
    );
    assert_eq!(exp_custom.len(), 3);
    assert!(exp_custom[0].contains("2x Legacy of Quicksilver"));
    assert!(exp_custom[0].contains("30% inc. Move Speed"));
    assert!(exp_custom[1].contains("Legacy of Silver"));
    assert!(exp_custom[2].contains("increased effect per duplicate"));

    // 2. Against the Darkness, Heart of the Well, Redblade Banner, Flesh Crucible, Yoke, Megalomaniac
    let mixed_html = concat!(
        "<div class=\"newItemPopup UniquePopup item-popup--poe2\">",
        "<div class=\"itemHeader doubleLine\">",
        "<div class=\"itemName\"><span class=\"lc\">Test Unique</span></div>",
        "<div class=\"itemName typeLine\"><span class=\"lc\">Diamond</span></div>",
        "</div>",
        "<div class=\"content\"><div class=\"Stats\">",
        "<div class=\"implicitMod\">local jewel effect base radius [1000]</div>",
        "<div class=\"explicitMod\">unique blink sand [1]</div>",
        "<div class=\"explicitMod\">number of stackable unique jewels [1]</div>",
        "<div class=\"explicitMod\">map abyss tower augment quantity +% final from overrun unique tablet [-75]</div>",
        "<div class=\"explicitMod\">[Custom Desecrated prefix]</div>",
        "<div class=\"explicitMod\">[Custom Desecrated prefix]</div>",
        "<div class=\"explicitMod\">[Custom Desecrated suffix]</div>",
        "<div class=\"explicitMod\">[Custom Desecrated suffix]</div>",
        "<div class=\"explicitMod\">Gain [RedbladeFerocity|Redblade Ferocity] for 8 seconds</div>",
        "<div class=\"explicitMod\">Has 2 Augment Sockets (Hidden)</div>",
        "<div class=\"explicitMod\">Random 1 Keystone Passive Skill [1,33]</div>",
        "<div class=\"explicitMod\">Possessed by Spirit Of The [Azmeri Spirit] for (10\u{2013}20) seconds on use</div>",
        "<div class=\"explicitMod\">Enemies take (15\u{2014}20)% increased Damage for each Elemental Ailment type among<br/>your Ailments on them</div>",
        "</div></div></div>"
    );
    let mut mixed = parse_poedb_popup_html_for_category(mixed_html, "UniqueJewel", false, "")
        .expect("mixed unique popup must parse");
    normalize_poe2_unique_mods(
        "Heart of the Well",
        "",
        &mut mixed.implicit_mods,
        &mut mixed.explicit_mods,
    );
    assert!(mixed.implicit_mods.is_empty());
    assert_eq!(
        mixed.explicit_mods,
        vec![
            "Rolls 2 Random Desecrated Prefixes",
            "Rolls 2 Random Desecrated Suffixes",
            "Gain Redblade Ferocity for 8 seconds",
            "Has 2 Augment Sockets",
            "Allocates 1 Random Keystone Passive Skill",
            "Possessed by Spirit of a Random Azmeri Spirit for (10-20) seconds on use",
            "Enemies take (15-20)% increased Damage for each Elemental Ailment type among your Ailments on them",
        ]
    );

    let mut mega_imp = Vec::new();
    let mut mega_exp = Vec::new();
    normalize_poe2_unique_mods("Megalomaniac", "", &mut mega_imp, &mut mega_exp);
    assert_eq!(mega_exp, vec!["Allocates 2 Random Notable Passive Skills"]);
}

#[test]
#[ignore = "Live network audit against poe.ninja + poedb.tw across all 42 categories"]
fn live_smoke_all_categories() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let client = reqwest::Client::builder()
        .user_agent("PoE-Wealth-LiveAudit/1.0")
        .build()
        .unwrap();
    let cases = [
        ("UniqueAccessory", "Foulborn Mageblood", "5 Flasks, Heavy Belt"),
        ("UniqueAccessory", "Foulborn Mageblood", "4 Flasks, Heavy Belt"),
        ("UniqueAccessory", "Mageblood", "5 Flasks, Heavy Belt"),
        ("UniqueAccessory", "Curio of Consumption", "Primordial Fragment"),
        ("UniqueArmour", "Tabula Rasa", "Simple Robe, 6L"),
        ("UniqueArmour", "Foulborn Aegis Aurora", "No Reflect, Champion Kite Shield"),
        ("UniqueWeapon", "Foulborn The Squire", "Elegant Round Shield"),
        ("UniqueJewel", "The Adorned", "Crimson Jewel"),
        ("UniqueJewel", "Cooperation", "Vaal Aspect"),
        ("UniqueMap", "Cortex", "T0"),
        ("UniqueRelic", "The Night Lamp", "Relic"),
        ("UniqueTincture", "Wildfire Phloem", "Tincture"),
        ("UniqueFlask", "Progenesis", ""),
        ("ShrineBelt", "Screams of the Desiccated", "Acceleration, Impenetrable"),
        ("DivinationCard", "The Apothecary", ""),
        ("Currency", "Mirror of Kalandra", ""),
        ("Fragment", "Voidborn Reliquary Key", ""),
        ("Essence", "Deafening Essence of Greed", ""),
        ("Fossil", "Faceted Fossil", ""),
        ("Resonator", "Powerful Chaotic Resonator", ""),
        ("Oil", "Golden Oil", ""),
        ("DeliriumOrb", "Cartographer's Delirium Orb", ""),
        ("Tattoo", "Tattoo of the Hinekora Warmonger", ""),
        ("Omen", "Omen of Connections", ""),
        ("Runegraft", "Runegraft of the Angler", ""),
        ("AllflameEmber", "Allflame Ember of the Divine", ""),
        ("EnshroudingCrystal", "Maraketh Enshrouding Crystal", ""),
        ("Artifact", "Exotic Coinage", ""),
        ("Ducat", "Merrick's Ducat", ""),
        ("Astrolabe", "Royal Astrolabe", ""),
        ("Thread", "Abyss Thread", ""),
        ("Wombgift", "Mysterious Wombgift", "84"),
        ("Viscera", "Coven Queen's Crown", "+# to maximum number of Spectres"),
        ("Beast", "Fenumal Plagued Arachnid", ""),
        ("Corpse", "Perfect Forest Tiger", ""),
        ("Invitation", "Screaming Invitation", ""),
        ("Flask", "Diamond Flask", "85+"),
        ("SkillGem", "Voltaxic Burst", "20/20"),
        ("SkillGem", "Vaal Ice Nova (Ice Nova of Deep Freeze)", "20/20c"),
        ("ImbuedGem", "Voltaxic Burst", "Increased Critical Damage"),
        ("ForbiddenJewel", "Master Surgeon", "Forbidden Flame, Master Surgeon"),
        ("ClusterJewel", "6% increased Mana Reservation Efficiency of Skills", "3 passives, 84"),
        ("ScryingOrb", "Defiled Cathedral", ""),
        ("IncursionTemple", "Apex of Ascension (Tier 3)", "Temple"),
        ("ValdoMap", "Filthy Frontier", "T0"),
        ("Map", "Drox Vaal Temple Map", "T0, Atlas"),
        ("BlightedMap", "Blighted Map (Tier 16)", "T0, Gen-24"),
        ("BlightRavagedMap", "Blight-ravaged Map (Tier 16)", "T0, Gen-24"),
    ];
    rt.block_on(async {
        let mut failures = Vec::new();
        for (cat, name, var) in cases {
            let res = fetch_goal_item_details_with_client(
                &client, "Covens", name, var, cat, None, 240.0,
            )
            .await
            .unwrap();
            let has_body = !res.enchant_mods.is_empty()
                || !res.implicit_mods.is_empty()
                || !res.explicit_mods.is_empty()
                || !res.mutated_mods.is_empty()
                || !res.sec_descr.is_empty()
                || !res.description.is_empty()
                || !res.flavour_text.is_empty();
            println!(
                "[{:4}] {:18} | {:40} | base={:?} props={} ench={} imp={} exp={} mut={} sec={} cor={} desc={} flav={} icon={}",
                if has_body { "OK" } else { "MISS" },
                cat,
                &name[..name.len().min(40)],
                res.base_type,
                res.properties.len(),
                res.enchant_mods.len(),
                res.implicit_mods.len(),
                res.explicit_mods.len(),
                res.mutated_mods.len(),
                !res.sec_descr.is_empty(),
                res.corrupted,
                !res.description.is_empty(),
                !res.flavour_text.is_empty(),
                !res.icon.is_empty(),
            );
            if name.contains("Mageblood") {
                println!("       imp={:?}\n       exp={:?}\n       mut={:?}", res.implicit_mods, res.explicit_mods, res.mutated_mods);
            }
            if !has_body {
                failures.push(format!("{cat}:{name}"));
            }
        }
        assert!(failures.is_empty(), "Items missing tooltip body: {failures:?}");
    });
}
