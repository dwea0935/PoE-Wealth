//! Commands sent from the UI thread to the background `TrackerRuntime`.

use std::sync::Arc;
use crate::config::{AppConfig, CurrencyRatePair};
use crate::db::Poe2VirtualItem;
use poe_core::models::snapshot::ArchivedSnapshotPayload;
use crate::goals::GoalDetailsPayload;
use crate::login_window::WebLoginResult;
use crate::oauth::OAuthTokenBundle;
use crate::poe2_api::{GggAccountProfile, Poe2LeagueCatalog};
use crate::poe2_pricing::Poe2PriceTable;
use crate::poe2_screenshot::ScreenshotParseResult;
use crate::poe_api::{CharacterGearSnapshot, CharacterSummary};
use crate::trade_pricing::{TradeEstimateOutcome, UniqueRollIndex};
use crate::updater::AvailableUpdateInfo;
use super::BatchEstimateKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GameEdition {
    Poe1,
    Poe2,
}

#[derive(Debug)]
pub enum TrackerCommand {
    RefreshPrices {
        force: bool,
    },
    FetchLeagues,
    FetchCharacters,
    FetchCharacterGear,
    CharacterGearLoaded {
        character_name: String,
        result: Result<(CharacterGearSnapshot, Option<String>), String>,
    },
    /// Rebuilds immediate `poe.ninja` baselines when switching active weapon set (`I | II`).
    SyncCharacterUniqueBaselines {
        weapon_set_two: bool,
    },
    /// Toggles a single checkable modifier in an item's Trade query checklist.
    ToggleCharacterItemMod {
        item_id: String,
        mod_id: String,
    },
    /// Toggles exact-roll vs roll-range floor on a single numeric modifier.
    ToggleCharacterItemModExact {
        item_id: String,
        mod_id: String,
    },
    /// Sets exact-roll vs roll-range floor across all toggleable numeric modifiers on one item.
    SetCharacterItemAllExact {
        item_id: String,
        exact: bool,
    },
    /// Toggles per-item Trade query options (`Non-corrupted` / `Exact Base`).
    ToggleCharacterItemOption {
        item_id: String,
        include_non_corrupted: Option<bool>,
        match_base_type: Option<bool>,
    },
    /// Records or updates user purchase cost (`"divine"`, `"chaos"`, `"self_found"`, or `"dismissed"`)
    /// for a character gear item in SQLite and dismisses any pending upgrade prompt for that item ID.
    RecordCharacterGearCost {
        item_id: String,
        amount: Option<f64>,
        currency: String,
    },
    /// Background refresh of `poe.ninja` Unique `(min, max)` roll bounds (zero GGG quota).
    UniqueRollsLoaded(Arc<UniqueRollIndex>),
    /// Runs an on-demand Trade API query for one item (Unique, Rare, Cluster Jewel, or Flask)
    /// using its exact checked modifiers.
    EstimateSingleCharacterItem {
        item_id: String,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API roll-matched estimates for equipped gear.
    EstimateCharacterUniques {
        weapon_set_two: bool,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API estimates for equipped Skill Gems.
    EstimateCharacterGems {
        weapon_set_two: bool,
    },
    /// Runs throttled, rate-limit-aware GGG Trade API estimates for equipped Viscera.
    EstimateCharacterViscera,
    /// Adds or replaces one equipped Viscera slot manually (via dropdown search or Ctrl+C paste).
    AddManualViscera(Box<crate::poe_api::CharacterItem>),
    /// Removes a manually tracked Viscera slot for the active character.
    RemoveManualViscera {
        slot_id: String,
    },
    /// Imports equipped Wickerman Viscera slots from a `pobb.in` link or raw PoB share code.
    ImportVisceraFromPob(String),
    /// Internal async completion for `ImportVisceraFromPob`.
    PobVisceraImportFinished {
        character_name: String,
        league: String,
        result: Result<Vec<crate::poe_api::CharacterItem>, String>,
    },
    CancelEstimateCharacterUniques,
    CharacterUniqueEstimateUpdated {
        character_name: String,
        item_id: String,
        progress: Option<(usize, usize)>,
        outcome: Result<TradeEstimateOutcome, String>,
    },
    CharacterUniqueEstimateFinished {
        character_name: String,
        item_ids: Vec<String>,
        cancelled: bool,
        kind: BatchEstimateKind,
    },
    FetchStashTabList,
    RefreshTrackedStash,
    TakeAutoSnapshot,
    DeleteSnapshot(i64),
    CompactDatabase,
    /// On-demand / settled-viewport decompression request gated by monotonic `req_seq` ("latest wins").
    RequestArchivedSnapshotDetails {
        req_seq: u64,
        requests: Vec<(i64, u8)>,
    },
    ArchivedSnapshotDetailsLoaded {
        req_seq: u64,
        epoch: u64,
        loaded: Vec<(i64, ArchivedSnapshotPayload)>,
    },
    ResetSession,
    SaveSettings {
        config: AppConfig,
        new_poesessid: Option<String>,
    },
    SelectCharacter(String),
    /// Updates the exact set of checked stash tabs queried from GGG & included in valuation.
    UpdateTrackedTabs(Vec<String>),
    UpdateCurrencyRatePairs(Vec<CurrencyRatePair>),
    AddTrackedGoal {
        name: String,
        variant: String,
        raw_category: String,
    },
    RemoveTrackedGoal(i64),
    SetActiveGoal(i64),
    SetGoalQuantity {
        id: i64,
        qty: u32,
    },
    ToggleGoalNotify(i64),
    TestGoalNotification(i64),
    RefreshGoalDetails(i64),
    GoalDetailsLoaded {
        id: i64,
        payload: GoalDetailsPayload,
    },
    LaunchWebLogin,
    WebLoginCompleted(Result<Option<WebLoginResult>, String>),
    /// Confirms (`confirm_organic = true`) or rejects/clamps (`confirm_organic = false`) a quarantined price spike.
    ResolvePriceSpike {
        item_key: String,
        confirm_organic: bool,
    },
    /// Retroactively scrubs a recorded price spike excursion starting at `(snapshot_id, item_name)`
    /// across SQLite snapshots, rolling baselines, and live spike guards.
    RevertSnapshotPriceSpike {
        snapshot_id: i64,
        item_name: String,
    },
    /// Revokes local POESESSID, clears SQLite tables & saved config, and resets back to default state.
    DisconnectAccount,
    /// Launches official GGG OAuth 2.1 PKCE browser sign-in flow for PoE 2 (and shared GGG profile).
    LaunchOAuthLogin,
    /// Cancels an in-flight GGG OAuth 2.1 loopback sign-in listener.
    CancelOAuthLogin,
    /// Internal async completion of `LaunchOAuthLogin`.
    OAuthLoginCompleted(Result<Box<OAuthTokenBundle>, String>),
    /// Fetches live public PoE 2 leagues from GGG Trade 2 and `poe.ninja/poe2`.
    FetchPoe2Leagues,
    /// Internal async completion of `FetchPoe2Leagues`.
    Poe2PublicLeaguesLoaded(Result<Poe2LeagueCatalog, String>),
    /// Fetches GGG OAuth `/profile`, `/account/leagues/poe2`, and `/character/poe2`.
    FetchPoe2Characters,
    /// Internal async completion of `FetchPoe2Characters`.
    Poe2AccountDataLoaded {
        profile: Result<GggAccountProfile, String>,
        leagues: Result<Vec<String>, String>,
        characters: Result<Vec<CharacterSummary>, String>,
    },
    /// Selects the active Path of Exile 2 league and auto-selects the highest-level character in it.
    SelectPoe2League(String),
    /// Selects the active Path of Exile 2 character.
    SelectPoe2Character(String),
    /// Saves PoE 2 Settings fields (shared GGG account tag, PoE 2 league/character/log path).
    SavePoe2Settings {
        account_name: String,
        poe2_league: String,
        poe2_character_name: String,
        poe2_client_log_path: String,
    },
    /// Fetches live `poe.ninja/poe2` prices across all 14 exchange categories + Trade 2 official icons.
    RefreshPoe2Prices {
        force: bool,
    },
    /// Internal async completion of `RefreshPoe2Prices`.
    Poe2PricesLoaded {
        requested_league: String,
        result: Result<Box<Poe2PriceTable>, String>,
    },
    /// Persists customizable PoE 2 Overview currency conversion pairs (1 to 3 pairs).
    UpdatePoe2CurrencyRatePairs(Vec<CurrencyRatePair>),
    AddPoe2TrackedGoal {
        name: String,
        raw_category: String,
    },
    RemovePoe2TrackedGoal(i64),
    SetPoe2ActiveGoal(i64),
    SetPoe2GoalQuantity {
        id: i64,
        qty: u32,
    },
    SetPoe2GoalVariant {
        id: i64,
        variant: String,
    },
    TogglePoe2GoalNotify(i64),
    TestPoe2GoalNotification(i64),
    RefreshPoe2GoalDetails(i64),
    Poe2GoalDetailsLoaded {
        id: i64,
        db_league_key: String,
        payload: GoalDetailsPayload,
    },
    /// Saves local `screenshot-consent.json` after verifying the exact user-typed agreement line.
    AcceptScreenshotConsent(String),
    /// Grants or revokes interactive screen-region capture permission in `screenshot-consent.json`.
    SetPoe2ScreenCaptureConsent(bool),
    /// Deletes `screenshot-consent.json` and disables offline screenshot import immediately.
    RevokeScreenshotConsent,
    /// Creates a new user-managed virtual PoE 2 stash tab in SQLite.
    CreatePoe2Tab {
        name: String,
        tab_kind: String,
    },
    /// Updates a virtual PoE 2 stash tab's name and specialty layout kind.
    UpdatePoe2TabMeta {
        tab_id: String,
        name: String,
        tab_kind: String,
    },
    /// Toggles whether a virtual PoE 2 stash tab contributes to live Net Worth & Snapshots.
    TogglePoe2TabIncluded {
        tab_id: String,
        included: bool,
    },
    /// Deletes a virtual PoE 2 stash tab and all its items.
    DeletePoe2Tab(String),
    /// Parses a user-supplied screenshot (file picker, drag-and-drop, or explicit clipboard paste) offline.
    ParsePoe2ScreenshotBytes {
        tab_id: String,
        tab_kind: String,
        sub_tab: String,
        source_label: String,
        bytes: Vec<u8>,
    },
    /// Internal async completion of offline screenshot parsing.
    Poe2ScreenshotParsed(Result<Box<ScreenshotParseResult>, String>),
    /// Dismisses the pending screenshot review preview without modifying any tab.
    DismissPoe2ScreenshotPreview,
    /// Applies user-verified items from a screenshot review to a virtual PoE 2 stash tab.
    ApplyPoe2ParsedTab {
        tab_id: String,
        sub_tab: String,
        merge: bool,
        items: Vec<Poe2VirtualItem>,
        take_snapshot: bool,
    },
    /// Manually adds or increments an item stack inside a virtual PoE 2 stash tab.
    AddPoe2ManualItem {
        tab_id: String,
        sub_tab: String,
        name: String,
        quantity: u32,
    },
    /// Removes one item row from a virtual PoE 2 stash tab.
    DeletePoe2Item(i64),
    /// Records a PoE 2 economy snapshot from all currently included virtual stash tabs.
    TakePoe2Snapshot,
    /// Deletes one recorded PoE 2 economy snapshot.
    DeletePoe2Snapshot(i64),
    /// Checks `poewealth.cc/api/latest.json` (with GitHub Releases fallback) for a newer release.
    CheckForUpdates,
    /// Internal async completion of `CheckForUpdates`.
    UpdateCheckFinished(Result<Option<Box<AvailableUpdateInfo>>, String>),
    /// Toggles opt-in startup update checking and persists `config.json`.
    SetAutoCheckUpdates(bool),
    /// Switches the active UI language (`en` / `uk` / `ru`) live and persists `config.json`.
    SetLanguage(crate::i18n::AppLanguage),
    /// Linux-only: downloads, SHA-256 verifies, and atomically replaces the running executable.
    #[cfg(target_os = "linux")]
    InstallLinuxUpdate(Box<AvailableUpdateInfo>),
    /// Linux-only internal async completion of `InstallLinuxUpdate`.
    #[cfg(target_os = "linux")]
    LinuxUpdateFinished(Result<(String, std::path::PathBuf), String>),
}

