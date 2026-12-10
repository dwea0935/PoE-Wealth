use super::*;
use super::client::{parse_gem_items_from_trade_json, resolve_gem_trade_type};
use super::stats_index::{TradeStatEntry, TradeStatGroup};
use chrono::Utc;
use crate::poe_api::{CharacterGearSnapshot, CharacterItem, ItemModMeta, ItemTooltipData};
use crate::pricing::{PriceEntry, PriceTable};

#[allow(clippy::too_many_arguments)]
fn sample_item(
    id: &str,
    slot: &str,
    frame_type: u8,
    name: &str,
    base: &str,
    links: u8,
    corrupted: bool,
    props: &[&str],
    enchants: &[&str],
    implicits: &[&str],
    explicits: &[&str],
    crafted: &[&str],
) -> CharacterItem {
    CharacterItem {
        id: id.into(),
        name: name.into(),
        type_line: base.into(),
        base_type: base.into(),
        frame_type,
        ilvl: 85,
        w: 2,
        h: 2,
        x: 0,
        y: 0,
        inventory_id: slot.into(),
        corrupted,
        twice_corrupted: false,
        identified: true,
        mirrored: false,
        split: false,
        fractured: false,
        synthesised: false,
        is_relic: false,
        searing: false,
        tangled: false,
        influences: Vec::new(),
        sockets: Vec::new(),
        links,
        socket_index: None,
        gem_colour: String::new(),
        is_support: false,
        is_abyss_jewel: false,
        gem_level: None,
        gem_quality: None,
        icon: String::new(),
        tooltip: ItemTooltipData {
            properties: props.iter().map(|s| s.to_string()).collect(),
            enchant_mods: enchants.iter().map(|s| s.to_string()).collect(),
            implicit_mods: implicits.iter().map(|s| s.to_string()).collect(),
            explicit_mods: explicits.iter().map(|s| s.to_string()).collect(),
            crafted_mods: crafted.iter().map(|s| s.to_string()).collect(),
            ..ItemTooltipData::default()
        },
        socketed_items: Vec::new(),
    }
}

#[test]
fn max_roll_rule_snaps_taryns_shiver_and_marks_constants() {
    let mut rolls = UniqueRollIndex::default();
    rolls.by_name.insert(
        "taryn's shiver".to_string(),
        [
            "(40-140)% increased Cold Damage",
            "(10-20)% increased Cast Speed",
            "+(1-4) to Level of all Cold Spell Skill Gems",
            "(8-50)% chance to Freeze",
            "Enemies Frozen by you take 20% increased Damage",
            "Bitter Frost",
        ]
        .iter()
        .filter_map(|s| parse_unique_mod_range(s))
        .collect(),
    );

    let staff = sample_item(
        "taryn",
        "Weapon",
        3,
        "Taryn's Shiver",
        "Maelström Staff",
        6,
        true,
        &[],
        &[],
        &["+25% Chance to Block Attack Damage"],
        &[
            "140% increased Cold Damage",
            "16% increased Cast Speed",
            "+4 to Level of all Cold Spell Skill Gems",
            "33% chance to Freeze",
            "Enemies Frozen by you take 20% increased Damage",
            "Bitter Frost",
        ],
        &[],
    );

    let mods = build_checkable_mods_for_item(&staff, &rolls);
    let cold_dmg = mods
        .iter()
        .find(|m| m.raw_text == "140% increased Cold Damage")
        .expect("Cold dmg mod");
    assert!(cold_dmg.is_max_roll, "140% must be detected as MAX ROLL");
    assert!(cold_dmg.exact_roll, "MAX ROLL must default to exact_roll=true");
    assert_eq!(cold_dmg.active_min_filter(), Some(140.0));
    assert_eq!(cold_dmg.range_min, Some(130.0)); // Awakened percentRollDelta(140, 100, -10%) = 130
    assert!(cold_dmg.selected, "MAX ROLL Cold Damage must be auto-checked");

    let cold_gems = mods
        .iter()
        .find(|m| m.raw_text.contains("Cold Spell Skill Gems"))
        .expect("Cold gems mod");
    assert!(cold_gems.is_max_roll, "+4 Cold Gems must be detected as MAX ROLL");
    assert_eq!(cold_gems.active_min_filter(), Some(4.0));
    assert!(cold_gems.selected);

    let cast_spd = mods
        .iter()
        .find(|m| m.raw_text == "16% increased Cast Speed")
        .expect("Cast speed mod");
    assert!(!cast_spd.is_max_roll);
    assert!(!cast_spd.exact_roll);
    assert_eq!(cast_spd.active_min_filter(), Some(15.0)); // percentRollDelta(16, 10, -10%) = 15
    assert_eq!(cast_spd.exact_min, Some(16.0));
    assert!(cast_spd.has_exact_toggle());

    let frozen_const = mods
        .iter()
        .find(|m| m.raw_text.contains("Enemies Frozen by you"))
        .expect("Constant mod");
    assert!(frozen_const.is_constant_unique_mod);
    assert!(!frozen_const.selected, "Constant unique mod must stay unchecked");
}

#[test]
fn forbidden_jewels_and_flasks_resolve_with_awakened_rules() {
    let stats = TradeStatsIndex::from_groups(vec![
        TradeStatGroup {
            id: "explicit".into(),
            entries: vec![
                TradeStatEntry {
                    id: "explicit.stat_1190333629|57197".into(),
                    text: "Allocates Heart of Destruction if you have the matching modifier on Forbidden Flesh".into(),
                    kind: "explicit".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "explicit.stat_1256719186".into(),
                    text: "#% increased Duration".into(),
                    kind: "explicit".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "explicit.stat_2448920197".into(),
                    text: "#% increased effect".into(),
                    kind: "explicit".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "explicit.stat_3182498570".into(),
                    text: "#% increased Movement Speed during Effect".into(),
                    kind: "explicit".into(),
                    option: None,
                },
            ],
        },
        TradeStatGroup {
            id: "enchant".into(),
            entries: vec![
                TradeStatEntry {
                    id: "enchant.stat_2448920197".into(),
                    text: "#% increased effect".into(),
                    kind: "enchant".into(),
                    option: None,
                },
                TradeStatEntry {
                    id: "enchant.stat_3628353988".into(),
                    text: "Gains no Charges during Flask Effect".into(),
                    kind: "enchant".into(),
                    option: None,
                },
            ],
        },
    ]);

    // 1. Forbidden Flame resolves via exact pipe-ID AND defaults include_non_corrupted = false
    let ff = sample_item(
        "ff1",
        "PassiveJewels",
        3,
        "Forbidden Flame",
        "Crimson Jewel",
        0,
        true,
        &[],
        &[],
        &[],
        &["Allocates [AscendancyElementalist11|Heart of Destruction] if you have the matching modifier on Forbidden Flesh"],
        &[],
    );
    let rolls = UniqueRollIndex::default();
    let ff_mods = build_checkable_mods_for_item(&ff, &rolls);
    assert_eq!(ff_mods.len(), 1);
    assert!(ff_mods[0].selected, "Forbidden notable must be auto-checked");
    let resolved_ff = stats.resolve(&ff_mods[0], false).expect("Must resolve Forbidden Flame pipe-ID");
    assert_eq!(resolved_ff.stat_id, "explicit.stat_1190333629|57197");
    assert!(!resolved_ff.negated);

    // 2. Mageblood Quicksilver Flask: skips base `utility_mods`, auto-checks Enkindling + 25% effect + MS,
    //    leaves `33% reduced Duration` unchecked, and resolves negated Duration when checked!
    let mut flask = sample_item(
        "fl1",
        "Flask",
        1,
        "Abecedarian's Quicksilver Flask of the Cheetah",
        "Quicksilver Flask",
        0,
        false,
        &["Quality: +26%"],
        &["70% increased effect", "Gains no Charges during Flask Effect"],
        &["40% increased Movement Speed"],
        &[
            "25% increased effect",
            "33% reduced Duration",
            "14% increased Movement Speed during Effect",
        ],
        &[],
    );
    flask.tooltip.utility_mods = vec!["40% increased Movement Speed".to_string()];

    let snap = CharacterGearSnapshot {
        character_name: "Test".into(),
        league: "Covens".into(),
        class: "Elementalist".into(),
        level: 97,
        fetched_at: Utc::now(),
        equipped: vec![flask],
        passive_jewels: vec![ff],
        viscera: Vec::new(),
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    };
    let list = build_initial_character_estimates(&snap, &PriceTable::default(), false, &rolls);
    let ff_est = list.iter().find(|e| e.item_id == "ff1").unwrap();
    assert!(!ff_est.include_non_corrupted, "Forbidden Flame is always corrupted");
    assert!(ff_est.ninja_chaos.is_none(), "Forbidden Flame must not use generic poe.ninja floor");

    let fl_est = list.iter().find(|e| e.item_id == "fl1").unwrap();
    assert!(fl_est.match_base_type, "Flask must match exact base type");
    assert!(
        !fl_est.mods.iter().any(|m| m.raw_text == "40% increased Movement Speed"),
        "Base utilityMod must not leak into checkable implicit mods"
    );
    assert!(
        fl_est.mods.iter().any(|m| m.kind == QueryModKind::Quality && m.selected),
        "Quality +26% must be auto-checked"
    );
    assert!(
        fl_est.mods.iter().any(|m| m.kind == QueryModKind::Enchant && m.raw_text == "70% increased effect" && m.selected && m.exact_roll),
        "Enkindling 70% increased effect must be auto-checked exact"
    );
    let red_dur = fl_est
        .mods
        .iter()
        .find(|m| m.raw_text == "33% reduced Duration")
        .expect("reduced Duration present");
    assert!(!red_dur.selected, "Downside reduced Duration must stay unchecked by default");
    let resolved_dur = stats.resolve(red_dur, false).expect("Must negate reduced Duration to increased Duration");
    assert_eq!(resolved_dur.stat_id, "explicit.stat_1256719186");
    assert!(resolved_dur.negated);
}

#[test]
fn mod_guesser_auto_checks_valuable_mods_for_uniques_rares_and_clusters() {
    let rolls = UniqueRollIndex::default();
    let helm = sample_item(
        "helm",
        "Helm",
        2,
        "Grim Brow",
        "Lich's Circlet",
        4,
        false,
        &["Quality: +20%", "Energy Shield: 399"],
        &[],
        &["14% increased Cold Damage", "+12% to Cold Resistance"],
        &[
            "+56 to maximum Energy Shield",
            "94% increased Energy Shield",
            "+35% to Chaos Resistance",
        ],
        &["+1 to Level of Socketed AoE Gems"],
    );
    let helm_mods = build_checkable_mods_for_item(&helm, &rolls);
    assert!(helm_mods.iter().any(|m| m.kind == QueryModKind::DefenceEs && m.selected));
    assert!(helm_mods.iter().any(|m| m.raw_text.contains("Chaos Resistance") && m.selected));
    assert!(helm_mods.iter().all(|m| m.kind != QueryModKind::Crafted || !m.selected));
    assert!(
        !helm_mods.iter().any(|m| m.raw_text == "94% increased Energy Shield" && m.selected),
        "Local ES explicit should stay unchecked when total ES is checked"
    );

    let cluster8 = sample_item(
        "cl8",
        "PassiveJewels",
        2,
        "Kraken Scar",
        "Large Cluster Jewel",
        0,
        false,
        &[],
        &[
            "Adds 8 Passive Skills",
            "2 Added Passive Skills are Jewel Sockets",
            "Added Small Passive Skills grant: 12% increased Cold Damage",
        ],
        &[],
        &[
            "1 Added Passive Skill is [affliction_notable_blanketed_snow|Blanketed Snow]",
            "1 Added Passive Skill is [affliction_notable_doryani's_lesson|Doryani's Lesson]",
            "1 Added Passive Skill is [affliction_notable_prismatic_heart|Prismatic Heart]",
        ],
        &[],
    );
    let cl8_mods = build_checkable_mods_for_item(&cluster8, &rolls);
    let pass8 = cl8_mods.iter().find(|m| m.raw_text == "Adds 8 Passive Skills").unwrap();
    assert_eq!(pass8.active_max_filter(), Some(8.0));
    assert_eq!(pass8.active_min_filter(), None);
    assert_eq!(cl8_mods.iter().filter(|m| m.selected).count(), 5);

    let cluster12 = sample_item(
        "cl12",
        "PassiveJewels",
        2,
        "Gloom Vessel",
        "Large Cluster Jewel",
        0,
        false,
        &[],
        &["Adds 12 Passive Skills"],
        &[],
        &[],
        &[],
    );
    let cl12_mods = build_checkable_mods_for_item(&cluster12, &rolls);
    let pass12 = cl12_mods.iter().find(|m| m.raw_text == "Adds 12 Passive Skills").unwrap();
    assert_eq!(pass12.active_min_filter(), Some(12.0));
    assert_eq!(pass12.active_max_filter(), None);

    let mb = sample_item(
        "mb",
        "Belt",
        3,
        "Mageblood",
        "Heavy Belt",
        0,
        false,
        &[],
        &[],
        &[],
        &["Leftmost 4 Magic Utility Flasks constantly apply their Flask Effects to you"],
        &[],
    );
    let mut prices = PriceTable {
        divine_chaos: 200.0,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "mageblood".to_string(),
        vec![PriceEntry {
            name: "Mageblood".into(),
            category: "UniqueAccessory".into(),
            variant: "4 Flasks".into(),
            chaos: 44_000.0,
            change_7d_pct: Some(2.0),
            sparkline: Vec::new(),
        }],
    );
    let snap = CharacterGearSnapshot {
        character_name: "Test".into(),
        league: "Covens".into(),
        class: "Elementalist".into(),
        level: 97,
        fetched_at: Utc::now(),
        equipped: vec![helm, mb],
        passive_jewels: vec![cluster8],
        viscera: Vec::new(),
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    };
    let list = build_initial_character_estimates(&snap, &prices, false, &rolls);
    assert_eq!(list.len(), 3);
    let mb_est = list.iter().find(|e| e.name == "Mageblood").unwrap();
    assert!(mb_est.is_ninja_nobrainer);
    assert_eq!(mb_est.effective_chaos(), Some(44_000.0));
}

#[test]
fn awakened_unique_jewels_auto_select_variants_timeless_seeds_and_skip_watchers_eye_fixed_stats() {
    let rolls = UniqueRollIndex::default();

    // 1. Non-Foulborn Watcher's Eye with MAX-rolled %ES, %Life, %Mana + 3 Aura mods:
    //    %ES / %Life / %Mana are in `fixedStats` -> MUST stay UNCHECKED even when max-rolled;
    //    ALL 3 aura mods MUST be auto-checked as Variant mods!
    let mut eye = sample_item(
        "eye1",
        "PassiveJewels",
        3,
        "Watcher's Eye",
        "Prismatic Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "6% increased maximum Energy Shield",
            "6% increased maximum Life",
            "6% increased maximum Mana",
            "+1.8% to Critical Strike Chance while affected by Hatred",
            "Damage Penetrates 15% Cold Resistance while affected by Hatred",
            "Gain 12% of Maximum Mana as Extra Maximum Energy Shield while affected by Clarity",
        ],
        &[],
    );
    eye.tooltip.mod_meta = vec![
        ItemModMeta {
            domain: "explicit".into(),
            text: "6% increased maximum Energy Shield".into(),
            trade_hash: Some("explicit.stat_2482852589".into()),
            roll_min: Some(4.0),
            roll_max: Some(6.0),
            tier: None,
        },
        ItemModMeta {
            domain: "explicit".into(),
            text: "6% increased maximum Life".into(),
            trade_hash: Some("explicit.stat_983749596".into()),
            roll_min: Some(4.0),
            roll_max: Some(6.0),
            tier: None,
        },
        ItemModMeta {
            domain: "explicit".into(),
            text: "6% increased maximum Mana".into(),
            trade_hash: Some("explicit.stat_2748665614".into()),
            roll_min: Some(4.0),
            roll_max: Some(6.0),
            tier: None,
        },
    ];
    let eye_mods = build_checkable_mods_for_item(&eye, &rolls);
    for fixed_txt in [
        "6% increased maximum Energy Shield",
        "6% increased maximum Life",
        "6% increased maximum Mana",
    ] {
        let m = eye_mods.iter().find(|m| m.raw_text == fixed_txt).unwrap();
        assert!(m.is_max_roll, "Fixed Watcher's Eye roll should still track MAX badge");
        assert!(
            !m.selected,
            "Non-Foulborn Watcher's Eye fixed stat '{fixed_txt}' must NOT be auto-checked"
        );
    }
    let eye_selected: Vec<&str> = eye_mods
        .iter()
        .filter(|m| m.selected)
        .map(|m| m.raw_text.as_str())
        .collect();
    assert_eq!(eye_selected.len(), 3, "All 3 Watcher's Eye aura mods must be auto-checked");
    assert!(eye_selected.iter().all(|s| s.contains("while affected by ")));

    // Foulborn Watcher's Eye: explicit mods ARE auto-checked (matching Awakened `isFoulborn`)
    let mut foulborn_eye = eye.clone();
    foulborn_eye.tooltip.is_foulborn = true;
    let fb_mods = build_checkable_mods_for_item(&foulborn_eye, &rolls);
    assert_eq!(
        fb_mods.iter().filter(|m| m.selected).count(),
        6,
        "Foulborn unique should auto-check all non-constant explicit mods"
    );

    // 2. Timeless Jewel (`Militant Faith` under Dominus + 2 Devotion mods) & `Lethal Pride`:
    //    Seed mod MUST be auto-checked with exact `min = max = seed` (`= 5112`),
    //    boilerplate (`Passives in radius are Conquered...`, `Historic`) MUST stay unchecked,
    //    and Militant Faith's 2 Devotion mods MUST be auto-checked!
    let faith = sample_item(
        "faith1",
        "PassiveJewels",
        3,
        "Militant Faith",
        "Timeless Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "Carved to glorify 5112 new faithful converted by High Templar Dominus",
            "Passives in radius are Conquered by the Templars",
            "4% increased Brand Damage per 10 Devotion",
            "1% reduced Mana Cost of Skills per 10 Devotion",
            "Historic",
        ],
        &[],
    );
    let faith_mods = build_checkable_mods_for_item(&faith, &rolls);
    let seed_m = faith_mods
        .iter()
        .find(|m| m.raw_text.contains("High Templar Dominus"))
        .unwrap();
    assert!(seed_m.selected, "Timeless Jewel seed must be auto-checked");
    assert!(seed_m.is_timeless_seed);
    assert!(seed_m.is_variant_mod);
    assert_eq!(seed_m.active_min_filter(), Some(5112.0));
    assert_eq!(seed_m.active_max_filter(), Some(5112.0));
    assert_eq!(seed_m.bound_preview(), "= 5112");
    assert!(
        !faith_mods
            .iter()
            .find(|m| m.raw_text == "Historic")
            .unwrap()
            .selected
    );
    assert!(
        !faith_mods
            .iter()
            .find(|m| m.raw_text.contains("Conquered by"))
            .unwrap()
            .selected
    );
    assert_eq!(
        faith_mods.iter().filter(|m| m.selected).count(),
        3,
        "Militant Faith should auto-check exact seed + both Devotion mods"
    );

    // 3. The Light of Meaning (single variant explicit mod with constant `min == max == 4`):
    //    MUST NOT be marked constant and MUST be auto-checked!
    let mut lom = sample_item(
        "lom1",
        "PassiveJewels",
        3,
        "The Light of Meaning",
        "Prismatic Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &["Passive Skills in Radius also grant +4% to Chaos Resistance"],
        &[],
    );
    lom.tooltip.mod_meta = vec![ItemModMeta {
        domain: "explicit".into(),
        text: "Passive Skills in Radius also grant +4% to Chaos Resistance".into(),
        trade_hash: Some("explicit.stat_1812306107".into()),
        roll_min: Some(4.0),
        roll_max: Some(4.0),
        tier: None,
    }];
    let lom_mods = build_checkable_mods_for_item(&lom, &rolls);
    assert_eq!(lom_mods.len(), 1);
    assert!(lom_mods[0].is_variant_mod);
    assert!(!lom_mods[0].is_constant_unique_mod);
    assert!(lom_mods[0].selected, "The Light of Meaning unique mod must be auto-checked");

    // 4. Impossible Escape, Thread of Hope, The Adorned, Bloodnotch, Megalomaniac, Voices, Split Personality
    let imp = sample_item(
        "imp1",
        "PassiveJewels",
        3,
        "Impossible Escape",
        "Viridian Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "Passives in Radius of Eldritch Battery can be Allocated",
            "without being connected to your tree",
            "Passage",
        ],
        &[],
    );
    let imp_mods = build_checkable_mods_for_item(&imp, &rolls);
    assert_eq!(imp_mods.len(), 1, "Continuation fragments must not create stray rows");
    assert!(imp_mods[0].selected, "Impossible Escape keystone mod must be auto-checked");

    let toh = sample_item(
        "toh1",
        "PassiveJewels",
        3,
        "Thread of Hope",
        "Crimson Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "Only affects Passives in Very Large Ring",
            "-10% to all Elemental Resistances",
        ],
        &[],
    );
    let toh_mods = build_checkable_mods_for_item(&toh, &rolls);
    assert_eq!(
        toh_mods.iter().filter(|m| m.selected).count(),
        2,
        "Thread of Hope should auto-check ring size + all-res roll"
    );

    let adorned = sample_item(
        "ad1",
        "PassiveJewels",
        3,
        "The Adorned",
        "Crimson Jewel",
        0,
        true,
        &[],
        &[],
        &[],
        &["138% increased Effect of Jewel Socket Passive Skills containing Corrupted Magic Jewels"],
        &[],
    );
    let adorned_mods = build_checkable_mods_for_item(&adorned, &rolls);
    assert!(
        adorned_mods[0].selected,
        "The Adorned single variable mod must be auto-checked (`countVisible <= 3`)"
    );

    let mega = sample_item(
        "mega1",
        "PassiveJewels",
        3,
        "Megalomaniac",
        "Medium Cluster Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "Adds 4 Passive Skills",
            "Added Small Passive Skills grant Nothing",
            "1 Added Passive Skill is Enduring Composure",
            "1 Added Passive Skill is Prismatic Heart",
            "1 Added Passive Skill is Overshock",
        ],
        &[],
    );
    let mega_mods = build_checkable_mods_for_item(&mega, &rolls);
    assert!(
        !mega_mods
            .iter()
            .find(|m| m.raw_text == "Adds 4 Passive Skills")
            .unwrap()
            .selected,
        "Megalomaniac fixed 'Adds 4 Passive Skills' must stay unchecked"
    );
    assert_eq!(
        mega_mods.iter().filter(|m| m.selected).count(),
        3,
        "All 3 Megalomaniac notables must be auto-checked"
    );

    let split = sample_item(
        "split1",
        "PassiveJewels",
        3,
        "Split Personality",
        "Crimson Jewel",
        0,
        false,
        &[],
        &[],
        &[],
        &[
            "This Jewel's Socket has 25% increased effect per Allocated Passive Skill between",
            "it and your Class' starting location",
            "+5 to Strength",
            "+5 to Intelligence",
        ],
        &[],
    );
    let split_mods = build_checkable_mods_for_item(&split, &rolls);
    let split_sel: Vec<&str> = split_mods
        .iter()
        .filter(|m| m.selected)
        .map(|m| m.raw_text.as_str())
        .collect();
    assert_eq!(split_sel, vec!["+5 to Strength", "+5 to Intelligence"]);

    // 5. Verify TradeStatsIndex resolves Timeless seed, multi-line Impossible Escape, and Thread of Hope
    let idx = TradeStatsIndex::from_groups(vec![TradeStatGroup {
        id: "explicit".into(),
        entries: vec![
            TradeStatEntry {
                id: "explicit.pseudo_timeless_jewel_dominus".into(),
                text: "Carved to glorify # new faithful converted by High Templar Dominus".into(),
                kind: "explicit".into(),
                option: None,
            },
            TradeStatEntry {
                id: "explicit.stat_2422708892|56075".into(),
                text: "Passive Skills in Radius of Eldritch Battery can be Allocated\nwithout being connected to your tree\nPassage".into(),
                kind: "explicit".into(),
                option: None,
            },
            TradeStatEntry {
                id: "explicit.stat_3642528642|4".into(),
                text: "Only affects Passives in Very Large Ring".into(),
                kind: "explicit".into(),
                option: None,
            },
        ],
    }]);
    assert_eq!(
        idx.resolve(seed_m, false).map(|r| r.stat_id),
        Some("explicit.pseudo_timeless_jewel_dominus".to_string())
    );
    assert_eq!(
        idx.resolve(&imp_mods[0], false).map(|r| r.stat_id),
        Some("explicit.stat_2422708892|56075".to_string())
    );
    assert_eq!(
        idx.resolve(&toh_mods[0], false).map(|r| r.stat_id),
        Some("explicit.stat_3642528642|4".to_string())
    );
}

#[test]
fn awakened_q20_weapons_armour_pseudo_anointments_cluster_ilvl_and_influences() {
    let rolls = UniqueRollIndex::default();

    // 1. Rare 0%-Quality Physical Spine Bow -> Q20 pDPS (1.20x) auto-checked, local phys/AS demoted
    let bow = sample_item(
        "bow1",
        "Weapon",
        2,
        "Dread Nock",
        "Spine Bow",
        6,
        false,
        &[
            "Bow",
            "Physical Damage: 200-400 (augmented)",
            "Critical Strike Chance: 8.50% (augmented)",
            "Attacks per Second: 1.60 (augmented)",
        ],
        &[],
        &[],
        &[
            "165% increased Physical Damage",
            "Adds 25 to 50 Physical Damage",
            "15% increased Attack Speed",
            "Bow Attacks fire 2 additional Arrows",
        ],
        &[],
    );
    let bow_mods = build_checkable_mods_for_item(&bow, &rolls);
    let pdps = bow_mods
        .iter()
        .find(|m| m.kind == QueryModKind::WeaponPhysDps)
        .expect("Expected Q20 Physical DPS row");
    // avg 300 * 1.20 (Q20) * 1.60 APS = 576 pDPS
    assert_eq!(pdps.rolled_value, Some(576.0));
    assert!(pdps.selected, "Dominant pDPS on Bow must be auto-checked");
    assert!(
        !bow_mods
            .iter()
            .find(|m| m.raw_text == "165% increased Physical Damage")
            .unwrap()
            .selected,
        "Local % Phys must stay unchecked when Q20 pDPS is checked"
    );
    assert!(
        bow_mods
            .iter()
            .find(|m| m.raw_text.contains("additional Arrows"))
            .unwrap()
            .selected,
        "Additional Arrows must be auto-checked alongside pDPS"
    );

    // 2. Rare Elemental Claw -> eDPS dominant (>= 67%) auto-checked
    let claw = sample_item(
        "claw1",
        "Weapon",
        2,
        "Storm Fang",
        "Imperial Claw",
        3,
        false,
        &[
            "Claw",
            "Physical Damage: 40-80",
            "Elemental Damage: 120-240, 100-200",
            "Attacks per Second: 2.00",
        ],
        &[],
        &[],
        &["Adds 120 to 240 Lightning Damage", "25% increased Attack Speed"],
        &[],
    );
    let claw_mods = build_checkable_mods_for_item(&claw, &rolls);
    let edps = claw_mods
        .iter()
        .find(|m| m.kind == QueryModKind::WeaponEleDps)
        .expect("Expected eDPS row on Ele Claw");
    // (180 + 150) * 2.00 = 660 eDPS
    assert_eq!(edps.rolled_value, Some(660.0));
    assert!(edps.selected);

    // 3. Rare Ring -> APT Pseudo-stat aggregation (`+#% total Elemental Resistance`, `+# total maximum Life`
    //    including `0.5 * Str`, single-crafted Chaos Res suppressed!)
    let ring = sample_item(
        "ring1",
        "Ring",
        2,
        "Loath Band",
        "Two-Stone Ring",
        0,
        false,
        &[],
        &[],
        &["+14% to Fire and Cold Resistances"],
        &[
            "+38% to Fire Resistance",
            "+35% to Cold Resistance",
            "+78 to maximum Life",
            "+44 to Strength",
        ],
        &["+15% to Chaos Resistance"],
    );
    let ring_mods = build_checkable_mods_for_item(&ring, &rolls);
    let tot_res = ring_mods
        .iter()
        .find(|m| {
            m.kind == QueryModKind::Pseudo
                && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")
        })
        .expect("Expected synthesized Total Elemental Resistance pseudo");
    // 14*2 + 38 + 35 = 101% Ele Res
    assert_eq!(tot_res.rolled_value, Some(101.0));
    assert!(tot_res.selected, "Total Elemental Resistance pseudo must be auto-checked");
    let tot_life = ring_mods
        .iter()
        .find(|m| {
            m.kind == QueryModKind::Pseudo
                && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_life")
        })
        .expect("Expected synthesized Total Life pseudo");
    // 78 + 44 * 0.5 = 100 total life
    assert_eq!(tot_life.rolled_value, Some(100.0));
    assert!(tot_life.selected, "Total maximum Life pseudo must be auto-checked");
    let crafted_chaos_pseudo = ring_mods
        .iter()
        .find(|m| {
            m.kind == QueryModKind::Pseudo
                && m.trade_hash.as_deref() == Some("pseudo.pseudo_total_chaos_resistance")
        })
        .expect("Expected Chaos Res pseudo row");
    assert!(
        !crafted_chaos_pseudo.selected,
        "Single-source Crafted Chaos Resistance must stay unchecked (APT hide_crafted_chaos)"
    );

    // 4. Anointments: Golden Oil (`Whispers of Doom`) auto-checked; cheap Clear Oil (`Beef`) unchecked on clean Amulet
    let ammy_gold = sample_item(
        "am1",
        "Amulet",
        2,
        "Soul Locket",
        "Turquoise Amulet",
        0,
        false,
        &[],
        &["Allocates Whispers of Doom"],
        &[],
        &["+1 to Level of all Skill Gems"],
        &[],
    );
    let am_gold_mods = build_checkable_mods_for_item(&ammy_gold, &rolls);
    assert!(
        am_gold_mods
            .iter()
            .find(|m| m.raw_text == "Allocates Whispers of Doom")
            .unwrap()
            .selected,
        "Golden Oil anointment must be auto-checked"
    );

    let ammy_cheap = sample_item(
        "am2",
        "Amulet",
        2,
        "Cheap Locket",
        "Turquoise Amulet",
        0,
        false,
        &[],
        &["Allocates Beef"],
        &[],
        &["+1 to Level of all Skill Gems"],
        &[],
    );
    let am_cheap_mods = build_checkable_mods_for_item(&ammy_cheap, &rolls);
    assert!(
        !am_cheap_mods
            .iter()
            .find(|m| m.raw_text == "Allocates Beef")
            .unwrap()
            .selected,
        "Cheap Clear/Sepia Oil anointment must stay unchecked on uncorrupted Amulet"
    );

    // 5. Cluster Jewel ilvl 84+ crafting base + Double-Influenced Rare + Q20 Ward + Adorned Magic Jewel
    let cluster12 = sample_item(
        "cl12_base",
        "PassiveJewels",
        2,
        "Bramble Cut",
        "Large Cluster Jewel",
        0,
        false,
        &[],
        &[
            "Adds 12 Passive Skills",
            "Added Small Passive Skills grant: 10% increased Spell Damage",
        ],
        &[],
        &["Added Small Passive Skills have 35% increased effect"],
        &[],
    );
    let cl12_mods = build_checkable_mods_for_item(&cluster12, &rolls);
    let ilvl_m = cl12_mods
        .iter()
        .find(|m| m.kind == QueryModKind::ItemLevel)
        .expect("Cluster Jewel must have ilvl bracket row");
    assert_eq!(ilvl_m.rolled_value, Some(84.0));
    assert!(ilvl_m.selected, "ilvl 84+ 12-passive cluster must auto-check ilvl 84+");

    let mut chest = sample_item(
        "ch1",
        "BodyArmour",
        2,
        "Viper Shell",
        "Runic Crown",
        6,
        false,
        &["Ward: 220"],
        &[],
        &[],
        &["+12% chance to Suppress Spell Damage"],
        &[],
    );
    chest.influences = vec!["shaper".into(), "elder".into()];
    let chest_mods = build_checkable_mods_for_item(&chest, &rolls);
    // 220 * 1.20 (Q20) = 264 Ward -> auto-checked!
    let ward_m = chest_mods
        .iter()
        .find(|m| m.kind == QueryModKind::DefenceWard)
        .expect("Expected Q20 Ward row");
    assert_eq!(ward_m.rolled_value, Some(264.0));
    assert!(ward_m.selected);
    assert_eq!(
        chest_mods
            .iter()
            .filter(|m| m.kind == QueryModKind::Influence && m.selected)
            .count(),
        2,
        "Double-influenced Rare must auto-check both Conqueror/Shaper/Elder influences"
    );

    let adorned_magic = sample_item(
        "mj1",
        "PassiveJewels",
        1,
        "Vivid Crimson Jewel of Potency",
        "Crimson Jewel",
        0,
        true,
        &[],
        &[],
        &[],
        &["7% increased maximum Life", "+18% to Critical Strike Multiplier for Spell Damage"],
        &[],
    );
    let mj_mods = build_checkable_mods_for_item(&adorned_magic, &rolls);
    assert!(
        mj_mods.iter().all(|m| m.exact_roll),
        "Corrupted Magic Adorned Jewel must snap all numeric mods to exact roll (`percent = 0`)"
    );
}

#[test]
fn equipped_gems_group_active_then_support_sorted_expensive_first_with_apt_filters() {
    let mut prices = PriceTable {
        divine_chaos: 200.0,
        ..PriceTable::default()
    };
    let add_gem = |p: &mut PriceTable, name: &str, variant: &str, chaos: f64| {
        p.by_name
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push(PriceEntry {
                name: name.into(),
                category: "SkillGem".into(),
                variant: variant.into(),
                chaos,
                change_7d_pct: None,
                sparkline: Vec::new(),
            });
    };
    add_gem(&mut prices, "Cold Snap of Power", "21/20c", 1400.0);
    add_gem(&mut prices, "Vaal Molten Shell", "21/20c", 180.0);
    add_gem(&mut prices, "Frostblink", "20/20", 12.0);
    add_gem(&mut prices, "Awakened Spell Echo Support", "5/20", 7200.0);
    add_gem(&mut prices, "Enlighten Support", "4c", 4800.0);
    add_gem(&mut prices, "Empower Support", "3", 260.0);

    let mk_gem = |id: &str, name: &str, is_sup: bool, lvl: u8, qual: u8, corr: bool| {
        let mut g = sample_item(id, "", 4, name, name, 0, corr, &[], &[], &[], &[], &[]);
        g.is_support = is_sup;
        g.gem_level = Some(lvl);
        g.gem_quality = Some(qual);
        g
    };

    let mut chest = sample_item("c1", "BodyArmour", 2, "Chest", "Regalia", 6, false, &[], &[], &[], &[], &[]);
    chest.socketed_items = vec![
        mk_gem("g_fb", "Frostblink", false, 20, 20, false),
        mk_gem("g_emp", "Empower Support", true, 3, 0, false),
        mk_gem("g_csop", "Cold Snap of Power", false, 21, 20, true),
        mk_gem("g_ase", "Awakened Spell Echo Support", true, 5, 20, false),
        mk_gem("g_vms", "Vaal Molten Shell", false, 21, 20, true),
        mk_gem("g_enl", "Enlighten Support", true, 4, 0, true),
    ];
    // Socketed Abyss Jewel inside a Stygian Vise MUST NOT appear in Gems!
    let mut belt = sample_item("b1", "Belt", 2, "Belt", "Stygian Vise", 0, false, &[], &[], &[], &[], &[]);
    let mut abyss = sample_item("ab1", "", 2, "Hypnotic Eye", "Hypnotic Eye Jewel", 0, false, &[], &[], &[], &[], &[]);
    abyss.is_abyss_jewel = true;
    belt.socketed_items.push(abyss);
    // Inactive weapon swap gem MUST NOT appear when weapon_set_two == false!
    let mut w2 = sample_item("w2", "Weapon2", 2, "Swap", "Wand", 0, false, &[], &[], &[], &[], &[]);
    w2.socketed_items.push(mk_gem("g_swap", "Enlighten Support", true, 4, 0, true));

    let snap = CharacterGearSnapshot {
        character_name: "Exile".into(),
        league: "Covens".into(),
        class: "Elementalist".into(),
        level: 98,
        fetched_at: Utc::now(),
        equipped: vec![chest, belt, w2],
        passive_jewels: Vec::new(),
        viscera: Vec::new(),
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    };

    let gems = build_initial_character_gem_estimates(&snap, &prices, false);
    assert_eq!(gems.len(), 6, "Only active weapon-set Skill Gems must be included");
    let order: Vec<&str> = gems.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        order,
        vec![
            // Active gems: expensive -> cheapest
            "Cold Snap of Power",
            "Vaal Molten Shell",
            "Frostblink",
            // Support gems: expensive -> cheapest
            "Awakened Spell Echo Support",
            "Enlighten Support",
            "Empower Support",
        ]
    );
    assert!(gems[0].is_gem && !gems[0].is_support_gem);
    assert_eq!(gems[0].effective_chaos(), Some(1400.0));
    assert!(!gems[0].include_non_corrupted, "Corrupted 21/20c gem must keep corrupted filter");
    assert!(gems[0].mods.iter().any(|m| m.kind == QueryModKind::GemLevel && m.selected));
    assert!(gems[0].mods.iter().any(|m| m.kind == QueryModKind::Quality && m.selected));
    assert!(gems[3].is_support_gem && gems[3].effective_chaos() == Some(7200.0));
}

#[test]
fn trade_gem_items_parser_resolves_transfigured_vaal_and_standard_gems() {
    let payload = serde_json::json!({
        "result": [
            {
                "id": "gem",
                "label": "Gems",
                "entries": [
                    { "type": "Absolution" },
                    { "type": "Vaal Impurity of Ice" },
                    {
                        "type": "Frostblink",
                        "text": "Frostblink of Wintry Blast",
                        "disc": "alt_x"
                    },
                    {
                        "type": "Vaal Cold Snap",
                        "text": "Vaal Cold Snap (Cold Snap of Power)",
                        "disc": "alt_x"
                    }
                ]
            }
        ]
    });
    let map = parse_gem_items_from_trade_json(&payload);
    assert_eq!(map.len(), 4);

    let fb = sample_item(
        "g1",
        "",
        4,
        "Frostblink of Wintry Blast",
        "Frostblink of Wintry Blast",
        0,
        false,
        &[],
        &[],
        &[],
        &[],
        &[],
    );
    assert_eq!(
        resolve_gem_trade_type(&fb, &map),
        serde_json::json!({ "option": "Frostblink", "discriminator": "alt_x" })
    );

    let mut vcsop = sample_item(
        "g2",
        "",
        4,
        "Vaal Cold Snap",
        "Vaal Cold Snap",
        0,
        true,
        &[],
        &[],
        &[],
        &[],
        &[],
    );
    vcsop.tooltip.display_title_override = "Cold Snap of Power".into();
    vcsop.tooltip.hybrid_title = "Vaal Cold Snap".into();
    assert_eq!(
        gem_canonical_name(&vcsop),
        "Vaal Cold Snap (Cold Snap of Power)"
    );
    assert_eq!(
        resolve_gem_trade_type(&vcsop, &map),
        serde_json::json!({ "option": "Vaal Cold Snap", "discriminator": "alt_x" })
    );

    let mut vioi = sample_item(
        "g3",
        "",
        4,
        "Vaal Impurity of Ice",
        "Vaal Impurity of Ice",
        0,
        true,
        &[],
        &[],
        &[],
        &[],
        &[],
    );
    vioi.tooltip.display_title_override = "Impurity of Ice".into();
    vioi.tooltip.hybrid_title = "Vaal Impurity of Ice".into();
    assert_eq!(gem_canonical_name(&vioi), "Vaal Impurity of Ice");
    assert_eq!(
        resolve_gem_trade_type(&vioi, &map),
        serde_json::json!("Vaal Impurity of Ice")
    );

    let abs = sample_item(
        "g4",
        "",
        4,
        "Absolution",
        "Absolution",
        0,
        false,
        &[],
        &[],
        &[],
        &[],
        &[],
    );
    assert_eq!(
        resolve_gem_trade_type(&abs, &map),
        serde_json::json!("Absolution")
    );
}

#[test]
fn robust_trade_median_skips_price_fixer_outlier() {
    assert_eq!(
        compute_robust_trade_median(vec![1.0, 200.0, 220.0, 240.0, 250.0, 260.0]),
        Some(240.0)
    );
    assert_eq!(compute_robust_trade_median(vec![800.0]), Some(800.0));
    assert_eq!(compute_robust_trade_median(vec![]), None);
}

#[test]
fn vaal_transfigured_character_gem_never_misprices_as_base_vaal_gem() {
    let mut vcs = sample_item(
        "g-vt",
        "BodyArmour",
        4,
        "",
        "Vaal Cold Snap",
        0,
        true,
        &[],
        &[],
        &[],
        &[],
        &[],
    );
    vcs.gem_level = Some(20);
    vcs.gem_quality = Some(20);
    vcs.tooltip.display_title_override = "Cold Snap of Power".into();
    vcs.tooltip.hybrid_title = "Vaal Cold Snap".into();

    let mut prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "vaal cold snap".into(),
        vec![PriceEntry {
            name: "Vaal Cold Snap".into(),
            category: "SkillGem".into(),
            variant: "20/20c".into(),
            chaos: 3.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );
    prices.by_name.insert(
        "cold snap of power".into(),
        vec![PriceEntry {
            name: "Cold Snap of Power".into(),
            category: "SkillGem".into(),
            variant: "20/20c".into(),
            chaos: 165.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );
    prices.by_name.insert(
        "mirror shard".into(),
        vec![PriceEntry {
            name: "Mirror Shard".into(),
            category: "Currency".into(),
            variant: String::new(),
            chaos: 9500.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );

    let (chaos, _var, is_exact) = lookup_character_gem_in_ninja(&vcs, &prices);
    assert_eq!(chaos, Some(165.0));
    assert!(
        !is_exact,
        "Fallback from missing Vaal Transfigured row must remain eligible for live Trade check"
    );
    assert_eq!(
        trade_currency_to_chaos(2.0, "mirror-shard", &prices),
        Some(19000.0)
    );
}

#[test]
fn viscera_estimates_price_via_ninja_split_trade_types_and_build_implicit_mods() {
    assert_eq!(
        split_viscera_trade_type("Greater Shaper's Head"),
        ("Shaper's Head", Some("Greater"))
    );
    assert_eq!(
        split_viscera_trade_type("Lesser Champion's Banner"),
        ("Champion's Banner", Some("Lesser"))
    );
    assert_eq!(
        split_viscera_trade_type("Defaced Bust"),
        ("Defaced Bust", None)
    );

    let mut head = sample_item(
        "v_head",
        "VisceraHead",
        15,
        "Greater Shaper's Head",
        "Greater Shaper's Head",
        0,
        false,
        &[],
        &[],
        &["Utility Flasks gain 2 Charges every 3 seconds"],
        &[],
        &[],
    );
    head.ilvl = 85;
    head.tooltip.properties = vec!["Head".into()];
    head.tooltip.mod_meta = vec![ItemModMeta {
        domain: "implicit".into(),
        text: "Utility Flasks gain 2 Charges every 3 seconds".into(),
        trade_hash: Some("implicit.stat_999111".into()),
        roll_min: Some(1.0),
        roll_max: Some(2.0),
        tier: None,
    }];

    let mut body = sample_item(
        "v_body",
        "VisceraBody",
        15,
        "Lesser Champion's Banner",
        "Lesser Champion's Banner",
        0,
        false,
        &[],
        &[],
        &["Enemies near your Banner take 5% increased Cold Damage"],
        &[],
        &[],
    );
    body.ilvl = 74;
    body.tooltip.properties = vec!["Torso".into()];

    assert_eq!(trade_category_for_item(&head), Some("viscera.head"));
    assert_eq!(trade_category_for_item(&body), Some("viscera.body"));

    let mut prices = PriceTable {
        divine_chaos: 190.0,
        ..PriceTable::default()
    };
    prices.by_name.insert(
        "greater shaper's head".into(),
        vec![PriceEntry {
            name: "Greater Shaper's Head".into(),
            category: "Viscera".into(),
            variant: "Utility Flasks gain # Charges every # seconds".into(),
            chaos: 950.0,
            change_7d_pct: Some(5.0),
            sparkline: Vec::new(),
        }],
    );
    prices.by_name.insert(
        "lesser champion's banner".into(),
        vec![PriceEntry {
            name: "Lesser Champion's Banner".into(),
            category: "Viscera".into(),
            variant: "Enemies near your Banner take #% increased Cold Damage".into(),
            chaos: 40.0,
            change_7d_pct: None,
            sparkline: Vec::new(),
        }],
    );

    let snap = CharacterGearSnapshot {
        character_name: "Exile".into(),
        league: "Covens".into(),
        class: "Elementalist".into(),
        level: 98,
        fetched_at: Utc::now(),
        equipped: Vec::new(),
        passive_jewels: Vec::new(),
        viscera: vec![body, head],
        passive_global_mods: Vec::new(),
        has_third_ring_slot: false,
    };

    let ests = build_initial_character_viscera_estimates(&snap, &prices);
    assert_eq!(ests.len(), 2);
    // Sorted Head -> Body
    assert_eq!(ests[0].item_id, "v_head");
    assert_eq!(ests[0].slot_label, "Head");
    assert!(ests[0].is_viscera);
    assert!(ests[0].match_base_type);
    assert!(!ests[0].include_non_corrupted);
    assert_eq!(ests[0].ninja_chaos, Some(950.0));
    assert!(ests[0].mods.iter().any(|m| m.kind == QueryModKind::Implicit && m.selected && m.is_max_roll));
    assert!(ests[0].mods.iter().any(|m| m.kind == QueryModKind::ItemLevel && !m.selected));

    assert_eq!(ests[1].item_id, "v_body");
    assert_eq!(ests[1].slot_label, "Body");
    assert_eq!(ests[1].ninja_chaos, Some(40.0));
}
