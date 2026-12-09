//! Data structures for checkable Trade modifiers, item estimates, and query outcomes.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum UniqueEstimateSource {
    /// Instant baseline from `poe.ninja` (no-brainers & base unique floor).
    PoeNinja,
    /// Live GGG Trade API query matching selected modifiers.
    TradeMatched,
    /// Live GGG Trade API base query (no modifier filters).
    TradeBase,
    /// Rare / unpriced item awaiting manual Trade check.
    #[default]
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum QueryModKind {
    DefenceEs,
    DefenceArmour,
    DefenceEvasion,
    DefenceWard,
    DefenceBlock,
    WeaponTotalDps,
    WeaponPhysDps,
    WeaponEleDps,
    WeaponAps,
    WeaponCrit,
    ItemLevel,
    GemLevel,
    Links,
    Quality,
    Influence,
    Pseudo,
    Enchant,
    Implicit,
    Fractured,
    #[default]
    Explicit,
    Crafted,
}

/// Target GGG Trade API filter section & field name for numeric property rows (`QueryModKind`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PropertyFilterTarget {
    Links,
    Misc { field: &'static str, round_clamp: Option<(f64, f64)> },
    Armour(&'static str),
    Weapon(&'static str),
}

impl QueryModKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::DefenceEs => "ES",
            Self::DefenceArmour => "AR",
            Self::DefenceEvasion => "EV",
            Self::DefenceWard => "WARD",
            Self::DefenceBlock => "BLK",
            Self::WeaponTotalDps => "DPS",
            Self::WeaponPhysDps => "PDPS",
            Self::WeaponEleDps => "EDPS",
            Self::WeaponAps => "APS",
            Self::WeaponCrit => "CRIT",
            Self::ItemLevel => "ILVL",
            Self::GemLevel => "LVL",
            Self::Links => "LINK",
            Self::Quality => "QUAL",
            Self::Influence => "INFL",
            Self::Pseudo => "PSEUDO",
            Self::Enchant => "ENCH",
            Self::Implicit => "IMPL",
            Self::Fractured => "FRAC",
            Self::Explicit => "",
            Self::Crafted => "CRAFT",
        }
    }

    pub(super) fn is_property_kind(self) -> bool {
        matches!(
            self,
            Self::DefenceEs
                | Self::DefenceArmour
                | Self::DefenceEvasion
                | Self::DefenceWard
                | Self::DefenceBlock
                | Self::WeaponTotalDps
                | Self::WeaponPhysDps
                | Self::WeaponEleDps
                | Self::WeaponAps
                | Self::WeaponCrit
                | Self::ItemLevel
                | Self::GemLevel
                | Self::Links
                | Self::Quality
                | Self::Influence
        )
    }

    pub(super) fn domain_str(self) -> Option<&'static str> {
        match self {
            Self::Pseudo | Self::Influence => Some("pseudo"),
            Self::Enchant => Some("enchant"),
            Self::Implicit => Some("implicit"),
            Self::Fractured => Some("fractured"),
            Self::Explicit => Some("explicit"),
            Self::Crafted => Some("crafted"),
            _ => None,
        }
    }

    pub(super) fn is_stat_kind(self) -> bool {
        self.domain_str().is_some()
    }

    pub(super) fn trade_filter_target(self) -> Option<PropertyFilterTarget> {
        match self {
            Self::Links => Some(PropertyFilterTarget::Links),
            Self::Quality => Some(PropertyFilterTarget::Misc {
                field: "quality",
                round_clamp: Some((1.0, f64::INFINITY)),
            }),
            Self::ItemLevel => Some(PropertyFilterTarget::Misc {
                field: "ilvl",
                round_clamp: Some((1.0, 100.0)),
            }),
            Self::GemLevel => Some(PropertyFilterTarget::Misc {
                field: "gem_level",
                round_clamp: Some((1.0, 30.0)),
            }),
            Self::DefenceEs => Some(PropertyFilterTarget::Armour("es")),
            Self::DefenceArmour => Some(PropertyFilterTarget::Armour("ar")),
            Self::DefenceEvasion => Some(PropertyFilterTarget::Armour("ev")),
            Self::DefenceWard => Some(PropertyFilterTarget::Armour("ward")),
            Self::DefenceBlock => Some(PropertyFilterTarget::Armour("block")),
            Self::WeaponTotalDps => Some(PropertyFilterTarget::Weapon("dps")),
            Self::WeaponPhysDps => Some(PropertyFilterTarget::Weapon("pdps")),
            Self::WeaponEleDps => Some(PropertyFilterTarget::Weapon("edps")),
            Self::WeaponAps => Some(PropertyFilterTarget::Weapon("aps")),
            Self::WeaponCrit => Some(PropertyFilterTarget::Weapon("crit")),
            _ => None,
        }
    }
}

/// A single checkable modifier or property row inside an item's expandable Trade query drawer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckableQueryMod {
    pub id: String,
    pub kind: QueryModKind,
    pub raw_text: String,
    pub short_label: String,
    pub template: String,
    pub exact_lower: String,
    /// Direct GGG 3.29+ Trade stat ID (`explicit.stat_...`, `explicit.stat_1190333629|57197`, etc.).
    #[serde(default)]
    pub trade_hash: Option<String>,
    pub rolled_value: Option<f64>,
    #[serde(default)]
    pub roll_min: Option<f64>,
    #[serde(default)]
    pub roll_max: Option<f64>,
    #[serde(default)]
    pub is_max_roll: bool,
    #[serde(default)]
    pub is_constant_unique_mod: bool,
    /// True for Awakened PoE Trade `FilterTag.Variant` mods (unique-identifying rolls outside
    /// `fixedStats`, Timeless Jewel seeds, Forbidden Flame/Flesh, Light of Meaning, Impossible
    /// Escape, Thread of Hope rings, Megalomaniac notables, Watcher's Eye auras, Voices, etc.).
    #[serde(default)]
    pub is_variant_mod: bool,
    /// True for Timeless / Historic Jewel seed lines (`min = seed, max = seed`, `NotComparable`).
    #[serde(default)]
    pub is_timeless_seed: bool,
    /// Range-loosened bounds (Awakened `percentRollDelta` on Uniques, `-10%` on Rares).
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    /// Exact rolled-value floor/ceiling bounds (e.g. `>= 140`, `>= 16`, `<= 8`).
    pub exact_min: Option<f64>,
    pub exact_max: Option<f64>,
    /// When true, queries the exact rolled value floor (`exact_min`/`exact_max`) instead of range.
    pub exact_roll: bool,
    /// Optional option-table lookup text (e.g. Amulet Anoint `Allocates <Notable>`).
    pub option_text: Option<String>,
    pub priority: u8,
    /// User-toggleable checkbox state (initialized by the smart mod guesser).
    pub selected: bool,
    /// Whether our mod guesser auto-checked this modifier by default.
    pub auto_selected: bool,
}

impl CheckableQueryMod {
    /// Constructs a numeric property filter row with separate range-loosened and exact floor bounds.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn numeric_property(
        id: String,
        kind: QueryModKind,
        raw_text: String,
        short_label: String,
        val: f64,
        range_min: f64,
        priority: u8,
        auto_selected: bool,
    ) -> Self {
        Self {
            id,
            kind,
            raw_text,
            short_label,
            rolled_value: Some(val),
            range_min: Some(range_min),
            exact_min: Some(val),
            priority,
            selected: auto_selected,
            auto_selected,
            ..Self::default()
        }
    }

    /// Constructs an exact-floor property row (Links, Quality, ItemLevel, GemLevel).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn exact_property(
        id: String,
        kind: QueryModKind,
        raw_text: String,
        short_label: String,
        val: f64,
        is_max_roll: bool,
        priority: u8,
        auto_selected: bool,
    ) -> Self {
        Self {
            id,
            kind,
            raw_text,
            short_label,
            rolled_value: Some(val),
            is_max_roll,
            range_min: Some(val),
            exact_min: Some(val),
            exact_roll: true,
            priority,
            selected: auto_selected,
            auto_selected,
            ..Self::default()
        }
    }

    pub fn active_min_filter(&self) -> Option<f64> {
        if self.exact_roll {
            self.exact_min.or(self.range_min)
        } else {
            self.range_min.or(self.exact_min)
        }
    }

    pub fn active_max_filter(&self) -> Option<f64> {
        if self.exact_roll {
            self.exact_max.or(self.range_max)
        } else {
            self.range_max.or(self.exact_max)
        }
    }

    /// True when this numeric row supports switching between a loosened roll range and the exact
    /// rolled value floor via the per-mod `Exact` checkbox.
    pub fn has_exact_toggle(&self) -> bool {
        if self.rolled_value.is_none()
            || self.is_timeless_seed
            || matches!(
                self.kind,
                QueryModKind::Links
                    | QueryModKind::Quality
                    | QueryModKind::ItemLevel
                    | QueryModKind::GemLevel
                    | QueryModKind::Influence
            )
        {
            return false;
        }
        let min_differs = match (self.range_min, self.exact_min) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-4,
            (None, Some(_)) | (Some(_), None) => true,
            _ => false,
        };
        let max_differs = match (self.range_max, self.exact_max) {
            (Some(a), Some(b)) => (a - b).abs() > 1e-4,
            (None, Some(_)) | (Some(_), None) => true,
            _ => false,
        };
        min_differs || max_differs || self.is_max_roll
    }

    pub fn bound_preview(&self) -> String {
        let fmt_num = |n: f64| -> String {
            if (n - n.round()).abs() < 0.01 {
                format!("{}", n.round() as i64)
            } else {
                format!("{n:.1}")
            }
        };
        match (self.active_min_filter(), self.active_max_filter()) {
            (Some(mn), Some(mx)) if (mn - mx).abs() < 0.01 => format!("= {}", fmt_num(mn)),
            (Some(mn), Some(mx)) => format!("{}..{}", fmt_num(mn), fmt_num(mx)),
            (None, Some(mx)) => format!("<= {}", fmt_num(mx)),
            (Some(mn), None) => format!(">= {}", fmt_num(mn)),
            (None, None) => String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CharacterItemEstimate {
    pub item_id: String,
    pub slot_id: String,
    pub slot_label: String,
    pub name: String,
    pub base_type: String,
    pub frame_type: u8,
    pub ilvl: u16,
    pub icon: String,
    pub links: u8,
    pub corrupted: bool,
    pub is_relic: bool,
    /// All checkable properties & modifiers for this item (auto-checked by our mod guesser).
    pub mods: Vec<CheckableQueryMod>,
    /// When true, Trade queries add `corrupted: false` (non-corrupted listings only).
    pub include_non_corrupted: bool,
    /// When true, Trade queries filter by exact `base_type` (e.g. `Quicksilver Flask`,
    /// `Large Cluster Jewel`, `Lich's Circlet`); when false on Rares, queries by slot category.
    pub match_base_type: bool,
    /// Instant `poe.ninja` baseline price in Chaos (for Uniques).
    pub ninja_chaos: Option<f64>,
    pub ninja_variant: Option<String>,
    /// Live GGG Trade API estimate in Chaos.
    pub trade_chaos: Option<f64>,
    pub trade_listing_count: u32,
    pub trade_query_url: Option<String>,
    pub last_queried_mods: Vec<String>,
    /// True for Uniques whose `poe.ninja` variant price is already authoritative (e.g. 4-Flask Mageblood).
    pub is_ninja_nobrainer: bool,
    pub source: UniqueEstimateSource,
    pub note: String,
    pub checking: bool,
    pub error: Option<String>,
    /// User-recorded purchase price / cost basis persisted in SQLite (`character_gear_items`).
    #[serde(default)]
    pub paid_amount: Option<f64>,
    #[serde(default)]
    pub paid_currency: Option<String>,
    #[serde(default)]
    pub paid_chaos: Option<f64>,
    /// True once the user has manually edited this item's checkboxes/options (persisted in SQLite).
    #[serde(default)]
    pub user_customized: bool,
    /// True for socketed Skill Gems (`frame_type == 4`) listed in the Character `Gems` sub-tab.
    #[serde(default)]
    pub is_gem: bool,
    /// True for Support Gems (`Awakened ... Support`, `Enlighten Support`, etc.) so `Gems` groups
    /// Active gems first, then Support gems.
    #[serde(default)]
    pub is_support_gem: bool,
    #[serde(default)]
    pub gem_level: Option<u8>,
    #[serde(default)]
    pub gem_quality: Option<u8>,
    #[serde(default)]
    pub gem_imbued: bool,
    /// True for equipped Wickerman / league-mechanic Viscera (`frame_type == 15`) listed in the
    /// Character `Viscera` sub-tab.
    #[serde(default)]
    pub is_viscera: bool,
}

impl CharacterItemEstimate {
    pub fn to_query_prefs(&self) -> crate::db::GearQueryPrefs {
        crate::db::GearQueryPrefs {
            include_non_corrupted: self.include_non_corrupted,
            match_base_type: self.match_base_type,
            mods: self
                .mods
                .iter()
                .map(|m| crate::db::GearModPref {
                    id: m.id.clone(),
                    selected: m.selected,
                    exact_roll: m.exact_roll,
                })
                .collect(),
        }
    }

    pub fn is_unique(&self) -> bool {
        matches!(self.frame_type, 3 | 9 | 10)
    }

    /// Best available estimated value in Chaos (prefers live Trade price, then `poe.ninja`, then user-recorded Paid cost).
    pub fn effective_chaos(&self) -> Option<f64> {
        self.trade_chaos.or(self.ninja_chaos).or(self.paid_chaos)
    }

    /// Formats the user-recorded purchase cost (e.g. `"18 div"`, `"450c"`, `"Self-Found"`).
    pub fn formatted_paid(&self) -> Option<String> {
        match self.paid_currency.as_deref() {
            Some("self_found") => Some("Self-Found".to_string()),
            Some("divine") => self.paid_amount.map(|amt| {
                if (amt - amt.round()).abs() < 0.01 {
                    format!("{} div", amt.round() as i64)
                } else {
                    format!("{amt:.1} div")
                }
            }),
            Some("chaos") => self.paid_amount.map(|amt| format!("{}c", amt.round() as i64)),
            _ => None,
        }
    }

    pub fn selected_mod_summaries(&self) -> Vec<String> {
        self.mods
            .iter()
            .filter(|m| m.selected)
            .map(|m| {
                if m.is_max_roll {
                    format!("{} [MAX]", m.short_label)
                } else {
                    m.short_label.clone()
                }
            })
            .collect()
    }

    /// True when every toggleable numeric modifier on this item currently uses its exact roll floor.
    pub fn all_exact_rolls(&self) -> bool {
        let mut saw_any = false;
        for m in &self.mods {
            if m.has_exact_toggle() {
                saw_any = true;
                if !m.exact_roll {
                    return false;
                }
            }
        }
        saw_any
    }

    pub fn has_any_exact_toggle(&self) -> bool {
        self.mods.iter().any(CheckableQueryMod::has_exact_toggle)
    }
}

#[derive(Debug, Clone)]
pub struct TradeEstimateOutcome {
    pub trade_chaos: Option<f64>,
    pub listing_count: u32,
    pub query_url: Option<String>,
    pub matched_mods: Vec<String>,
    pub source: UniqueEstimateSource,
    pub note: String,
}
