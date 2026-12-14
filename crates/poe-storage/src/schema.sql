PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA auto_vacuum = INCREMENTAL;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -8000;
PRAGMA mmap_size = 67108864;

CREATE TABLE IF NOT EXISTS characters (
    league      TEXT NOT NULL,
    name        TEXT NOT NULL,
    class       TEXT NOT NULL,
    level       INTEGER NOT NULL,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (league, name)
);

CREATE TABLE IF NOT EXISTS stash_tabs (
    league          TEXT NOT NULL,
    tab_id          TEXT NOT NULL,
    tab_index       INTEGER NOT NULL,
    name            TEXT NOT NULL,
    tab_type        TEXT NOT NULL,
    color_r         INTEGER,
    color_g         INTEGER,
    color_b         INTEGER,
    hidden          INTEGER NOT NULL DEFAULT 0,
    last_synced_at  TEXT,
    PRIMARY KEY (league, tab_id)
);

CREATE TABLE IF NOT EXISTS stash_items (
    league            TEXT NOT NULL,
    tab_id            TEXT NOT NULL,
    slot_seq          INTEGER NOT NULL,
    item_uid          TEXT NOT NULL,
    display_name      TEXT NOT NULL,
    base_type         TEXT NOT NULL,
    stack_size        INTEGER NOT NULL,
    frame_type        INTEGER NOT NULL,
    ilvl              INTEGER NOT NULL,
    corrupted         INTEGER NOT NULL,
    identified        INTEGER NOT NULL,
    links             INTEGER NOT NULL,
    gem_level         INTEGER,
    gem_quality       INTEGER,
    map_tier          INTEGER,
    map_hint          TEXT,
    flask_count_hint  INTEGER,
    inventory_id      TEXT NOT NULL,
    source_tab        TEXT NOT NULL,
    icon              TEXT NOT NULL,
    tooltip_json      TEXT,
    updated_at        TEXT NOT NULL,
    PRIMARY KEY (league, tab_id, slot_seq)
);
DROP INDEX IF EXISTS idx_stash_items_league;

CREATE TABLE IF NOT EXISTS backpack_items (
    league            TEXT NOT NULL,
    character_name    TEXT NOT NULL,
    slot_seq          INTEGER NOT NULL,
    item_uid          TEXT NOT NULL,
    display_name      TEXT NOT NULL,
    base_type         TEXT NOT NULL,
    stack_size        INTEGER NOT NULL,
    frame_type        INTEGER NOT NULL,
    ilvl              INTEGER NOT NULL,
    corrupted         INTEGER NOT NULL,
    identified        INTEGER NOT NULL,
    links             INTEGER NOT NULL,
    gem_level         INTEGER,
    gem_quality       INTEGER,
    map_tier          INTEGER,
    map_hint          TEXT,
    flask_count_hint  INTEGER,
    inventory_id      TEXT NOT NULL,
    source_tab        TEXT NOT NULL,
    icon              TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    PRIMARY KEY (league, character_name, slot_seq)
);

CREATE TABLE IF NOT EXISTS net_worth_snapshots (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    league          TEXT NOT NULL,
    timestamp       TEXT NOT NULL,
    total_chaos     REAL NOT NULL,
    divine_chaos    REAL NOT NULL,
    stash_chaos     REAL NOT NULL,
    backpack_chaos  REAL NOT NULL,
    item_count      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_nw_league_ts ON net_worth_snapshots (league, timestamp);

CREATE TABLE IF NOT EXISTS runs (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    league          TEXT NOT NULL,
    character_name  TEXT NOT NULL,
    started_at      TEXT NOT NULL,
    ended_at        TEXT NOT NULL,
    duration_secs   INTEGER NOT NULL,
    zone            TEXT NOT NULL,
    total_chaos     REAL NOT NULL,
    divine_chaos    REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_runs_league_ts ON runs (league, ended_at);

CREATE TABLE IF NOT EXISTS run_loot (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id      INTEGER NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    category    TEXT NOT NULL,
    quantity    INTEGER NOT NULL,
    unit_chaos  REAL NOT NULL,
    total_chaos REAL NOT NULL,
    icon        TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_run_loot_run ON run_loot (run_id);

CREATE TABLE IF NOT EXISTS economy_snapshots (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    league            TEXT NOT NULL,
    timestamp         TEXT NOT NULL,
    duration_secs     INTEGER NOT NULL DEFAULT 0,
    total_chaos       REAL NOT NULL,
    delta_chaos       REAL NOT NULL DEFAULT 0.0,
    divine_chaos      REAL NOT NULL,
    stash_chaos       REAL NOT NULL,
    backpack_chaos    REAL NOT NULL,
    item_count        INTEGER NOT NULL,
    trigger_kind      TEXT NOT NULL DEFAULT 'manual',
    build_chaos       REAL NOT NULL DEFAULT 0.0,
    build_delta_chaos REAL NOT NULL DEFAULT 0.0,
    gear_chaos        REAL NOT NULL DEFAULT 0.0,
    gems_chaos        REAL NOT NULL DEFAULT 0.0,
    archive_tier      INTEGER NOT NULL DEFAULT 0,
    flow_count        INTEGER NOT NULL DEFAULT 0,
    price_count       INTEGER NOT NULL DEFAULT 0,
    build_character   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_econ_snap_league_ts ON economy_snapshots (league, timestamp);

CREATE TABLE IF NOT EXISTS snapshot_deltas (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    snapshot_id     INTEGER NOT NULL REFERENCES economy_snapshots(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    category        TEXT NOT NULL,
    quantity        INTEGER NOT NULL,
    unit_chaos      REAL NOT NULL,
    total_chaos     REAL NOT NULL,
    icon            TEXT NOT NULL DEFAULT '',
    delta_kind      TEXT NOT NULL DEFAULT 'flow',
    prev_unit_chaos REAL NOT NULL DEFAULT 0.0
);
CREATE INDEX IF NOT EXISTS idx_snap_deltas_snap ON snapshot_deltas (snapshot_id);

CREATE TABLE IF NOT EXISTS snapshot_baseline_items (
    league      TEXT NOT NULL,
    item_key    TEXT NOT NULL,
    name        TEXT NOT NULL,
    category    TEXT NOT NULL,
    quantity    INTEGER NOT NULL,
    unit_chaos  REAL NOT NULL,
    icon        TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (league, item_key)
);

CREATE TABLE IF NOT EXISTS price_spike_guards (
    league          TEXT NOT NULL,
    item_key        TEXT NOT NULL,
    item_name       TEXT NOT NULL DEFAULT '',
    category        TEXT NOT NULL DEFAULT '',
    safe_unit_chaos REAL NOT NULL DEFAULT 0.0,
    decision        TEXT NOT NULL DEFAULT 'none',
    decided_chaos   REAL NOT NULL DEFAULT 0.0,
    updated_at      TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (league, item_key)
);

CREATE TABLE IF NOT EXISTS tracked_goals (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    league              TEXT NOT NULL,
    name                TEXT NOT NULL,
    variant             TEXT NOT NULL DEFAULT '',
    raw_category        TEXT NOT NULL DEFAULT '',
    target_qty          INTEGER NOT NULL DEFAULT 1,
    is_active_goal      INTEGER NOT NULL DEFAULT 0,
    notify_on_reach     INTEGER NOT NULL DEFAULT 0,
    notified_reached    INTEGER NOT NULL DEFAULT 0,
    added_at            TEXT NOT NULL,
    icon                TEXT NOT NULL DEFAULT '',
    base_type           TEXT NOT NULL DEFAULT '',
    level_required      INTEGER,
    item_class          INTEGER NOT NULL DEFAULT 3,
    properties_json     TEXT NOT NULL DEFAULT '[]',
    enchant_mods_json   TEXT NOT NULL DEFAULT '[]',
    implicit_mods_json  TEXT NOT NULL DEFAULT '[]',
    explicit_mods_json  TEXT NOT NULL DEFAULT '[]',
    mutated_mods_json   TEXT NOT NULL DEFAULT '[]',
    sec_descr           TEXT NOT NULL DEFAULT '',
    corrupted           INTEGER NOT NULL DEFAULT 0,
    flavour_text        TEXT NOT NULL DEFAULT '',
    description         TEXT NOT NULL DEFAULT '',
    tooltip_rev         INTEGER NOT NULL DEFAULT 0,
    listing_count       INTEGER NOT NULL DEFAULT 0,
    last_unit_chaos     REAL NOT NULL DEFAULT 0.0,
    history_json        TEXT NOT NULL DEFAULT '[]',
    UNIQUE (league, name, variant)
);
DROP INDEX IF EXISTS idx_goals_league;

CREATE TABLE IF NOT EXISTS character_gear_items (
    league              TEXT NOT NULL,
    character_name      TEXT NOT NULL,
    item_id             TEXT NOT NULL,
    item_kind           TEXT NOT NULL DEFAULT 'gear',
    slot_id             TEXT NOT NULL,
    name                TEXT NOT NULL,
    base_type           TEXT NOT NULL,
    frame_type          INTEGER NOT NULL DEFAULT 0,
    icon                TEXT NOT NULL DEFAULT '',
    currently_equipped  INTEGER NOT NULL DEFAULT 1,
    first_seen_at       TEXT NOT NULL,
    last_seen_at        TEXT NOT NULL,
    paid_amount         REAL,
    paid_currency       TEXT,
    paid_chaos          REAL,
    replaced_name       TEXT,
    trade_chaos         REAL,
    trade_listing_count INTEGER NOT NULL DEFAULT 0,
    trade_query_url     TEXT,
    trade_note          TEXT,
    trade_checked_at    TEXT,
    ninja_chaos         REAL,
    query_prefs_json    TEXT,
    PRIMARY KEY (league, character_name, item_id)
);
CREATE INDEX IF NOT EXISTS idx_char_gear_lookup
    ON character_gear_items (league, character_name, currently_equipped);

CREATE TABLE IF NOT EXISTS character_gear_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    league          TEXT NOT NULL,
    character_name  TEXT NOT NULL,
    timestamp       TEXT NOT NULL,
    event_kind      TEXT NOT NULL,
    item_kind       TEXT NOT NULL DEFAULT 'gear',
    slot_id         TEXT NOT NULL,
    new_item_id     TEXT NOT NULL DEFAULT '',
    new_name        TEXT NOT NULL DEFAULT '',
    new_base_type   TEXT NOT NULL DEFAULT '',
    new_frame_type  INTEGER NOT NULL DEFAULT 0,
    new_icon        TEXT NOT NULL DEFAULT '',
    old_item_id     TEXT NOT NULL DEFAULT '',
    old_name        TEXT NOT NULL DEFAULT '',
    old_est_chaos   REAL NOT NULL DEFAULT 0.0,
    new_est_chaos   REAL NOT NULL DEFAULT 0.0,
    paid_chaos      REAL,
    paid_currency   TEXT,
    divine_chaos    REAL NOT NULL DEFAULT 190.0,
    snapshot_id     INTEGER REFERENCES economy_snapshots(id) ON DELETE SET NULL,
    queued          INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_char_gear_events_lookup
    ON character_gear_events (league, character_name, timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_char_gear_events_league_ts
    ON character_gear_events (league, timestamp DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_char_gear_events_new_item
    ON character_gear_events (league, character_name, new_item_id);
CREATE INDEX IF NOT EXISTS idx_char_gear_events_snap
    ON character_gear_events (snapshot_id);

CREATE TABLE IF NOT EXISTS character_equipment_cache (
    league          TEXT NOT NULL,
    character_name  TEXT NOT NULL,
    snapshot_json   TEXT NOT NULL,
    synced_at       TEXT NOT NULL,
    PRIMARY KEY (league, character_name)
);

CREATE TABLE IF NOT EXISTS character_manual_viscera (
    league          TEXT NOT NULL,
    character_name  TEXT NOT NULL,
    slot_id         TEXT NOT NULL,
    item_json       TEXT NOT NULL,
    updated_at      TEXT NOT NULL,
    PRIMARY KEY (league, character_name, slot_id)
);

CREATE TABLE IF NOT EXISTS poe2_characters (
    league      TEXT NOT NULL,
    name        TEXT NOT NULL,
    class       TEXT NOT NULL,
    level       INTEGER NOT NULL,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (league, name)
);

CREATE TABLE IF NOT EXISTS poe2_stash_tabs (
    id              TEXT PRIMARY KEY,
    league          TEXT NOT NULL,
    name            TEXT NOT NULL,
    tab_kind        TEXT NOT NULL DEFAULT 'Currency',
    sort_order      INTEGER NOT NULL DEFAULT 0,
    included        INTEGER NOT NULL DEFAULT 1,
    last_scanned_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_poe2_tabs_league
    ON poe2_stash_tabs (league, sort_order);

CREATE TABLE IF NOT EXISTS poe2_stash_items (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    tab_id      TEXT NOT NULL REFERENCES poe2_stash_tabs(id) ON DELETE CASCADE,
    league      TEXT NOT NULL,
    sub_tab     TEXT NOT NULL DEFAULT '',
    name        TEXT NOT NULL,
    category    TEXT NOT NULL DEFAULT 'Currency',
    quantity    INTEGER NOT NULL DEFAULT 1,
    icon        TEXT NOT NULL DEFAULT '',
    confidence  REAL NOT NULL DEFAULT 1.0
);
CREATE INDEX IF NOT EXISTS idx_poe2_items_league_tab
    ON poe2_stash_items (league, tab_id);

CREATE TABLE IF NOT EXISTS poe2_snapshots (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    league          TEXT NOT NULL,
    timestamp       TEXT NOT NULL,
    total_exalted   REAL NOT NULL,
    divine_exalted  REAL NOT NULL,
    delta_exalted   REAL NOT NULL DEFAULT 0.0,
    item_count      INTEGER NOT NULL DEFAULT 0,
    trigger_kind    TEXT NOT NULL DEFAULT 'manual',
    items_json      TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX IF NOT EXISTS idx_poe2_snapshots_league
    ON poe2_snapshots (league, id DESC);

CREATE TABLE IF NOT EXISTS snapshot_filtered_spikes (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    snapshot_id     INTEGER NOT NULL REFERENCES economy_snapshots(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    category        TEXT NOT NULL DEFAULT '',
    quantity        INTEGER NOT NULL DEFAULT 1,
    raw_unit_chaos  REAL NOT NULL,
    safe_unit_chaos REAL NOT NULL,
    avoided_chaos   REAL NOT NULL,
    action_kind     TEXT NOT NULL DEFAULT 'clamped',
    reason          TEXT NOT NULL DEFAULT '',
    icon            TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_snap_filtered_spikes_sid
    ON snapshot_filtered_spikes (snapshot_id);
