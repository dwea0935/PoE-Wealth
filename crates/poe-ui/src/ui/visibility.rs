//! Declarative build-configurable UI visibility flags (`is_hidden`) per game mode.
//!
//! Hidden surfaces remain compiled and tested in the codebase and can be re-enabled
//! in `Cargo.toml` `[features]` (`poe2-account-auth`, `poe2-character-tab`,
//! `poe2-header-sync`, or `poe2-full-api`) with zero code removal.

use super::{GameMode, NavTab};

/// Visibility flag attached to a UI tab, card, or control surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UiVisibility {
    pub is_hidden: bool,
}

impl UiVisibility {
    pub const VISIBLE: Self = Self { is_hidden: false };

    #[inline]
    pub const fn from_enabled(enabled: bool) -> Self {
        Self {
            is_hidden: !enabled,
        }
    }
}

/// Complete per-game-mode visibility map for top-level tabs, header controls,
/// Overview cards, and Settings sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ModeUiVisibility {
    // Top-level folder tabs
    pub tab_overview: UiVisibility,
    pub tab_stash: UiVisibility,
    pub tab_goals: UiVisibility,
    pub tab_snapshots: UiVisibility,
    pub tab_character: UiVisibility,
    pub tab_settings: UiVisibility,

    // Top command bar objects
    pub header_character_picker: UiVisibility,
    pub header_sync_stash_btn: UiVisibility,
    pub header_sync_char_btn: UiVisibility,
    pub header_update_prices_btn: UiVisibility,
    pub header_oauth_badge: UiVisibility,

    // Overview dashboard objects
    pub overview_kpi_row: UiVisibility,
    pub overview_net_worth_chart: UiVisibility,
    pub overview_asset_allocation: UiVisibility,
    pub overview_top_holdings: UiVisibility,

    // Settings objects
    pub settings_onboarding_banner: UiVisibility,
    pub settings_account_auth: UiVisibility,
    pub settings_league_selector: UiVisibility,
    pub settings_character_selector: UiVisibility,
    pub settings_client_log_path: UiVisibility,
    pub settings_load_characters_btn: UiVisibility,
    pub settings_disconnect_account: UiVisibility,
    pub settings_include_gear_toggle: UiVisibility,
    pub settings_currency_rates: UiVisibility,
    pub settings_tracking_card: UiVisibility,
}

impl ModeUiVisibility {
    pub const fn all_visible() -> Self {
        Self {
            tab_overview: UiVisibility::VISIBLE,
            tab_stash: UiVisibility::VISIBLE,
            tab_goals: UiVisibility::VISIBLE,
            tab_snapshots: UiVisibility::VISIBLE,
            tab_character: UiVisibility::VISIBLE,
            tab_settings: UiVisibility::VISIBLE,
            header_character_picker: UiVisibility::VISIBLE,
            header_sync_stash_btn: UiVisibility::VISIBLE,
            header_sync_char_btn: UiVisibility::VISIBLE,
            header_update_prices_btn: UiVisibility::VISIBLE,
            header_oauth_badge: UiVisibility::VISIBLE,
            overview_kpi_row: UiVisibility::VISIBLE,
            overview_net_worth_chart: UiVisibility::VISIBLE,
            overview_asset_allocation: UiVisibility::VISIBLE,
            overview_top_holdings: UiVisibility::VISIBLE,
            settings_onboarding_banner: UiVisibility::VISIBLE,
            settings_account_auth: UiVisibility::VISIBLE,
            settings_league_selector: UiVisibility::VISIBLE,
            settings_character_selector: UiVisibility::VISIBLE,
            settings_client_log_path: UiVisibility::VISIBLE,
            settings_load_characters_btn: UiVisibility::VISIBLE,
            settings_disconnect_account: UiVisibility::VISIBLE,
            settings_include_gear_toggle: UiVisibility::VISIBLE,
            settings_currency_rates: UiVisibility::VISIBLE,
            settings_tracking_card: UiVisibility::VISIBLE,
        }
    }

    pub const fn poe2_from_build_config() -> Self {
        let auth = cfg!(feature = "poe2-account-auth");
        let char_tab = cfg!(feature = "poe2-character-tab");
        let header_sync = cfg!(feature = "poe2-header-sync");
        Self {
            tab_overview: UiVisibility::VISIBLE,
            tab_stash: UiVisibility::VISIBLE,
            tab_goals: UiVisibility::VISIBLE,
            tab_snapshots: UiVisibility::VISIBLE,
            tab_character: UiVisibility::from_enabled(char_tab),
            tab_settings: UiVisibility::VISIBLE,
            header_character_picker: UiVisibility::from_enabled(auth || char_tab),
            header_sync_stash_btn: UiVisibility::from_enabled(header_sync),
            header_sync_char_btn: UiVisibility::from_enabled(header_sync),
            header_update_prices_btn: UiVisibility::VISIBLE,
            header_oauth_badge: UiVisibility::from_enabled(auth),
            overview_kpi_row: UiVisibility::VISIBLE,
            overview_net_worth_chart: UiVisibility::VISIBLE,
            overview_asset_allocation: UiVisibility::VISIBLE,
            overview_top_holdings: UiVisibility::VISIBLE,
            settings_onboarding_banner: UiVisibility::from_enabled(auth),
            settings_account_auth: UiVisibility::from_enabled(auth),
            settings_league_selector: UiVisibility::VISIBLE,
            settings_character_selector: UiVisibility::from_enabled(auth),
            settings_client_log_path: UiVisibility::VISIBLE,
            settings_load_characters_btn: UiVisibility::from_enabled(auth),
            settings_disconnect_account: UiVisibility::from_enabled(auth),
            settings_include_gear_toggle: UiVisibility::from_enabled(char_tab),
            settings_currency_rates: UiVisibility::VISIBLE,
            settings_tracking_card: UiVisibility::VISIBLE,
        }
    }

    #[inline]
    pub const fn tab(&self, tab: NavTab) -> UiVisibility {
        match tab {
            NavTab::Overview => self.tab_overview,
            NavTab::Inventory => self.tab_stash,
            NavTab::Goals => self.tab_goals,
            NavTab::Snapshots => self.tab_snapshots,
            NavTab::Character => self.tab_character,
            NavTab::Settings => self.tab_settings,
        }
    }
}

/// Top-level visibility configuration stored on `PoeWealthApp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UiVisibilityConfig {
    pub poe1: ModeUiVisibility,
    pub poe2: ModeUiVisibility,
}

impl UiVisibilityConfig {
    pub const fn from_build_config() -> Self {
        Self {
            poe1: ModeUiVisibility::all_visible(),
            poe2: ModeUiVisibility::poe2_from_build_config(),
        }
    }

    #[cfg(test)]
    pub const fn all_visible() -> Self {
        Self {
            poe1: ModeUiVisibility::all_visible(),
            poe2: ModeUiVisibility::all_visible(),
        }
    }

    #[inline]
    pub const fn for_mode(&self, mode: GameMode) -> &ModeUiVisibility {
        match mode {
            GameMode::Poe1 => &self.poe1,
            GameMode::Poe2 => &self.poe2,
        }
    }
}
