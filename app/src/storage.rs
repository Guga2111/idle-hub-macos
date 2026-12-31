use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use uuid::Uuid;

use crate::catalog::{Catalog, CatalogSnapshot};
use crate::game_modules::pokeafk::models::{
    AccountBagState, BagItemEntry, CurrentHuntSnapshot, DiagnosticSample, EncounterFilter,
    EncounterKind, EncounterRecord, EncounterSummary, EngineCacheEntry, FarmSession,
    FarmSessionSource, MeasuredHuntStats, NewDiagnosticSample, NewEncounterRecord, NewRadarHit,
    NewXpSnapshot, PokeAfkBackupBundle, PokeAfkBackupImportReport, PokeAfkDockMode,
    PokemonSnapshot, RadarHit, RadarRule, TrainerState, XpSnapshot, MAX_DIAGNOSTIC_SAMPLES,
    MIN_MEASURED_SESSION_MINUTES, POKEAFK_BACKUP_SCHEMA_VERSION,
};
use crate::model::{
    sanitize_optional_label, AccountProfile, GameGroup, HubError, NewSessionEvent, SessionEvent,
    SessionEventKind, SidebarMode, SidebarState, ViewMode, MAX_CONCURRENT_SESSIONS_PER_GAME,
};
use crate::settings::{
    clamp_zoom_percent, AppSettings, AudioMuteMode, DesignTheme, DEFAULT_DISCONNECT_REOPEN_SECS,
    DEFAULT_FREEZE_TIMEOUT_SECS, DEFAULT_ZOOM_PERCENT,
};
use crate::url_policy::ValidatedGameUrl;

const SELECTED_ACCOUNT_KEY: &str = "selected_account_id";
const VIEW_MODE_KEY: &str = "view_mode";
const SIDEBAR_MODE_KEY: &str = "sidebar_mode";
const SIDEBAR_LAST_VISIBLE_KEY: &str = "sidebar_last_visible";
const WEB_PANEL_DATA_STORE_KEY: &str = "web_panel_data_store_uuid";
const LIVE_PANEL_WIDTH_KEY: &str = "live_panel_width";
const DESIGN_THEME_KEY: &str = "design_theme";
const AUDIO_MUTE_MODE_KEY: &str = "audio_mute_mode";
const AUTO_REOPEN_ENABLED_KEY: &str = "auto_reopen_enabled";
const FREEZE_TIMEOUT_SECS_KEY: &str = "freeze_timeout_secs";
const DISCONNECT_REOPEN_SECS_KEY: &str = "disconnect_reopen_secs";
const OPEN_ACCOUNTS_ON_STARTUP_KEY: &str = "open_accounts_on_startup";
const ALERTS_ENABLED_KEY: &str = "alerts_enabled";
const ALERT_SOUND_ENABLED_KEY: &str = "alert_sound_enabled";
const RAM_ALERT_THRESHOLD_MB_KEY: &str = "ram_alert_threshold_mb";
const AUTO_OPTIMIZE_RAM_HOURS_KEY: &str = "auto_optimize_ram_hours";
const VOTE_REMINDER_ENABLED_KEY: &str = "vote_reminder_enabled";
const POKEAFK_ALERT_PREFS_KEY: &str = "pokeafk_alert_prefs";
const LIVE_QUEUE_KEY: &str = "live_queue";
const ACCOUNT_EXTENSIONS_KEY: &str = "account_extensions";
const MONITOR_PINNED_KEY: &str = "hunt_monitor_pinned";
const LAST_UPDATE_CHECK_AT_KEY: &str = "last_update_check_at";
const DISMISSED_UPDATE_VERSION_KEY: &str = "dismissed_update_version";
const POKEAFK_DIAGNOSTIC_ENABLED_KEY: &str = "pokeafk_diagnostic_enabled";
const POKEAFK_DOCK_MODE_KEY: &str = "pokeafk_dock_mode";
const MAX_STORED_SESSION_EVENTS: i64 = 1_000;

pub struct HubStorage {
    conn: Connection,
}

impl HubStorage {
    pub fn open(db_path: &Path) -> Result<Self, HubError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|err| HubError::Storage(format!("falha ao criar diretório: {err}")))?;
            }
        }
        let conn = Connection::open(db_path)
            .map_err(|err| HubError::Storage(format!("falha ao abrir SQLite: {err}")))?;
        let storage = Self { conn };
        storage.init_schema()?;
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self, HubError> {
        let conn = Connection::open_in_memory()
            .map_err(|err| HubError::Storage(format!("falha ao abrir SQLite em memória: {err}")))?;
        let storage = Self { conn };
        storage.init_schema()?;
        Ok(storage)
    }

    fn init_schema(&self) -> Result<(), HubError> {
        self.conn
            .execute_batch(
                "
                PRAGMA foreign_keys = ON;
                PRAGMA journal_mode = WAL;
                PRAGMA busy_timeout = 5000;

                CREATE TABLE IF NOT EXISTS game_groups (
                    id TEXT PRIMARY KEY NOT NULL,
                    group_key TEXT NOT NULL UNIQUE,
                    name TEXT NOT NULL,
                    created_at INTEGER NOT NULL
                );

                CREATE TABLE IF NOT EXISTS account_profiles (
                    id TEXT PRIMARY KEY NOT NULL,
                    group_id TEXT NOT NULL REFERENCES game_groups(id) ON DELETE CASCADE,
                    account_name TEXT NOT NULL,
                    url TEXT NOT NULL,
                    data_store_uuid TEXT NOT NULL UNIQUE,
                    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    zoom_percent INTEGER NOT NULL DEFAULT 100,
                    is_muted INTEGER NOT NULL DEFAULT 0 CHECK (is_muted IN (0, 1)),
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_account_profiles_group_id
                    ON account_profiles(group_id, sort_order, created_at);

                CREATE TABLE IF NOT EXISTS app_state (
                    key TEXT PRIMARY KEY NOT NULL,
                    value TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS session_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    account_id TEXT NOT NULL REFERENCES account_profiles(id) ON DELETE CASCADE,
                    game_name TEXT NOT NULL,
                    account_name TEXT NOT NULL,
                    data_store_uuid TEXT NOT NULL,
                    event_kind TEXT NOT NULL,
                    detail TEXT NOT NULL,
                    attempt_number INTEGER,
                    max_attempts INTEGER,
                    backoff_ms INTEGER,
                    created_at INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_session_events_created_at
                    ON session_events(created_at DESC, id DESC);

                CREATE INDEX IF NOT EXISTS idx_session_events_account_id
                    ON session_events(account_id, created_at DESC, id DESC);

                -- Última versão do catálogo obtida do serviço do hub (linha única).
                CREATE TABLE IF NOT EXISTS catalog_snapshot (
                    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
                    version TEXT NOT NULL,
                    etag TEXT,
                    body TEXT NOT NULL,
                    fetched_at INTEGER NOT NULL,
                    checked_at INTEGER NOT NULL
                );
                ",
            )
            .map_err(|err| HubError::Storage(format!("falha ao inicializar esquema: {err}")))?;

        let user_version: i64 = self
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .map_err(|err| HubError::Storage(format!("falha ao consultar versão: {err}")))?;
        if user_version < 4 {
            let existing_cols = table_column_names(&self.conn, "account_profiles")?;
            if !existing_cols.contains("zoom_percent") {
                self.conn
                    .execute_batch(
                        "ALTER TABLE account_profiles ADD COLUMN zoom_percent INTEGER NOT NULL DEFAULT 100;",
                    )
                    .map_err(|err| {
                        HubError::Storage(format!("falha na migração v4 (zoom_percent): {err}"))
                    })?;
            }
            if !existing_cols.contains("is_muted") {
                self.conn
                    .execute_batch(
                        "ALTER TABLE account_profiles ADD COLUMN is_muted INTEGER NOT NULL DEFAULT 0 CHECK (is_muted IN (0, 1));",
                    )
                    .map_err(|err| {
                        HubError::Storage(format!("falha na migração v4 (is_muted): {err}"))
                    })?;
            }
            self.conn
                .execute_batch("PRAGMA user_version = 4;")
                .map_err(|err| HubError::Storage(format!("falha ao gravar user_version: {err}")))?;
        }
        if user_version < 5 {
            self.conn
                .execute_batch(
                    "
                    CREATE TABLE IF NOT EXISTS pokeafk_trainer_state (
                        account_id TEXT PRIMARY KEY NOT NULL,
                        trainer_name TEXT,
                        trainer_level INTEGER,
                        trainer_xp INTEGER,
                        vip_active INTEGER NOT NULL DEFAULT 0 CHECK (vip_active IN (0, 1)),
                        badges_json TEXT NOT NULL DEFAULT '[]',
                        party_json TEXT NOT NULL DEFAULT '[]',
                        pc_json TEXT NOT NULL DEFAULT '[]',
                        current_hunt_json TEXT,
                        updated_at INTEGER NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS pokeafk_encounters (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        account_id TEXT NOT NULL,
                        kind TEXT NOT NULL,
                        species TEXT NOT NULL,
                        level INTEGER,
                        iv_pct REAL,
                        nature TEXT,
                        ball TEXT,
                        location TEXT,
                        is_shiny INTEGER NOT NULL DEFAULT 0 CHECK (is_shiny IN (0, 1)),
                        raw_meta_json TEXT,
                        occurred_at INTEGER NOT NULL
                    );

                    CREATE INDEX IF NOT EXISTS idx_pokeafk_encounters_acc_time
                        ON pokeafk_encounters(account_id, occurred_at DESC, id DESC);
                    CREATE INDEX IF NOT EXISTS idx_pokeafk_encounters_time
                        ON pokeafk_encounters(occurred_at DESC, id DESC);

                    CREATE TABLE IF NOT EXISTS pokeafk_xp_snapshots (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        account_id TEXT NOT NULL,
                        trainer_level INTEGER,
                        trainer_xp INTEGER NOT NULL,
                        hunt_name TEXT,
                        measured_xp_per_hour REAL,
                        recorded_at INTEGER NOT NULL
                    );

                    CREATE INDEX IF NOT EXISTS idx_pokeafk_xp_acc_time
                        ON pokeafk_xp_snapshots(account_id, recorded_at DESC, id DESC);

                    CREATE TABLE IF NOT EXISTS pokeafk_radar_rules (
                        id TEXT PRIMARY KEY NOT NULL,
                        name TEXT NOT NULL,
                        species_filter TEXT NOT NULL DEFAULT '',
                        shiny_only INTEGER NOT NULL DEFAULT 0 CHECK (shiny_only IN (0, 1)),
                        max_price_pokedollars INTEGER,
                        max_price_gems INTEGER,
                        min_iv REAL,
                        min_level INTEGER,
                        enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
                        created_at INTEGER NOT NULL,
                        updated_at INTEGER NOT NULL
                    );

                    CREATE TABLE IF NOT EXISTS pokeafk_radar_hits (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        rule_id TEXT NOT NULL,
                        account_id TEXT NOT NULL,
                        species TEXT NOT NULL,
                        level INTEGER,
                        iv_pct REAL,
                        is_shiny INTEGER NOT NULL DEFAULT 0 CHECK (is_shiny IN (0, 1)),
                        price_pokedollars INTEGER,
                        price_gems INTEGER,
                        seller TEXT,
                        listing_fingerprint TEXT NOT NULL,
                        seen_at INTEGER NOT NULL
                    );

                    CREATE INDEX IF NOT EXISTS idx_pokeafk_radar_hits_fp
                        ON pokeafk_radar_hits(rule_id, listing_fingerprint);
                    CREATE INDEX IF NOT EXISTS idx_pokeafk_radar_hits_seen
                        ON pokeafk_radar_hits(seen_at DESC, id DESC);

                    CREATE TABLE IF NOT EXISTS pokeafk_diagnostic_samples (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        account_id TEXT NOT NULL,
                        transport TEXT NOT NULL,
                        event_name TEXT NOT NULL,
                        sanitized_schema_json TEXT NOT NULL,
                        captured_at INTEGER NOT NULL
                    );

                    CREATE INDEX IF NOT EXISTS idx_pokeafk_diag_time
                        ON pokeafk_diagnostic_samples(captured_at DESC, id DESC);

                    PRAGMA user_version = 5;
                    ",
                )
                .map_err(|err| {
                    HubError::Storage(format!("falha na migração v5 (pokeAFK): {err}"))
                })?;
        }
        if user_version < 6 {
            self.conn
                .execute_batch(
                    "
                    CREATE TABLE IF NOT EXISTS pokeafk_farm_sessions (
                        id TEXT PRIMARY KEY NOT NULL,
                        account_id TEXT,
                        hunt_name TEXT NOT NULL,
                        source TEXT NOT NULL,
                        active_minutes REAL NOT NULL,
                        idle_minutes REAL NOT NULL,
                        kills INTEGER NOT NULL,
                        faints INTEGER NOT NULL,
                        total_xp REAL NOT NULL,
                        xp_per_hour_active REAL NOT NULL,
                        xp_per_hour_real REAL NOT NULL,
                        model_xp_per_hour REAL,
                        notes TEXT,
                        started_at INTEGER NOT NULL,
                        ended_at INTEGER NOT NULL
                    );

                    CREATE INDEX IF NOT EXISTS idx_pokeafk_farm_acc_ended
                        ON pokeafk_farm_sessions(account_id, ended_at DESC);
                    CREATE INDEX IF NOT EXISTS idx_pokeafk_farm_hunt_ended
                        ON pokeafk_farm_sessions(hunt_name, ended_at DESC);

                    CREATE TABLE IF NOT EXISTS pokeafk_engine_cache (
                        cache_key TEXT PRIMARY KEY NOT NULL,
                        payload_json TEXT NOT NULL,
                        game_version TEXT,
                        updated_at INTEGER NOT NULL
                    );

                    PRAGMA user_version = 6;
                    ",
                )
                .map_err(|err| {
                    HubError::Storage(format!("falha na migração v6 (pokeAFK motor/farm): {err}"))
                })?;
        }
        if user_version < 7 {
            self.conn
                .execute_batch(
                    "
                    CREATE TABLE IF NOT EXISTS pokeafk_bag_state (
                        account_id TEXT PRIMARY KEY NOT NULL,
                        money_pokedollars INTEGER,
                        gems INTEGER,
                        diamonds INTEGER,
                        items_json TEXT NOT NULL DEFAULT '[]',
                        updated_at INTEGER NOT NULL
                    );
                    ",
                )
                .map_err(|err| {
                    HubError::Storage(format!("falha na migração v7 (pokeafk_bag_state): {err}"))
                })?;

            let farm_cols = table_column_names(&self.conn, "pokeafk_farm_sessions")?;
            if !farm_cols.contains("pokemon_build") {
                self.conn
                    .execute_batch(
                        "ALTER TABLE pokeafk_farm_sessions ADD COLUMN pokemon_build TEXT;",
                    )
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v7 (farm_sessions.pokemon_build): {err}"
                        ))
                    })?;
            }
            if !farm_cols.contains("pokemon_xp") {
                self.conn
                    .execute_batch("ALTER TABLE pokeafk_farm_sessions ADD COLUMN pokemon_xp REAL;")
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v7 (farm_sessions.pokemon_xp): {err}"
                        ))
                    })?;
            }
            self.conn
                .execute_batch("PRAGMA user_version = 7;")
                .map_err(|err| {
                    HubError::Storage(format!("falha ao gravar user_version = 7: {err}"))
                })?;
        }

        if user_version < 8 {
            let group_cols = table_column_names(&self.conn, "game_groups")?;
            if !group_cols.contains("sort_order") {
                self.conn
                    .execute_batch(
                        "ALTER TABLE game_groups ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;
                         UPDATE game_groups SET sort_order = rowid WHERE sort_order = 0;",
                    )
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v8 (game_groups.sort_order): {err}"
                        ))
                    })?;
            }

            let acc_cols = table_column_names(&self.conn, "account_profiles")?;
            if !acc_cols.contains("custom_tag") {
                self.conn
                    .execute_batch("ALTER TABLE account_profiles ADD COLUMN custom_tag TEXT;")
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v8 (account_profiles.custom_tag): {err}"
                        ))
                    })?;
            }
            if !acc_cols.contains("accent_color_idx") {
                self.conn
                    .execute_batch(
                        "ALTER TABLE account_profiles ADD COLUMN accent_color_idx INTEGER;",
                    )
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v8 (account_profiles.accent_color_idx): {err}"
                        ))
                    })?;
            }
            if !acc_cols.contains("last_voted_at") {
                self.conn
                    .execute_batch("ALTER TABLE account_profiles ADD COLUMN last_voted_at INTEGER;")
                    .map_err(|err| {
                        HubError::Storage(format!(
                            "falha na migração v8 (account_profiles.last_voted_at): {err}"
                        ))
                    })?;
            }

            self.conn
                .execute_batch(
                    "
                    CREATE TABLE IF NOT EXISTS pokeafk_market_prices (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        species_norm TEXT NOT NULL,
                        species TEXT NOT NULL,
                        is_shiny INTEGER NOT NULL DEFAULT 0,
                        currency TEXT NOT NULL,
                        price INTEGER NOT NULL,
                        level INTEGER,
                        iv_avg REAL,
                        seen_at INTEGER NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_pokeafk_market_prices_lookup
                        ON pokeafk_market_prices(species_norm, is_shiny, currency, seen_at DESC);
                    PRAGMA user_version = 8;
                    ",
                )
                .map_err(|err| {
                    HubError::Storage(format!(
                        "falha na migração v8 (pokeafk_market_prices): {err}"
                    ))
                })?;
        }
        if user_version < 9 {
            // Identifica o anúncio: reler a mesma oferta atualiza a linha em vez de contar de
            // novo. Linhas antigas (sem listing_id) ficam fora das estatísticas.
            let price_cols = table_column_names(&self.conn, "pokeafk_market_prices")?;
            if !price_cols.contains("listing_id") {
                self.conn
                    .execute_batch("ALTER TABLE pokeafk_market_prices ADD COLUMN listing_id TEXT;")
                    .map_err(map_db_err)?;
            }
            self.conn
                .execute_batch(
                    "CREATE UNIQUE INDEX IF NOT EXISTS idx_pokeafk_market_prices_listing
                         ON pokeafk_market_prices(listing_id, currency);
                     PRAGMA user_version = 9;",
                )
                .map_err(|err| {
                    HubError::Storage(format!("falha na migração v9 (listing_id): {err}"))
                })?;
        }

        Ok(())
    }

    pub fn list_groups(&self) -> Result<Vec<GameGroup>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, group_key, name, created_at
                 FROM game_groups
                 ORDER BY sort_order ASC, rowid ASC",
            )
            .map_err(map_db_err)?;

        let rows = stmt
            .query_map([], |row| {
                let id_str: String = row.get(0)?;
                Ok((id_str, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .map_err(map_db_err)?;

        let mut out = Vec::new();
        for item in rows {
            let (id_str, group_key, name, created_at) = item.map_err(map_db_err)?;
            out.push(GameGroup {
                id: parse_uuid(&id_str)?,
                group_key,
                name,
                created_at,
            });
        }
        Ok(out)
    }

    pub fn list_accounts(&self) -> Result<Vec<AccountProfile>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT a.id, a.group_id, a.account_name, a.url, a.data_store_uuid,
                        a.is_active, a.sort_order, a.zoom_percent, a.is_muted,
                        a.custom_tag, a.accent_color_idx, a.last_voted_at,
                        a.created_at, a.updated_at
                 FROM account_profiles a
                 INNER JOIN game_groups g ON g.id = a.group_id
                 ORDER BY g.sort_order ASC, g.rowid ASC, a.sort_order ASC, a.rowid ASC",
            )
            .map_err(map_db_err)?;

        let rows = stmt.query_map([], read_account_tuple).map_err(map_db_err)?;

        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_account(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn find_account(&self, account_id: Uuid) -> Result<Option<AccountProfile>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, group_id, account_name, url, data_store_uuid, is_active, sort_order,
                        zoom_percent, is_muted, custom_tag, accent_color_idx, last_voted_at,
                        created_at, updated_at
                 FROM account_profiles
                 WHERE id = ?1",
            )
            .map_err(map_db_err)?;

        let row = stmt
            .query_row([account_id.to_string()], read_account_tuple)
            .optional()
            .map_err(map_db_err)?;

        row.map(tuple_to_account).transpose()
    }

    pub fn find_group(&self, group_id: Uuid) -> Result<Option<GameGroup>, HubError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, group_key, name, created_at FROM game_groups WHERE id = ?1")
            .map_err(map_db_err)?;

        let row = stmt
            .query_row([group_id.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .optional()
            .map_err(map_db_err)?;

        match row {
            Some((id_str, group_key, name, created_at)) => Ok(Some(GameGroup {
                id: parse_uuid(&id_str)?,
                group_key,
                name,
                created_at,
            })),
            None => Ok(None),
        }
    }

    pub fn create_account_session(
        &mut self,
        validated_url: &ValidatedGameUrl,
        requested_game_name: Option<&str>,
        requested_account_name: Option<&str>,
    ) -> Result<(GameGroup, AccountProfile), HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;

        let existing_group = find_group_by_key_tx(&tx, &validated_url.group_key)?;
        let group = if let Some(group) = existing_group {
            let active_count = count_active_sessions_tx(&tx, group.id)?;
            if active_count >= MAX_CONCURRENT_SESSIONS_PER_GAME {
                return Err(HubError::GameSessionLimitReached {
                    group_id: group.id,
                    group_name: group.name,
                    group_key: group.group_key,
                    active_count,
                    limit: MAX_CONCURRENT_SESSIONS_PER_GAME,
                });
            }
            group
        } else {
            let group_name = sanitize_optional_label(requested_game_name)
                .unwrap_or_else(|| validated_url.default_game_name.clone());
            let new_group = GameGroup {
                id: Uuid::new_v4(),
                group_key: validated_url.group_key.clone(),
                name: group_name,
                created_at: now,
            };
            let next_group_order: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(sort_order) + 1, 1) FROM game_groups",
                    [],
                    |row| row.get(0),
                )
                .map_err(map_db_err)?;
            tx.execute(
                "INSERT INTO game_groups (id, group_key, name, sort_order, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    new_group.id.to_string(),
                    &new_group.group_key,
                    &new_group.name,
                    next_group_order,
                    new_group.created_at
                ],
            )
            .map_err(map_db_err)?;
            new_group
        };

        let existing_names = list_group_account_names_tx(&tx, group.id)?;
        let account_name = sanitize_optional_label(requested_account_name)
            .unwrap_or_else(|| next_default_account_name(&existing_names));

        let next_sort_order: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM account_profiles WHERE group_id = ?1",
                [group.id.to_string()],
                |row| row.get(0),
            )
            .map_err(map_db_err)?;

        let account = AccountProfile {
            id: Uuid::new_v4(),
            group_id: group.id,
            account_name,
            url: validated_url.canonical_url.clone(),
            data_store_uuid: Uuid::new_v4(),
            is_active: true,
            sort_order: next_sort_order,
            zoom_percent: DEFAULT_ZOOM_PERCENT,
            is_muted: false,
            custom_tag: None,
            accent_color_idx: None,
            last_voted_at: None,
            created_at: now,
            updated_at: now,
        };

        tx.execute(
            "INSERT INTO account_profiles (
                id, group_id, account_name, url, data_store_uuid,
                is_active, sort_order, zoom_percent, is_muted, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, 0, ?8, ?9)",
            params![
                account.id.to_string(),
                account.group_id.to_string(),
                &account.account_name,
                &account.url,
                account.data_store_uuid.to_string(),
                account.sort_order,
                i64::from(account.zoom_percent),
                account.created_at,
                account.updated_at,
            ],
        )
        .map_err(map_db_err)?;

        set_selected_account_tx(&tx, Some(account.id))?;
        tx.commit().map_err(map_db_err)?;

        Ok((group, account))
    }

    pub fn set_account_active(
        &mut self,
        account_id: Uuid,
        active: bool,
    ) -> Result<AccountProfile, HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;

        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;

        if active && !account.is_active {
            let group = find_group_by_id_tx(&tx, account.group_id)?
                .ok_or(HubError::GroupNotFound(account.group_id))?;
            let active_count = count_active_sessions_tx(&tx, group.id)?;
            if active_count >= MAX_CONCURRENT_SESSIONS_PER_GAME {
                return Err(HubError::GameSessionLimitReached {
                    group_id: group.id,
                    group_name: group.name,
                    group_key: group.group_key,
                    active_count,
                    limit: MAX_CONCURRENT_SESSIONS_PER_GAME,
                });
            }
        }

        if account.is_active != active {
            tx.execute(
                "UPDATE account_profiles SET is_active = ?1, updated_at = ?2 WHERE id = ?3",
                params![
                    if active { 1i64 } else { 0i64 },
                    now,
                    account.id.to_string()
                ],
            )
            .map_err(map_db_err)?;
            account.is_active = active;
            account.updated_at = now;
        }

        if active {
            set_selected_account_tx(&tx, Some(account.id))?;
        }

        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn set_account_zoom(
        &mut self,
        account_id: Uuid,
        zoom_percent: u16,
    ) -> Result<AccountProfile, HubError> {
        let clamped = clamp_zoom_percent(zoom_percent);
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;
        if account.zoom_percent != clamped {
            tx.execute(
                "UPDATE account_profiles SET zoom_percent = ?1, updated_at = ?2 WHERE id = ?3",
                params![i64::from(clamped), now, account.id.to_string()],
            )
            .map_err(map_db_err)?;
            account.zoom_percent = clamped;
            account.updated_at = now;
        }
        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn set_account_muted(
        &mut self,
        account_id: Uuid,
        is_muted: bool,
    ) -> Result<AccountProfile, HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;
        if account.is_muted != is_muted {
            tx.execute(
                "UPDATE account_profiles SET is_muted = ?1, updated_at = ?2 WHERE id = ?3",
                params![
                    if is_muted { 1i64 } else { 0i64 },
                    now,
                    account.id.to_string()
                ],
            )
            .map_err(map_db_err)?;
            account.is_muted = is_muted;
            account.updated_at = now;
        }
        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    /// Atualiza apenas `updated_at` da conta após limpar cookies/dados de login ("Sair da conta"),
    /// preservando o perfil, zoom, mute e histórico de eventos.
    pub fn clear_account_session_metadata(
        &mut self,
        account_id: Uuid,
    ) -> Result<AccountProfile, HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;
        tx.execute(
            "UPDATE account_profiles SET updated_at = ?1 WHERE id = ?2",
            params![now, account.id.to_string()],
        )
        .map_err(map_db_err)?;
        account.updated_at = now;
        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn set_account_customization(
        &mut self,
        account_id: Uuid,
        custom_tag: Option<&str>,
        accent_color_idx: Option<u8>,
    ) -> Result<AccountProfile, HubError> {
        let now = unix_now();
        let clean_tag = custom_tag
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(24).collect::<String>());
        let clean_color = accent_color_idx.map(|idx| idx % 8);
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;
        tx.execute(
            "UPDATE account_profiles SET custom_tag = ?1, accent_color_idx = ?2, updated_at = ?3 WHERE id = ?4",
            params![
                clean_tag.as_deref(),
                clean_color.map(i64::from),
                now,
                account.id.to_string()
            ],
        )
        .map_err(map_db_err)?;
        account.custom_tag = clean_tag;
        account.accent_color_idx = clean_color;
        account.updated_at = now;
        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn mark_account_voted(
        &mut self,
        account_id: Uuid,
        voted_at: i64,
    ) -> Result<AccountProfile, HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;
        tx.execute(
            "UPDATE account_profiles SET last_voted_at = ?1, updated_at = ?2 WHERE id = ?3",
            params![voted_at, now, account.id.to_string()],
        )
        .map_err(map_db_err)?;
        account.last_voted_at = Some(voted_at);
        account.updated_at = now;
        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn rename_group(&mut self, group_id: Uuid, new_name: &str) -> Result<GameGroup, HubError> {
        let clean = sanitize_optional_label(Some(new_name))
            .ok_or_else(|| HubError::Storage("nome de jogo vazio".to_string()))?;
        let tx = self.conn.transaction().map_err(map_db_err)?;
        tx.execute(
            "UPDATE game_groups SET name = ?1 WHERE id = ?2",
            params![&clean, group_id.to_string()],
        )
        .map_err(map_db_err)?;
        tx.commit().map_err(map_db_err)?;
        self.find_group(group_id)?
            .ok_or_else(|| HubError::Storage(format!("grupo não encontrado: {group_id}")))
    }

    pub fn set_group_muted(
        &mut self,
        group_id: Uuid,
        muted: bool,
    ) -> Result<Vec<AccountProfile>, HubError> {
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        tx.execute(
            "UPDATE account_profiles SET is_muted = ?1, updated_at = ?2 WHERE group_id = ?3",
            params![if muted { 1i64 } else { 0i64 }, now, group_id.to_string()],
        )
        .map_err(map_db_err)?;
        tx.commit().map_err(map_db_err)?;
        Ok(self
            .list_accounts()?
            .into_iter()
            .filter(|a| a.group_id == group_id)
            .collect())
    }

    /// Move um jogo para cima (`delta < 0`) ou para baixo (`delta > 0`) na barra lateral.
    pub fn move_group_order(&mut self, group_id: Uuid, delta: i32) -> Result<bool, HubError> {
        if delta == 0 {
            return Ok(false);
        }
        let groups = self.list_groups()?;
        let Some(pos) = groups.iter().position(|g| g.id == group_id) else {
            return Ok(false);
        };
        let target = if delta < 0 {
            pos.checked_sub(1)
        } else if pos + 1 < groups.len() {
            Some(pos + 1)
        } else {
            None
        };
        let Some(swap_idx) = target else {
            return Ok(false);
        };
        let mut ordered: Vec<Uuid> = groups.into_iter().map(|g| g.id).collect();
        ordered.swap(pos, swap_idx);
        let tx = self.conn.transaction().map_err(map_db_err)?;
        for (idx, gid) in ordered.into_iter().enumerate() {
            tx.execute(
                "UPDATE game_groups SET sort_order = ?1 WHERE id = ?2",
                params![(idx + 1) as i64, gid.to_string()],
            )
            .map_err(map_db_err)?;
        }
        tx.commit().map_err(map_db_err)?;
        Ok(true)
    }

    /// Move uma conta para cima (`delta < 0`) ou para baixo (`delta > 0`) dentro do seu jogo.
    pub fn move_account_order(&mut self, account_id: Uuid, delta: i32) -> Result<bool, HubError> {
        if delta == 0 {
            return Ok(false);
        }
        let Some(account) = self.find_account(account_id)? else {
            return Ok(false);
        };
        let group_accounts: Vec<AccountProfile> = self
            .list_accounts()?
            .into_iter()
            .filter(|a| a.group_id == account.group_id)
            .collect();
        let Some(pos) = group_accounts.iter().position(|a| a.id == account_id) else {
            return Ok(false);
        };
        let target = if delta < 0 {
            pos.checked_sub(1)
        } else if pos + 1 < group_accounts.len() {
            Some(pos + 1)
        } else {
            None
        };
        let Some(swap_idx) = target else {
            return Ok(false);
        };
        let mut ordered: Vec<Uuid> = group_accounts.into_iter().map(|a| a.id).collect();
        ordered.swap(pos, swap_idx);
        let now = unix_now();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        for (idx, aid) in ordered.into_iter().enumerate() {
            tx.execute(
                "UPDATE account_profiles SET sort_order = ?1, updated_at = ?2 WHERE id = ?3",
                params![idx as i64, now, aid.to_string()],
            )
            .map_err(map_db_err)?;
        }
        tx.commit().map_err(map_db_err)?;
        Ok(true)
    }

    /// Registra uma observação de preço de anúncio no Mercado para histórico do Radar.
    #[allow(clippy::too_many_arguments)]
    pub fn record_pokeafk_market_price(
        &mut self,
        listing_id: &str,
        species: &str,
        is_shiny: bool,
        currency: &str,
        price: u64,
        level: Option<u16>,
        iv_avg: Option<f64>,
        seen_at: i64,
    ) -> Result<(), HubError> {
        let norm = species.trim().to_ascii_lowercase();
        if norm.is_empty() || price == 0 {
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT INTO pokeafk_market_prices (
                    species_norm, species, is_shiny, currency, price, level, iv_avg, seen_at, listing_id
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(listing_id, currency) DO UPDATE SET
                    price = excluded.price, seen_at = excluded.seen_at",
                params![
                    norm,
                    species.trim(),
                    if is_shiny { 1i64 } else { 0i64 },
                    currency.trim().to_ascii_lowercase(),
                    price as i64,
                    level.map(i64::from),
                    iv_avg,
                    seen_at,
                    listing_id
                ],
            )
            .map_err(map_db_err)?;
        // Retém as últimas 5.000 observações de preço.
        self.conn
            .execute(
                "DELETE FROM pokeafk_market_prices
                 WHERE id NOT IN (SELECT id FROM pokeafk_market_prices ORDER BY seen_at DESC, id DESC LIMIT 5000)",
                [],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    /// Retorna estatísticas recentes de preço (amostras, média, mínimo e mediana) para a espécie/moeda.
    pub fn lookup_pokeafk_market_price_stats(
        &self,
        species: &str,
        is_shiny: bool,
        currency: &str,
    ) -> Result<Option<(usize, u64, u64, u64)>, HubError> {
        let norm = species.trim().to_ascii_lowercase();
        let cur = currency.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT price FROM pokeafk_market_prices
                 WHERE species_norm = ?1 AND is_shiny = ?2 AND currency = ?3
                   AND listing_id IS NOT NULL
                 ORDER BY seen_at DESC, id DESC
                 LIMIT 40",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map(
                params![norm, if is_shiny { 1i64 } else { 0i64 }, cur],
                |r| r.get::<_, i64>(0),
            )
            .map_err(map_db_err)?;
        let mut prices: Vec<u64> = Vec::new();
        for row in rows {
            let p = row.map_err(map_db_err)?;
            if p > 0 {
                prices.push(p as u64);
            }
        }
        if prices.is_empty() {
            return Ok(None);
        }
        let count = prices.len();
        let sum: u128 = prices.iter().map(|&p| u128::from(p)).sum();
        let avg = (sum / (count as u128)) as u64;
        prices.sort_unstable();
        let min = prices[0];
        let median = if count % 2 == 1 {
            prices[count / 2]
        } else {
            (prices[count / 2 - 1] + prices[count / 2]) / 2
        };
        Ok(Some((count, avg, min, median)))
    }

    pub fn load_pokeafk_alert_prefs_json(&self) -> Result<Option<String>, HubError> {
        self.load_state_text(POKEAFK_ALERT_PREFS_KEY)
    }

    pub fn save_pokeafk_alert_prefs_json(&mut self, json: &str) -> Result<(), HubError> {
        self.save_state_text(POKEAFK_ALERT_PREFS_KEY, json)
    }

    pub fn load_live_queue_json(&self) -> Result<Option<String>, HubError> {
        self.load_state_text(LIVE_QUEUE_KEY)
    }

    pub fn save_live_queue_json(&mut self, json: &str) -> Result<(), HubError> {
        self.save_state_text(LIVE_QUEUE_KEY, json)
    }

    pub fn load_account_extensions_json(&self) -> Result<Option<String>, HubError> {
        self.load_state_text(ACCOUNT_EXTENSIONS_KEY)
    }

    pub fn save_account_extensions_json(&mut self, json: &str) -> Result<(), HubError> {
        self.save_state_text(ACCOUNT_EXTENSIONS_KEY, json)
    }

    /// Monitor de caçadas acima das outras janelas.
    pub fn monitor_pinned(&self) -> Result<bool, HubError> {
        Ok(self.load_state_text(MONITOR_PINNED_KEY)?.as_deref() == Some("1"))
    }

    pub fn set_monitor_pinned(&mut self, pinned: bool) -> Result<(), HubError> {
        self.save_state_text(MONITOR_PINNED_KEY, if pinned { "1" } else { "0" })
    }

    fn load_state_text(&self, key: &str) -> Result<Option<String>, HubError> {
        self.conn
            .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(map_db_err)
    }

    fn save_state_text(&mut self, key: &str, json: &str) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, json],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn load_app_settings(&self) -> Result<AppSettings, HubError> {
        let read_str = |key: &str| -> Result<Option<String>, HubError> {
            self.conn
                .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(map_db_err)
        };
        let read_bool = |key: &str, default: bool| -> Result<bool, HubError> {
            Ok(match read_str(key)?.as_deref() {
                Some("1") | Some("true") => true,
                Some("0") | Some("false") => false,
                _ => default,
            })
        };
        let read_u64 = |key: &str, default: u64| -> Result<u64, HubError> {
            Ok(read_str(key)?
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(default))
        };

        let design_theme = read_str(DESIGN_THEME_KEY)?
            .and_then(|raw| DesignTheme::parse(&raw).ok())
            .unwrap_or_default();
        let audio_mute_mode = read_str(AUDIO_MUTE_MODE_KEY)?
            .and_then(|raw| AudioMuteMode::parse(&raw).ok())
            .unwrap_or_default();
        let last_update_check_at =
            read_str(LAST_UPDATE_CHECK_AT_KEY)?.and_then(|raw| raw.parse::<i64>().ok());
        let dismissed_update_version = read_str(DISMISSED_UPDATE_VERSION_KEY)?;

        Ok(AppSettings {
            design_theme,
            audio_mute_mode,
            auto_reopen_enabled: read_bool(AUTO_REOPEN_ENABLED_KEY, true)?,
            freeze_timeout_secs: read_u64(FREEZE_TIMEOUT_SECS_KEY, DEFAULT_FREEZE_TIMEOUT_SECS)?,
            disconnect_reopen_secs: read_u64(
                DISCONNECT_REOPEN_SECS_KEY,
                DEFAULT_DISCONNECT_REOPEN_SECS,
            )?,
            open_accounts_on_startup: read_bool(OPEN_ACCOUNTS_ON_STARTUP_KEY, true)?,
            alerts_enabled: read_bool(ALERTS_ENABLED_KEY, true)?,
            alert_sound_enabled: read_bool(ALERT_SOUND_ENABLED_KEY, true)?,
            ram_alert_threshold_mb: read_u64(
                RAM_ALERT_THRESHOLD_MB_KEY,
                u64::from(crate::settings::DEFAULT_RAM_ALERT_THRESHOLD_MB),
            )? as u32,
            auto_optimize_ram_hours: read_u64(
                AUTO_OPTIMIZE_RAM_HOURS_KEY,
                u64::from(crate::settings::DEFAULT_AUTO_OPTIMIZE_RAM_HOURS),
            )? as u8,
            vote_reminder_enabled: read_bool(VOTE_REMINDER_ENABLED_KEY, true)?,
            dismissed_update_version,
            last_update_check_at,
        }
        .sanitized())
    }

    pub fn save_app_settings(&mut self, settings: &AppSettings) -> Result<(), HubError> {
        let s = settings.clone().sanitized();
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let pairs: [(&str, String); 11] = [
            (DESIGN_THEME_KEY, s.design_theme.as_str().to_string()),
            (AUDIO_MUTE_MODE_KEY, s.audio_mute_mode.as_str().to_string()),
            (
                AUTO_REOPEN_ENABLED_KEY,
                if s.auto_reopen_enabled { "1" } else { "0" }.to_string(),
            ),
            (FREEZE_TIMEOUT_SECS_KEY, s.freeze_timeout_secs.to_string()),
            (
                DISCONNECT_REOPEN_SECS_KEY,
                s.disconnect_reopen_secs.to_string(),
            ),
            (
                OPEN_ACCOUNTS_ON_STARTUP_KEY,
                if s.open_accounts_on_startup { "1" } else { "0" }.to_string(),
            ),
            (
                ALERTS_ENABLED_KEY,
                if s.alerts_enabled { "1" } else { "0" }.to_string(),
            ),
            (
                ALERT_SOUND_ENABLED_KEY,
                if s.alert_sound_enabled { "1" } else { "0" }.to_string(),
            ),
            (
                RAM_ALERT_THRESHOLD_MB_KEY,
                s.ram_alert_threshold_mb.to_string(),
            ),
            (
                AUTO_OPTIMIZE_RAM_HOURS_KEY,
                s.auto_optimize_ram_hours.to_string(),
            ),
            (
                VOTE_REMINDER_ENABLED_KEY,
                if s.vote_reminder_enabled { "1" } else { "0" }.to_string(),
            ),
        ];
        for (key, value) in pairs {
            tx.execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(map_db_err)?;
        }

        match s.last_update_check_at {
            Some(ts) => {
                tx.execute(
                    "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![LAST_UPDATE_CHECK_AT_KEY, ts.to_string()],
                )
                .map_err(map_db_err)?;
            }
            None => {
                tx.execute(
                    "DELETE FROM app_state WHERE key = ?1",
                    [LAST_UPDATE_CHECK_AT_KEY],
                )
                .map_err(map_db_err)?;
            }
        }

        match s.dismissed_update_version {
            Some(ref ver) => {
                tx.execute(
                    "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![DISMISSED_UPDATE_VERSION_KEY, ver],
                )
                .map_err(map_db_err)?;
            }
            None => {
                tx.execute(
                    "DELETE FROM app_state WHERE key = ?1",
                    [DISMISSED_UPDATE_VERSION_KEY],
                )
                .map_err(map_db_err)?;
            }
        }

        tx.commit().map_err(map_db_err)?;
        Ok(())
    }

    pub fn delete_account(&mut self, account_id: Uuid) -> Result<AccountProfile, HubError> {
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;

        tx.execute(
            "DELETE FROM account_profiles WHERE id = ?1",
            [account.id.to_string()],
        )
        .map_err(map_db_err)?;

        // As tabelas do módulo pokeAFK não têm chave estrangeira para a conta.
        for table in [
            "pokeafk_trainer_state",
            "pokeafk_bag_state",
            "pokeafk_encounters",
            "pokeafk_xp_snapshots",
            "pokeafk_radar_hits",
            "pokeafk_diagnostic_samples",
            "pokeafk_farm_sessions",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE account_id = ?1"),
                [account.id.to_string()],
            )
            .map_err(map_db_err)?;
        }

        let remaining_in_group: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM account_profiles WHERE group_id = ?1",
                [account.group_id.to_string()],
                |row| row.get(0),
            )
            .map_err(map_db_err)?;

        if remaining_in_group == 0 {
            tx.execute(
                "DELETE FROM game_groups WHERE id = ?1",
                [account.group_id.to_string()],
            )
            .map_err(map_db_err)?;
        }

        tx.commit().map_err(map_db_err)?;
        Ok(account)
    }

    pub fn get_selected_account_id(&self) -> Result<Option<Uuid>, HubError> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [SELECTED_ACCOUNT_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;

        match val {
            Some(raw) if !raw.is_empty() => Ok(Some(parse_uuid(&raw)?)),
            _ => Ok(None),
        }
    }

    pub fn set_selected_account_id(&mut self, account_id: Option<Uuid>) -> Result<(), HubError> {
        let tx = self.conn.transaction().map_err(map_db_err)?;
        set_selected_account_tx(&tx, account_id)?;
        tx.commit().map_err(map_db_err)?;
        Ok(())
    }

    /// Perfil WebKit do painel lateral (TopIdle e lives): gerado na primeira
    /// abertura e o mesmo dali em diante, para o login continuar guardado. Fica
    /// fora de `account_profiles`, então nunca é o perfil de um jogo nem é
    /// removido junto com uma conta.
    pub fn web_panel_data_store_uuid(&mut self) -> Result<Uuid, HubError> {
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let stored: Option<String> = tx
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [WEB_PANEL_DATA_STORE_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;
        let uuid = match stored {
            Some(raw) => parse_uuid(&raw)?,
            None => {
                let uuid = Uuid::new_v4();
                tx.execute(
                    "INSERT INTO app_state (key, value) VALUES (?1, ?2)",
                    params![WEB_PANEL_DATA_STORE_KEY, uuid.to_string()],
                )
                .map_err(map_db_err)?;
                uuid
            }
        };
        tx.commit().map_err(map_db_err)?;
        Ok(uuid)
    }

    pub fn get_view_mode(&self) -> Result<ViewMode, HubError> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [VIEW_MODE_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;

        match val {
            Some(raw) => Ok(ViewMode::parse(&raw).unwrap_or(ViewMode::Focus)),
            None => Ok(ViewMode::Focus),
        }
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![VIEW_MODE_KEY, mode.as_str()],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    /// Largura do painel lateral escolhida na divisória, em pontos. `None` quando nunca foi
    /// ajustada ou o valor guardado não é um número finito.
    pub fn get_live_panel_width(&self) -> Result<Option<f64>, HubError> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [LIVE_PANEL_WIDTH_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;
        Ok(val
            .and_then(|raw| raw.parse::<f64>().ok())
            .filter(|width| width.is_finite()))
    }

    pub fn set_live_panel_width(&mut self, width: f64) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![LIVE_PANEL_WIDTH_KEY, width.to_string()],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn get_sidebar_state(&self) -> Result<SidebarState, HubError> {
        let read = |key: &str| -> Result<SidebarMode, HubError> {
            let val: Option<String> = self
                .conn
                .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(map_db_err)?;
            Ok(val
                .and_then(|raw| SidebarMode::parse(&raw).ok())
                .unwrap_or_default())
        };
        Ok(SidebarState::new(
            read(SIDEBAR_MODE_KEY)?,
            read(SIDEBAR_LAST_VISIBLE_KEY)?,
        ))
    }

    pub fn set_sidebar_state(&mut self, state: SidebarState) -> Result<(), HubError> {
        let tx = self.conn.transaction().map_err(map_db_err)?;
        for (key, mode) in [
            (SIDEBAR_MODE_KEY, state.mode),
            (SIDEBAR_LAST_VISIBLE_KEY, state.last_visible),
        ] {
            tx.execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, mode.as_str()],
            )
            .map_err(map_db_err)?;
        }
        tx.commit().map_err(map_db_err)?;
        Ok(())
    }

    /// Substitui a cópia local pela versão recém-recebida do serviço.
    pub fn save_catalog_snapshot(
        &mut self,
        catalog: &Catalog,
        etag: Option<&str>,
        now: i64,
    ) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO catalog_snapshot (id, version, etag, body, fetched_at, checked_at)
                 VALUES (1, ?1, ?2, ?3, ?4, ?4)
                 ON CONFLICT(id) DO UPDATE SET
                    version = excluded.version,
                    etag = excluded.etag,
                    body = excluded.body,
                    fetched_at = excluded.fetched_at,
                    checked_at = excluded.checked_at",
                params![&catalog.version, etag, catalog.to_json(), now],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    /// Registra que o serviço confirmou (`304`) que a cópia local é a publicada.
    pub fn touch_catalog_snapshot(&mut self, now: i64) -> Result<(), HubError> {
        self.conn
            .execute(
                "UPDATE catalog_snapshot SET checked_at = ?1 WHERE id = 1",
                [now],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn load_catalog_snapshot(&self) -> Result<Option<CatalogSnapshot>, HubError> {
        let row = self
            .conn
            .query_row(
                "SELECT etag, body, fetched_at, checked_at FROM catalog_snapshot WHERE id = 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(map_db_err)?;
        let Some((etag, body, fetched_at, checked_at)) = row else {
            return Ok(None);
        };
        let catalog = Catalog::parse(&body)
            .map_err(|err| HubError::Storage(format!("cópia local do catálogo: {err}")))?;
        Ok(Some(CatalogSnapshot {
            catalog,
            etag,
            fetched_at,
            checked_at,
        }))
    }

    pub fn record_session_event(&self, event: &NewSessionEvent) -> Result<SessionEvent, HubError> {
        let created_at = if event.created_at > 0 {
            event.created_at
        } else {
            unix_now()
        };

        self.conn
            .execute(
                "INSERT INTO session_events (
                    account_id, game_name, account_name, data_store_uuid,
                    event_kind, detail, attempt_number, max_attempts, backoff_ms, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    event.account_id.to_string(),
                    &event.game_name,
                    &event.account_name,
                    event.data_store_uuid.to_string(),
                    event.event_kind.as_str(),
                    &event.detail,
                    event.attempt_number.map(i64::from),
                    event.max_attempts.map(i64::from),
                    event.backoff_ms.map(|v| v as i64),
                    created_at,
                ],
            )
            .map_err(map_db_err)?;

        let id = self.conn.last_insert_rowid();

        // Mantém o histórico local enxuto preservando os eventos mais recentes.
        self.conn
            .execute(
                "DELETE FROM session_events
                 WHERE id NOT IN (
                     SELECT id FROM session_events ORDER BY id DESC LIMIT ?1
                 )",
                [MAX_STORED_SESSION_EVENTS],
            )
            .map_err(map_db_err)?;

        Ok(SessionEvent {
            id,
            account_id: event.account_id,
            game_name: event.game_name.clone(),
            account_name: event.account_name.clone(),
            data_store_uuid: event.data_store_uuid,
            event_kind: event.event_kind,
            detail: event.detail.clone(),
            attempt_number: event.attempt_number,
            max_attempts: event.max_attempts,
            backoff_ms: event.backoff_ms,
            created_at,
        })
    }

    pub fn list_session_events(
        &self,
        account_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<SessionEvent>, HubError> {
        let clamped_limit = limit.clamp(1, MAX_STORED_SESSION_EVENTS as usize) as i64;
        let mut out = Vec::new();
        if let Some(acc_id) = account_id {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, account_id, game_name, account_name, data_store_uuid,
                            event_kind, detail, attempt_number, max_attempts, backoff_ms, created_at
                     FROM session_events
                     WHERE account_id = ?1
                     ORDER BY id DESC
                     LIMIT ?2",
                )
                .map_err(map_db_err)?;
            let rows = stmt
                .query_map(params![acc_id.to_string(), clamped_limit], read_event_tuple)
                .map_err(map_db_err)?;
            for row in rows {
                out.push(tuple_to_event(row.map_err(map_db_err)?)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, account_id, game_name, account_name, data_store_uuid,
                            event_kind, detail, attempt_number, max_attempts, backoff_ms, created_at
                     FROM session_events
                     ORDER BY id DESC
                     LIMIT ?1",
                )
                .map_err(map_db_err)?;
            let rows = stmt
                .query_map([clamped_limit], read_event_tuple)
                .map_err(map_db_err)?;
            for row in rows {
                out.push(tuple_to_event(row.map_err(map_db_err)?)?);
            }
        }
        Ok(out)
    }

    pub fn count_session_events(&self, account_id: Option<Uuid>) -> Result<usize, HubError> {
        let count: i64 = match account_id {
            Some(acc_id) => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM session_events WHERE account_id = ?1",
                    [acc_id.to_string()],
                    |row| row.get(0),
                )
                .map_err(map_db_err)?,
            None => self
                .conn
                .query_row("SELECT COUNT(*) FROM session_events", [], |row| row.get(0))
                .map_err(map_db_err)?,
        };
        Ok(count.max(0) as usize)
    }

    pub fn table_names(&self) -> Result<Vec<String>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(map_db_err)?);
        }
        Ok(out)
    }

    // -----------------------------------------------------------------------
    // Central pokeAFK (Schema v5)

    pub fn get_pokeafk_diagnostic_enabled(&self) -> Result<bool, HubError> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [POKEAFK_DIAGNOSTIC_ENABLED_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;
        Ok(matches!(val.as_deref(), Some("1") | Some("true")))
    }

    pub fn set_pokeafk_diagnostic_enabled(&mut self, enabled: bool) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![
                    POKEAFK_DIAGNOSTIC_ENABLED_KEY,
                    if enabled { "1" } else { "0" }
                ],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn get_pokeafk_dock_mode(&self) -> Result<PokeAfkDockMode, HubError> {
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM app_state WHERE key = ?1",
                [POKEAFK_DOCK_MODE_KEY],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_db_err)?;
        Ok(val
            .and_then(|raw| PokeAfkDockMode::parse(&raw).ok())
            .unwrap_or_default())
    }

    pub fn set_pokeafk_dock_mode(&mut self, mode: PokeAfkDockMode) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![POKEAFK_DOCK_MODE_KEY, mode.as_str()],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn upsert_pokeafk_trainer_state(&mut self, state: &TrainerState) -> Result<(), HubError> {
        let badges_json = serde_json::to_string(&state.badges).unwrap_or_else(|_| "[]".to_string());
        let party_json = serde_json::to_string(&state.party).unwrap_or_else(|_| "[]".to_string());
        let pc_json = serde_json::to_string(&state.pc).unwrap_or_else(|_| "[]".to_string());
        let current_hunt_json = state
            .current_hunt
            .as_ref()
            .and_then(|h| serde_json::to_string(h).ok());
        self.conn
            .execute(
                "INSERT INTO pokeafk_trainer_state (
                    account_id, trainer_name, trainer_level, trainer_xp, vip_active,
                    badges_json, party_json, pc_json, current_hunt_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(account_id) DO UPDATE SET
                    trainer_name = excluded.trainer_name,
                    trainer_level = excluded.trainer_level,
                    trainer_xp = excluded.trainer_xp,
                    vip_active = excluded.vip_active,
                    badges_json = excluded.badges_json,
                    party_json = excluded.party_json,
                    pc_json = excluded.pc_json,
                    current_hunt_json = excluded.current_hunt_json,
                    updated_at = excluded.updated_at",
                params![
                    state.account_id.to_string(),
                    &state.trainer_name,
                    state.trainer_level.map(i64::from),
                    state.trainer_xp.map(|v| v as i64),
                    if state.vip_active { 1i64 } else { 0i64 },
                    badges_json,
                    party_json,
                    pc_json,
                    current_hunt_json,
                    state.updated_at,
                ],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn load_pokeafk_trainer_state(
        &self,
        account_id: Uuid,
    ) -> Result<Option<TrainerState>, HubError> {
        let row = self
            .conn
            .query_row(
                "SELECT account_id, trainer_name, trainer_level, trainer_xp, vip_active,
                        badges_json, party_json, pc_json, current_hunt_json, updated_at
                 FROM pokeafk_trainer_state
                 WHERE account_id = ?1",
                [account_id.to_string()],
                read_trainer_state_tuple,
            )
            .optional()
            .map_err(map_db_err)?;
        row.map(tuple_to_trainer_state).transpose()
    }

    pub fn list_pokeafk_trainer_states(&self) -> Result<Vec<TrainerState>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT account_id, trainer_name, trainer_level, trainer_xp, vip_active,
                        badges_json, party_json, pc_json, current_hunt_json, updated_at
                 FROM pokeafk_trainer_state
                 ORDER BY updated_at DESC",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([], read_trainer_state_tuple)
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_trainer_state(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn insert_pokeafk_encounter(
        &mut self,
        encounter: &NewEncounterRecord,
    ) -> Result<EncounterRecord, HubError> {
        let occurred_at = if encounter.occurred_at > 0 {
            encounter.occurred_at
        } else {
            unix_now()
        };
        self.conn
            .execute(
                "INSERT INTO pokeafk_encounters (
                    account_id, kind, species, level, iv_pct, nature, ball, location,
                    is_shiny, raw_meta_json, occurred_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    encounter.account_id.to_string(),
                    encounter.kind.as_str(),
                    &encounter.species,
                    encounter.level.map(i64::from),
                    encounter.iv_pct,
                    &encounter.nature,
                    &encounter.ball,
                    &encounter.location,
                    if encounter.is_shiny { 1i64 } else { 0i64 },
                    &encounter.raw_meta_json,
                    occurred_at,
                ],
            )
            .map_err(map_db_err)?;
        let id = self.conn.last_insert_rowid();
        Ok(EncounterRecord {
            id,
            account_id: encounter.account_id,
            kind: encounter.kind,
            species: encounter.species.clone(),
            level: encounter.level,
            iv_pct: encounter.iv_pct,
            nature: encounter.nature.clone(),
            ball: encounter.ball.clone(),
            location: encounter.location.clone(),
            is_shiny: encounter.is_shiny,
            raw_meta_json: encounter.raw_meta_json.clone(),
            occurred_at,
        })
    }

    pub fn query_pokeafk_encounters(
        &self,
        filter: &EncounterFilter,
    ) -> Result<Vec<EncounterRecord>, HubError> {
        let limit = if filter.limit == 0 {
            250
        } else {
            filter.limit.min(5_000)
        } as i64;
        let account_param = filter.account_id.map(|id| id.to_string());
        let kind_param = filter.kind.map(|k| k.as_str().to_string());
        let shiny_param: i64 = if filter.shiny_only { 1 } else { 0 };
        let species_like = filter
            .species_query
            .as_deref()
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(|q| format!("%{}%", q.to_ascii_lowercase()));

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, kind, species, level, iv_pct, nature, ball, location,
                        is_shiny, raw_meta_json, occurred_at
                 FROM pokeafk_encounters
                 WHERE (?1 IS NULL OR account_id = ?1)
                   AND (?2 IS NULL OR kind = ?2)
                   AND (?3 = 0 OR is_shiny = 1)
                   AND (?4 IS NULL OR LOWER(species) LIKE ?4)
                 ORDER BY occurred_at DESC, id DESC
                 LIMIT ?5",
            )
            .map_err(map_db_err)?;

        let rows = stmt
            .query_map(
                params![account_param, kind_param, shiny_param, species_like, limit],
                read_encounter_tuple,
            )
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_encounter(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn pokeafk_encounter_summary(
        &self,
        account_id: Option<Uuid>,
    ) -> Result<EncounterSummary, HubError> {
        let acc = account_id.map(|id| id.to_string());
        let (total, captures, flees, shinies): (i64, i64, i64, i64) = self
            .conn
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN kind = 'capture' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN kind = 'flee' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN is_shiny = 1 OR kind = 'shiny' THEN 1 ELSE 0 END), 0)
                 FROM pokeafk_encounters
                 WHERE (?1 IS NULL OR account_id = ?1)",
                [acc],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(map_db_err)?;
        Ok(EncounterSummary {
            total: total.max(0) as usize,
            captures: captures.max(0) as usize,
            flees: flees.max(0) as usize,
            shinies: shinies.max(0) as usize,
        })
    }

    pub fn insert_pokeafk_xp_snapshot(
        &mut self,
        snapshot: &NewXpSnapshot,
    ) -> Result<XpSnapshot, HubError> {
        let recorded_at = if snapshot.recorded_at > 0 {
            snapshot.recorded_at
        } else {
            unix_now()
        };
        self.conn
            .execute(
                "INSERT INTO pokeafk_xp_snapshots (
                    account_id, trainer_level, trainer_xp, hunt_name, measured_xp_per_hour, recorded_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    snapshot.account_id.to_string(),
                    snapshot.trainer_level.map(i64::from),
                    snapshot.trainer_xp as i64,
                    &snapshot.hunt_name,
                    snapshot.measured_xp_per_hour,
                    recorded_at,
                ],
            )
            .map_err(map_db_err)?;
        let id = self.conn.last_insert_rowid();
        Ok(XpSnapshot {
            id,
            account_id: snapshot.account_id,
            trainer_level: snapshot.trainer_level,
            trainer_xp: snapshot.trainer_xp,
            hunt_name: snapshot.hunt_name.clone(),
            measured_xp_per_hour: snapshot.measured_xp_per_hour,
            recorded_at,
        })
    }

    pub fn list_pokeafk_xp_snapshots(
        &self,
        account_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<XpSnapshot>, HubError> {
        let clamped = limit.clamp(1, 2_000) as i64;
        let acc = account_id.map(|id| id.to_string());
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, trainer_level, trainer_xp, hunt_name, measured_xp_per_hour, recorded_at
                 FROM pokeafk_xp_snapshots
                 WHERE (?1 IS NULL OR account_id = ?1)
                 ORDER BY recorded_at ASC, id ASC
                 LIMIT ?2",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map(params![acc, clamped], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<f64>>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            })
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, acc_id, lvl, xp, hunt_name, measured, recorded_at) =
                row.map_err(map_db_err)?;
            out.push(XpSnapshot {
                id,
                account_id: parse_uuid(&acc_id)?,
                trainer_level: lvl.and_then(|v| u32::try_from(v).ok()),
                trainer_xp: xp.max(0) as u64,
                hunt_name,
                measured_xp_per_hour: measured,
                recorded_at,
            });
        }
        Ok(out)
    }

    pub fn list_radar_rules(&self) -> Result<Vec<RadarRule>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, species_filter, shiny_only, max_price_pokedollars, max_price_gems,
                        min_iv, min_level, enabled, created_at, updated_at
                 FROM pokeafk_radar_rules
                 ORDER BY created_at DESC",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([], read_radar_rule_tuple)
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_radar_rule(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn upsert_radar_rule(&mut self, rule: &RadarRule) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO pokeafk_radar_rules (
                    id, name, species_filter, shiny_only, max_price_pokedollars, max_price_gems,
                    min_iv, min_level, enabled, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    species_filter = excluded.species_filter,
                    shiny_only = excluded.shiny_only,
                    max_price_pokedollars = excluded.max_price_pokedollars,
                    max_price_gems = excluded.max_price_gems,
                    min_iv = excluded.min_iv,
                    min_level = excluded.min_level,
                    enabled = excluded.enabled,
                    updated_at = excluded.updated_at",
                params![
                    rule.id.to_string(),
                    &rule.name,
                    &rule.species_filter,
                    if rule.shiny_only { 1i64 } else { 0i64 },
                    rule.max_price_pokedollars.map(|v| v as i64),
                    rule.max_price_gems.map(|v| v as i64),
                    rule.min_iv,
                    rule.min_level.map(i64::from),
                    if rule.enabled { 1i64 } else { 0i64 },
                    rule.created_at,
                    rule.updated_at,
                ],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn delete_radar_rule(&mut self, rule_id: Uuid) -> Result<bool, HubError> {
        let changed = self
            .conn
            .execute(
                "DELETE FROM pokeafk_radar_rules WHERE id = ?1",
                [rule_id.to_string()],
            )
            .map_err(map_db_err)?;
        Ok(changed > 0)
    }

    pub fn set_radar_rule_enabled(
        &mut self,
        rule_id: Uuid,
        enabled: bool,
    ) -> Result<bool, HubError> {
        let changed = self
            .conn
            .execute(
                "UPDATE pokeafk_radar_rules SET enabled = ?1, updated_at = ?2 WHERE id = ?3",
                params![
                    if enabled { 1i64 } else { 0i64 },
                    unix_now(),
                    rule_id.to_string()
                ],
            )
            .map_err(map_db_err)?;
        Ok(changed > 0)
    }

    pub fn insert_radar_hit_if_new(
        &mut self,
        hit: &NewRadarHit,
    ) -> Result<Option<RadarHit>, HubError> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM pokeafk_radar_hits
                 WHERE rule_id = ?1 AND listing_fingerprint = ?2",
                params![hit.rule_id.to_string(), &hit.listing_fingerprint],
                |row| row.get(0),
            )
            .map_err(map_db_err)?;
        if exists > 0 {
            return Ok(None);
        }
        let seen_at = if hit.seen_at > 0 {
            hit.seen_at
        } else {
            unix_now()
        };
        self.conn
            .execute(
                "INSERT INTO pokeafk_radar_hits (
                    rule_id, account_id, species, level, iv_pct, is_shiny,
                    price_pokedollars, price_gems, seller, listing_fingerprint, seen_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    hit.rule_id.to_string(),
                    hit.account_id.to_string(),
                    &hit.species,
                    hit.level.map(i64::from),
                    hit.iv_pct,
                    if hit.is_shiny { 1i64 } else { 0i64 },
                    hit.price_pokedollars.map(|v| v as i64),
                    hit.price_gems.map(|v| v as i64),
                    &hit.seller,
                    &hit.listing_fingerprint,
                    seen_at,
                ],
            )
            .map_err(map_db_err)?;
        let id = self.conn.last_insert_rowid();
        Ok(Some(RadarHit {
            id,
            rule_id: hit.rule_id,
            account_id: hit.account_id,
            species: hit.species.clone(),
            level: hit.level,
            iv_pct: hit.iv_pct,
            is_shiny: hit.is_shiny,
            price_pokedollars: hit.price_pokedollars,
            price_gems: hit.price_gems,
            seller: hit.seller.clone(),
            listing_fingerprint: hit.listing_fingerprint.clone(),
            seen_at,
        }))
    }

    pub fn list_radar_hits(&self, limit: usize) -> Result<Vec<RadarHit>, HubError> {
        let clamped = limit.clamp(1, 1_000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, rule_id, account_id, species, level, iv_pct, is_shiny,
                        price_pokedollars, price_gems, seller, listing_fingerprint, seen_at
                 FROM pokeafk_radar_hits
                 ORDER BY seen_at DESC, id DESC
                 LIMIT ?1",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([clamped], read_radar_hit_tuple)
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_radar_hit(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn list_recent_radar_fingerprints(
        &self,
        limit: usize,
    ) -> Result<HashSet<(Uuid, String)>, HubError> {
        let clamped = limit.clamp(1, 5_000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT rule_id, listing_fingerprint
                 FROM pokeafk_radar_hits
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([clamped], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(map_db_err)?;
        let mut set = HashSet::new();
        for row in rows {
            let (rule_str, fp) = row.map_err(map_db_err)?;
            if let Ok(rule_id) = Uuid::parse_str(&rule_str) {
                set.insert((rule_id, fp));
            }
        }
        Ok(set)
    }

    pub fn clear_radar_hits(&mut self) -> Result<usize, HubError> {
        let deleted = self
            .conn
            .execute("DELETE FROM pokeafk_radar_hits", [])
            .map_err(map_db_err)?;
        Ok(deleted)
    }

    pub fn insert_diagnostic_sample(
        &mut self,
        sample: &NewDiagnosticSample,
    ) -> Result<DiagnosticSample, HubError> {
        let captured_at = if sample.captured_at > 0 {
            sample.captured_at
        } else {
            unix_now()
        };
        self.conn
            .execute(
                "INSERT INTO pokeafk_diagnostic_samples (
                    account_id, transport, event_name, sanitized_schema_json, captured_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    sample.account_id.to_string(),
                    &sample.transport,
                    &sample.event_name,
                    &sample.sanitized_schema_json,
                    captured_at,
                ],
            )
            .map_err(map_db_err)?;
        let id = self.conn.last_insert_rowid();

        // Ring buffer limitado às 500 amostras mais recentes.
        self.conn
            .execute(
                "DELETE FROM pokeafk_diagnostic_samples
                 WHERE id NOT IN (
                     SELECT id FROM pokeafk_diagnostic_samples ORDER BY id DESC LIMIT ?1
                 )",
                [MAX_DIAGNOSTIC_SAMPLES],
            )
            .map_err(map_db_err)?;

        Ok(DiagnosticSample {
            id,
            account_id: sample.account_id,
            transport: sample.transport.clone(),
            event_name: sample.event_name.clone(),
            sanitized_schema_json: sample.sanitized_schema_json.clone(),
            captured_at,
        })
    }

    pub fn list_diagnostic_samples(&self, limit: usize) -> Result<Vec<DiagnosticSample>, HubError> {
        let clamped = limit.clamp(1, MAX_DIAGNOSTIC_SAMPLES as usize) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, transport, event_name, sanitized_schema_json, captured_at
                 FROM pokeafk_diagnostic_samples
                 ORDER BY id DESC
                 LIMIT ?1",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([clamped], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, acc_id, transport, event_name, sanitized_schema_json, captured_at) =
                row.map_err(map_db_err)?;
            out.push(DiagnosticSample {
                id,
                account_id: parse_uuid(&acc_id)?,
                transport,
                event_name,
                sanitized_schema_json,
                captured_at,
            });
        }
        Ok(out)
    }

    pub fn clear_diagnostic_samples(&mut self) -> Result<usize, HubError> {
        let deleted = self
            .conn
            .execute("DELETE FROM pokeafk_diagnostic_samples", [])
            .map_err(map_db_err)?;
        Ok(deleted)
    }

    pub fn insert_pokeafk_farm_session(&mut self, session: &FarmSession) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO pokeafk_farm_sessions (
                    id, account_id, hunt_name, source, active_minutes, idle_minutes,
                    kills, faints, total_xp, xp_per_hour_active, xp_per_hour_real,
                    model_xp_per_hour, notes, pokemon_build, pokemon_xp, started_at, ended_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    hunt_name = excluded.hunt_name,
                    source = excluded.source,
                    active_minutes = excluded.active_minutes,
                    idle_minutes = excluded.idle_minutes,
                    kills = excluded.kills,
                    faints = excluded.faints,
                    total_xp = excluded.total_xp,
                    xp_per_hour_active = excluded.xp_per_hour_active,
                    xp_per_hour_real = excluded.xp_per_hour_real,
                    model_xp_per_hour = excluded.model_xp_per_hour,
                    notes = excluded.notes,
                    pokemon_build = excluded.pokemon_build,
                    pokemon_xp = excluded.pokemon_xp,
                    started_at = excluded.started_at,
                    ended_at = excluded.ended_at",
                params![
                    session.id.to_string(),
                    session.account_id.map(|id| id.to_string()),
                    &session.hunt_name,
                    session.source.as_str(),
                    session.active_minutes,
                    session.idle_minutes,
                    session.kills as i64,
                    session.faints as i64,
                    session.total_xp,
                    session.xp_per_hour_active,
                    session.xp_per_hour_real,
                    session.model_xp_per_hour,
                    &session.notes,
                    &session.pokemon_build,
                    session.pokemon_xp,
                    session.started_at,
                    session.ended_at,
                ],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn list_pokeafk_farm_sessions(
        &self,
        account_id: Option<Uuid>,
        hunt_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FarmSession>, HubError> {
        let clamped = limit.clamp(1, 2_000) as i64;
        let acc_str = account_id.map(|id| id.to_string());
        let hunt_pat = hunt_filter
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.to_ascii_lowercase()));

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, hunt_name, source, active_minutes, idle_minutes,
                        kills, faints, total_xp, xp_per_hour_active, xp_per_hour_real,
                        model_xp_per_hour, notes, pokemon_build, pokemon_xp, started_at, ended_at
                 FROM pokeafk_farm_sessions
                 WHERE (?1 IS NULL OR account_id = ?1)
                   AND (?2 IS NULL OR LOWER(hunt_name) LIKE ?2)
                 ORDER BY ended_at DESC, rowid DESC
                 LIMIT ?3",
            )
            .map_err(map_db_err)?;

        let rows = stmt
            .query_map(params![acc_str, hunt_pat, clamped], read_farm_session_tuple)
            .map_err(map_db_err)?;

        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_farm_session(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn delete_pokeafk_farm_session(&mut self, id: Uuid) -> Result<bool, HubError> {
        let deleted = self
            .conn
            .execute(
                "DELETE FROM pokeafk_farm_sessions WHERE id = ?1",
                [id.to_string()],
            )
            .map_err(map_db_err)?;
        Ok(deleted > 0)
    }

    /// Agrega sessões válidas (`active_minutes >= 5.0`) por hunt e por build de Pokémon
    /// para alimentar a coluna **Medido** na aba Hunts sem atribuir sessões de um Pokémon
    /// forte a outros Pokémon de espécie/nível incompatíveis.
    pub fn measured_xp_by_hunt(
        &self,
        account_id: Option<Uuid>,
    ) -> Result<HashMap<String, MeasuredHuntStats>, HubError> {
        let acc_str = account_id.map(|id| id.to_string());
        let mut stmt = self
            .conn
            .prepare(
                "SELECT hunt_name, active_minutes, idle_minutes, kills, faints,
                        total_xp, xp_per_hour_active, xp_per_hour_real, ended_at, pokemon_build
                 FROM pokeafk_farm_sessions
                 WHERE active_minutes >= ?1
                   AND (?2 IS NULL OR account_id = ?2)
                 ORDER BY ended_at DESC",
            )
            .map_err(map_db_err)?;

        let rows = stmt
            .query_map(params![MIN_MEASURED_SESSION_MINUTES, acc_str], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, f64>(6)?,
                    r.get::<_, f64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })
            .map_err(map_db_err)?;

        struct BuildAccum {
            display_build: String,
            session_count: usize,
            active_mins: f64,
            total_mins: f64,
            total_kills: u64,
            total_xp: f64,
            weighted_real_xp: f64,
            last_recorded_at: i64,
        }

        struct Accum {
            display_name: String,
            session_count: usize,
            active_mins: f64,
            total_mins: f64,
            total_kills: u64,
            total_faints: u64,
            total_xp: f64,
            weighted_active_xp: f64,
            weighted_real_xp: f64,
            last_recorded_at: i64,
            unattributed_sessions: usize,
            builds: HashMap<String, BuildAccum>,
        }

        let mut grouped: HashMap<String, Accum> = HashMap::new();
        for row in rows {
            let (
                hunt_name,
                active,
                idle,
                kills,
                faints,
                total_xp,
                xp_act,
                xp_real,
                ended_at,
                pokemon_build,
            ) = row.map_err(map_db_err)?;
            let clean_name = hunt_name.trim().to_string();
            if clean_name.is_empty() {
                continue;
            }
            let norm_key = clean_name.to_ascii_lowercase();
            let active_clean = active.max(0.0);
            let total_clean = (active_clean + idle.max(0.0)).max(active_clean);
            let entry = grouped.entry(norm_key).or_insert_with(|| Accum {
                display_name: clean_name,
                session_count: 0,
                active_mins: 0.0,
                total_mins: 0.0,
                total_kills: 0,
                total_faints: 0,
                total_xp: 0.0,
                weighted_active_xp: 0.0,
                weighted_real_xp: 0.0,
                last_recorded_at: ended_at,
                unattributed_sessions: 0,
                builds: HashMap::new(),
            });
            entry.session_count += 1;
            entry.active_mins += active_clean;
            entry.total_mins += total_clean;
            entry.total_kills += kills.max(0) as u64;
            entry.total_faints += faints.max(0) as u64;
            entry.total_xp += total_xp.max(0.0);
            entry.weighted_active_xp += xp_act.max(0.0) * active_clean;
            entry.weighted_real_xp += xp_real.max(0.0) * total_clean;
            if ended_at > entry.last_recorded_at {
                entry.last_recorded_at = ended_at;
            }

            let clean_build = pokemon_build
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(build_str) = clean_build {
                let b_key = build_str.to_ascii_lowercase();
                let b_acc = entry.builds.entry(b_key).or_insert_with(|| BuildAccum {
                    display_build: build_str.to_string(),
                    session_count: 0,
                    active_mins: 0.0,
                    total_mins: 0.0,
                    total_kills: 0,
                    total_xp: 0.0,
                    weighted_real_xp: 0.0,
                    last_recorded_at: ended_at,
                });
                b_acc.session_count += 1;
                b_acc.active_mins += active_clean;
                b_acc.total_mins += total_clean;
                b_acc.total_kills += kills.max(0) as u64;
                b_acc.total_xp += total_xp.max(0.0);
                b_acc.weighted_real_xp += xp_real.max(0.0) * total_clean;
                if ended_at > b_acc.last_recorded_at {
                    b_acc.last_recorded_at = ended_at;
                }
            } else {
                entry.unattributed_sessions += 1;
            }
        }

        let mut out = HashMap::with_capacity(grouped.len());
        for acc in grouped.into_values() {
            let avg_xp_real = if acc.total_xp > 0.0 && acc.total_mins > 0.0 {
                acc.total_xp / (acc.total_mins / 60.0)
            } else if acc.total_mins > 0.0 {
                acc.weighted_real_xp / acc.total_mins
            } else {
                0.0
            };
            let avg_xp_active = if acc.total_xp > 0.0 && acc.active_mins > 0.0 {
                acc.total_xp / (acc.active_mins / 60.0)
            } else if acc.active_mins > 0.0 {
                acc.weighted_active_xp / acc.active_mins
            } else {
                0.0
            };
            let avg_kills_h = if acc.active_mins > 0.0 {
                acc.total_kills as f64 / (acc.active_mins / 60.0)
            } else {
                0.0
            };
            let faint_rate_h = if acc.total_mins > 0.0 {
                acc.total_faints as f64 / (acc.total_mins / 60.0)
            } else {
                0.0
            };

            let mut by_build: Vec<crate::game_modules::pokeafk::models::MeasuredBuildStats> = acc
                .builds
                .into_values()
                .map(|b| {
                    let b_xp_real = if b.total_xp > 0.0 && b.total_mins > 0.0 {
                        b.total_xp / (b.total_mins / 60.0)
                    } else if b.total_mins > 0.0 {
                        b.weighted_real_xp / b.total_mins
                    } else {
                        0.0
                    };
                    let b_kph = if b.active_mins > 0.0 {
                        b.total_kills as f64 / (b.active_mins / 60.0)
                    } else {
                        0.0
                    };
                    crate::game_modules::pokeafk::models::MeasuredBuildStats {
                        pokemon_build: b.display_build,
                        session_count: b.session_count,
                        avg_xp_per_hour_real: b_xp_real.round(),
                        avg_kills_per_hour: (b_kph * 10.0).round() / 10.0,
                        last_recorded_at: b.last_recorded_at,
                    }
                })
                .collect();
            by_build.sort_by_key(|a| std::cmp::Reverse(a.last_recorded_at));

            let key = acc.display_name.clone();
            out.insert(
                key,
                MeasuredHuntStats {
                    hunt_name: acc.display_name,
                    session_count: acc.session_count,
                    total_active_minutes: (acc.active_mins * 10.0).round() / 10.0,
                    total_kills: acc.total_kills,
                    total_faints: acc.total_faints,
                    avg_xp_per_hour_real: avg_xp_real.round(),
                    avg_xp_per_hour_active: avg_xp_active.round(),
                    avg_kills_per_hour: (avg_kills_h * 10.0).round() / 10.0,
                    faint_rate_per_hour: (faint_rate_h * 100.0).round() / 100.0,
                    last_recorded_at: acc.last_recorded_at,
                    by_build,
                    unattributed_sessions: acc.unattributed_sessions,
                },
            );
        }
        Ok(out)
    }

    pub fn upsert_pokeafk_bag_state(&mut self, state: &AccountBagState) -> Result<(), HubError> {
        let items_json = serde_json::to_string(&state.items).map_err(|err| {
            HubError::Storage(format!("falha ao serializar itens da bolsa: {err}"))
        })?;
        self.conn
            .execute(
                "INSERT INTO pokeafk_bag_state (
                    account_id, money_pokedollars, gems, diamonds, items_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(account_id) DO UPDATE SET
                    money_pokedollars = excluded.money_pokedollars,
                    gems = excluded.gems,
                    diamonds = excluded.diamonds,
                    items_json = excluded.items_json,
                    updated_at = excluded.updated_at",
                params![
                    state.account_id.to_string(),
                    state.money_pokedollars.map(|v| v as i64),
                    state.gems.map(|v| v as i64),
                    state.diamonds.map(|v| v as i64),
                    items_json,
                    state.updated_at,
                ],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn load_pokeafk_bag_state(
        &self,
        account_id: Uuid,
    ) -> Result<Option<AccountBagState>, HubError> {
        let row = self
            .conn
            .query_row(
                "SELECT account_id, money_pokedollars, gems, diamonds, items_json, updated_at
                 FROM pokeafk_bag_state
                 WHERE account_id = ?1",
                [account_id.to_string()],
                read_bag_state_tuple,
            )
            .optional()
            .map_err(map_db_err)?;
        row.map(tuple_to_bag_state).transpose()
    }

    pub fn list_pokeafk_bag_states(&self) -> Result<Vec<AccountBagState>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT account_id, money_pokedollars, gems, diamonds, items_json, updated_at
                 FROM pokeafk_bag_state
                 ORDER BY updated_at DESC",
            )
            .map_err(map_db_err)?;
        let rows = stmt
            .query_map([], read_bag_state_tuple)
            .map_err(map_db_err)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(tuple_to_bag_state(row.map_err(map_db_err)?)?);
        }
        Ok(out)
    }

    pub fn load_pokeafk_engine_cache(
        &self,
        key: &str,
    ) -> Result<Option<EngineCacheEntry>, HubError> {
        let row = self
            .conn
            .query_row(
                "SELECT cache_key, payload_json, game_version, updated_at
                 FROM pokeafk_engine_cache
                 WHERE cache_key = ?1",
                [key],
                |r| {
                    Ok(EngineCacheEntry {
                        cache_key: r.get(0)?,
                        payload_json: r.get(1)?,
                        game_version: r.get(2)?,
                        updated_at: r.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(map_db_err)?;
        Ok(row)
    }

    pub fn save_pokeafk_engine_cache(
        &mut self,
        key: &str,
        payload_json: &str,
        game_version: Option<&str>,
    ) -> Result<(), HubError> {
        self.conn
            .execute(
                "INSERT INTO pokeafk_engine_cache (cache_key, payload_json, game_version, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(cache_key) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    game_version = excluded.game_version,
                    updated_at = excluded.updated_at",
                params![key, payload_json, game_version, unix_now()],
            )
            .map_err(map_db_err)?;
        Ok(())
    }

    pub fn export_pokeafk_backup_json(&self) -> Result<String, HubError> {
        let bundle = PokeAfkBackupBundle {
            schema_version: POKEAFK_BACKUP_SCHEMA_VERSION,
            exported_at: unix_now(),
            trainer_states: self.list_pokeafk_trainer_states()?,
            encounters: self.query_pokeafk_encounters(&EncounterFilter {
                limit: 5_000,
                ..EncounterFilter::default()
            })?,
            xp_snapshots: self.list_pokeafk_xp_snapshots(None, 2_000)?,
            radar_rules: self.list_radar_rules()?,
            radar_hits: self.list_radar_hits(1_000)?,
            farm_sessions: self.list_pokeafk_farm_sessions(None, None, 2_000)?,
            bag_states: self.list_pokeafk_bag_states()?,
        };
        serde_json::to_string_pretty(&bundle)
            .map_err(|err| HubError::Storage(format!("falha ao serializar backup pokeAFK: {err}")))
    }

    pub fn import_pokeafk_backup_json(
        &mut self,
        raw_json: &str,
    ) -> Result<PokeAfkBackupImportReport, HubError> {
        let bundle: PokeAfkBackupBundle = serde_json::from_str(raw_json).map_err(|err| {
            HubError::Storage(format!("arquivo de backup pokeAFK inválido: {err}"))
        })?;
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let mut report = PokeAfkBackupImportReport::default();

        for state in &bundle.trainer_states {
            let badges_json =
                serde_json::to_string(&state.badges).unwrap_or_else(|_| "[]".to_string());
            let party_json =
                serde_json::to_string(&state.party).unwrap_or_else(|_| "[]".to_string());
            let pc_json = serde_json::to_string(&state.pc).unwrap_or_else(|_| "[]".to_string());
            let current_hunt_json = state
                .current_hunt
                .as_ref()
                .and_then(|h| serde_json::to_string(h).ok());
            tx.execute(
                "INSERT INTO pokeafk_trainer_state (
                    account_id, trainer_name, trainer_level, trainer_xp, vip_active,
                    badges_json, party_json, pc_json, current_hunt_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(account_id) DO UPDATE SET
                    trainer_name = excluded.trainer_name,
                    trainer_level = excluded.trainer_level,
                    trainer_xp = excluded.trainer_xp,
                    vip_active = excluded.vip_active,
                    badges_json = excluded.badges_json,
                    party_json = excluded.party_json,
                    pc_json = excluded.pc_json,
                    current_hunt_json = excluded.current_hunt_json,
                    updated_at = excluded.updated_at",
                params![
                    state.account_id.to_string(),
                    &state.trainer_name,
                    state.trainer_level.map(i64::from),
                    state.trainer_xp.map(|v| v as i64),
                    if state.vip_active { 1i64 } else { 0i64 },
                    badges_json,
                    party_json,
                    pc_json,
                    current_hunt_json,
                    state.updated_at,
                ],
            )
            .map_err(map_db_err)?;
            report.trainer_states += 1;
        }

        for rule in &bundle.radar_rules {
            tx.execute(
                "INSERT INTO pokeafk_radar_rules (
                    id, name, species_filter, shiny_only, max_price_pokedollars, max_price_gems,
                    min_iv, min_level, enabled, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    species_filter = excluded.species_filter,
                    shiny_only = excluded.shiny_only,
                    max_price_pokedollars = excluded.max_price_pokedollars,
                    max_price_gems = excluded.max_price_gems,
                    min_iv = excluded.min_iv,
                    min_level = excluded.min_level,
                    enabled = excluded.enabled,
                    updated_at = excluded.updated_at",
                params![
                    rule.id.to_string(),
                    &rule.name,
                    &rule.species_filter,
                    if rule.shiny_only { 1i64 } else { 0i64 },
                    rule.max_price_pokedollars.map(|v| v as i64),
                    rule.max_price_gems.map(|v| v as i64),
                    rule.min_iv,
                    rule.min_level.map(i64::from),
                    if rule.enabled { 1i64 } else { 0i64 },
                    rule.created_at,
                    rule.updated_at,
                ],
            )
            .map_err(map_db_err)?;
            report.radar_rules += 1;
        }

        for enc in &bundle.encounters {
            let dup: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM pokeafk_encounters
                     WHERE account_id = ?1 AND kind = ?2 AND species = ?3 AND occurred_at = ?4",
                    params![
                        enc.account_id.to_string(),
                        enc.kind.as_str(),
                        &enc.species,
                        enc.occurred_at
                    ],
                    |row| row.get(0),
                )
                .map_err(map_db_err)?;
            if dup == 0 {
                tx.execute(
                    "INSERT INTO pokeafk_encounters (
                        account_id, kind, species, level, iv_pct, nature, ball, location,
                        is_shiny, raw_meta_json, occurred_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        enc.account_id.to_string(),
                        enc.kind.as_str(),
                        &enc.species,
                        enc.level.map(i64::from),
                        enc.iv_pct,
                        &enc.nature,
                        &enc.ball,
                        &enc.location,
                        if enc.is_shiny { 1i64 } else { 0i64 },
                        &enc.raw_meta_json,
                        enc.occurred_at,
                    ],
                )
                .map_err(map_db_err)?;
                report.encounters += 1;
            }
        }

        for snap in &bundle.xp_snapshots {
            let dup: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM pokeafk_xp_snapshots
                     WHERE account_id = ?1 AND trainer_xp = ?2 AND recorded_at = ?3",
                    params![
                        snap.account_id.to_string(),
                        snap.trainer_xp as i64,
                        snap.recorded_at
                    ],
                    |row| row.get(0),
                )
                .map_err(map_db_err)?;
            if dup == 0 {
                tx.execute(
                    "INSERT INTO pokeafk_xp_snapshots (
                        account_id, trainer_level, trainer_xp, hunt_name, measured_xp_per_hour, recorded_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        snap.account_id.to_string(),
                        snap.trainer_level.map(i64::from),
                        snap.trainer_xp as i64,
                        &snap.hunt_name,
                        snap.measured_xp_per_hour,
                        snap.recorded_at,
                    ],
                )
                .map_err(map_db_err)?;
                report.xp_snapshots += 1;
            }
        }

        for hit in &bundle.radar_hits {
            let dup: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM pokeafk_radar_hits
                     WHERE rule_id = ?1 AND listing_fingerprint = ?2",
                    params![hit.rule_id.to_string(), &hit.listing_fingerprint],
                    |row| row.get(0),
                )
                .map_err(map_db_err)?;
            if dup == 0 {
                tx.execute(
                    "INSERT INTO pokeafk_radar_hits (
                        rule_id, account_id, species, level, iv_pct, is_shiny,
                        price_pokedollars, price_gems, seller, listing_fingerprint, seen_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        hit.rule_id.to_string(),
                        hit.account_id.to_string(),
                        &hit.species,
                        hit.level.map(i64::from),
                        hit.iv_pct,
                        if hit.is_shiny { 1i64 } else { 0i64 },
                        hit.price_pokedollars.map(|v| v as i64),
                        hit.price_gems.map(|v| v as i64),
                        &hit.seller,
                        &hit.listing_fingerprint,
                        hit.seen_at,
                    ],
                )
                .map_err(map_db_err)?;
                report.radar_hits += 1;
            }
        }

        for session in &bundle.farm_sessions {
            tx.execute(
                "INSERT INTO pokeafk_farm_sessions (
                    id, account_id, hunt_name, source, active_minutes, idle_minutes,
                    kills, faints, total_xp, xp_per_hour_active, xp_per_hour_real,
                    model_xp_per_hour, notes, pokemon_build, pokemon_xp, started_at, ended_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                 ON CONFLICT(id) DO UPDATE SET
                    account_id = excluded.account_id,
                    hunt_name = excluded.hunt_name,
                    source = excluded.source,
                    active_minutes = excluded.active_minutes,
                    idle_minutes = excluded.idle_minutes,
                    kills = excluded.kills,
                    faints = excluded.faints,
                    total_xp = excluded.total_xp,
                    xp_per_hour_active = excluded.xp_per_hour_active,
                    xp_per_hour_real = excluded.xp_per_hour_real,
                    model_xp_per_hour = excluded.model_xp_per_hour,
                    notes = excluded.notes,
                    pokemon_build = excluded.pokemon_build,
                    pokemon_xp = excluded.pokemon_xp,
                    started_at = excluded.started_at,
                    ended_at = excluded.ended_at",
                params![
                    session.id.to_string(),
                    session.account_id.map(|id| id.to_string()),
                    &session.hunt_name,
                    session.source.as_str(),
                    session.active_minutes,
                    session.idle_minutes,
                    session.kills as i64,
                    session.faints as i64,
                    session.total_xp,
                    session.xp_per_hour_active,
                    session.xp_per_hour_real,
                    session.model_xp_per_hour,
                    &session.notes,
                    &session.pokemon_build,
                    session.pokemon_xp,
                    session.started_at,
                    session.ended_at,
                ],
            )
            .map_err(map_db_err)?;
            report.farm_sessions += 1;
        }

        for bag in &bundle.bag_states {
            let items_json = serde_json::to_string(&bag.items).unwrap_or_else(|_| "[]".to_string());
            tx.execute(
                "INSERT INTO pokeafk_bag_state (
                    account_id, money_pokedollars, gems, diamonds, items_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(account_id) DO UPDATE SET
                    money_pokedollars = excluded.money_pokedollars,
                    gems = excluded.gems,
                    diamonds = excluded.diamonds,
                    items_json = excluded.items_json,
                    updated_at = excluded.updated_at",
                params![
                    bag.account_id.to_string(),
                    bag.money_pokedollars.map(|v| v as i64),
                    bag.gems.map(|v| v as i64),
                    bag.diamonds.map(|v| v as i64),
                    items_json,
                    bag.updated_at,
                ],
            )
            .map_err(map_db_err)?;
            report.bag_states_imported += 1;
        }

        tx.commit().map_err(map_db_err)?;
        Ok(report)
    }
}

type BagStateTuple = (String, Option<i64>, Option<i64>, Option<i64>, String, i64);

fn read_bag_state_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<BagStateTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn tuple_to_bag_state(tuple: BagStateTuple) -> Result<AccountBagState, HubError> {
    let (account_id, money_pokedollars, gems, diamonds, items_json, updated_at) = tuple;
    Ok(AccountBagState {
        account_id: parse_uuid(&account_id)?,
        money_pokedollars: money_pokedollars.and_then(|v| u64::try_from(v).ok()),
        gems: gems.and_then(|v| u64::try_from(v).ok()),
        diamonds: diamonds.and_then(|v| u64::try_from(v).ok()),
        items: serde_json::from_str::<Vec<BagItemEntry>>(&items_json).unwrap_or_default(),
        updated_at,
    })
}

type FarmSessionTuple = (
    String,
    Option<String>,
    String,
    String,
    f64,
    f64,
    i64,
    i64,
    f64,
    f64,
    f64,
    Option<f64>,
    Option<String>,
    Option<String>,
    Option<f64>,
    i64,
    i64,
);

fn read_farm_session_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<FarmSessionTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
        row.get(12)?,
        row.get(13)?,
        row.get(14)?,
        row.get(15)?,
        row.get(16)?,
    ))
}

fn tuple_to_farm_session(tuple: FarmSessionTuple) -> Result<FarmSession, HubError> {
    let (
        id,
        account_id,
        hunt_name,
        source,
        active_minutes,
        idle_minutes,
        kills,
        faints,
        total_xp,
        xp_per_hour_active,
        xp_per_hour_real,
        model_xp_per_hour,
        notes,
        pokemon_build,
        pokemon_xp,
        started_at,
        ended_at,
    ) = tuple;
    Ok(FarmSession {
        id: parse_uuid(&id)?,
        account_id: account_id.as_deref().map(parse_uuid).transpose()?,
        hunt_name,
        source: FarmSessionSource::parse(&source).map_err(HubError::Storage)?,
        active_minutes,
        idle_minutes,
        kills: kills.max(0) as u64,
        faints: faints.max(0) as u64,
        total_xp,
        xp_per_hour_active,
        xp_per_hour_real,
        model_xp_per_hour,
        notes,
        pokemon_build,
        pokemon_xp,
        started_at,
        ended_at,
    })
}

type TrainerStateTuple = (
    String,
    Option<String>,
    Option<i64>,
    Option<i64>,
    i64,
    String,
    String,
    String,
    Option<String>,
    i64,
);

type EncounterTuple = (
    i64,
    String,
    String,
    String,
    Option<i64>,
    Option<f64>,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    Option<String>,
    i64,
);

type RadarRuleTuple = (
    String,
    String,
    String,
    i64,
    Option<i64>,
    Option<i64>,
    Option<f64>,
    Option<i64>,
    i64,
    i64,
    i64,
);

type RadarHitTuple = (
    i64,
    String,
    String,
    String,
    Option<i64>,
    Option<f64>,
    i64,
    Option<i64>,
    Option<i64>,
    Option<String>,
    String,
    i64,
);

fn read_trainer_state_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrainerStateTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn tuple_to_trainer_state(tuple: TrainerStateTuple) -> Result<TrainerState, HubError> {
    let (
        account_id,
        trainer_name,
        trainer_level,
        trainer_xp,
        vip_active,
        badges_json,
        party_json,
        pc_json,
        current_hunt_json,
        updated_at,
    ) = tuple;
    Ok(TrainerState {
        account_id: parse_uuid(&account_id)?,
        trainer_name,
        trainer_level: trainer_level.and_then(|v| u32::try_from(v).ok()),
        trainer_xp: trainer_xp.and_then(|v| u64::try_from(v).ok()),
        vip_active: vip_active != 0,
        badges: serde_json::from_str::<Vec<String>>(&badges_json).unwrap_or_default(),
        party: serde_json::from_str::<Vec<PokemonSnapshot>>(&party_json).unwrap_or_default(),
        pc: serde_json::from_str::<Vec<PokemonSnapshot>>(&pc_json).unwrap_or_default(),
        current_hunt: current_hunt_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<CurrentHuntSnapshot>(raw).ok()),
        updated_at,
    })
}

fn read_encounter_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<EncounterTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}

fn tuple_to_encounter(tuple: EncounterTuple) -> Result<EncounterRecord, HubError> {
    let (
        id,
        account_id,
        kind,
        species,
        level,
        iv_pct,
        nature,
        ball,
        location,
        is_shiny,
        raw_meta_json,
        occurred_at,
    ) = tuple;
    Ok(EncounterRecord {
        id,
        account_id: parse_uuid(&account_id)?,
        kind: EncounterKind::parse(&kind).map_err(HubError::Storage)?,
        species,
        level: level.and_then(|v| u32::try_from(v).ok()),
        iv_pct,
        nature,
        ball,
        location,
        is_shiny: is_shiny != 0,
        raw_meta_json,
        occurred_at,
    })
}

fn read_radar_rule_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<RadarRuleTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn tuple_to_radar_rule(tuple: RadarRuleTuple) -> Result<RadarRule, HubError> {
    let (
        id,
        name,
        species_filter,
        shiny_only,
        max_price_pokedollars,
        max_price_gems,
        min_iv,
        min_level,
        enabled,
        created_at,
        updated_at,
    ) = tuple;
    Ok(RadarRule {
        id: parse_uuid(&id)?,
        name,
        species_filter,
        shiny_only: shiny_only != 0,
        max_price_pokedollars: max_price_pokedollars.and_then(|v| u64::try_from(v).ok()),
        max_price_gems: max_price_gems.and_then(|v| u64::try_from(v).ok()),
        min_iv,
        min_level: min_level.and_then(|v| u32::try_from(v).ok()),
        enabled: enabled != 0,
        created_at,
        updated_at,
    })
}

fn read_radar_hit_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<RadarHitTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}

fn tuple_to_radar_hit(tuple: RadarHitTuple) -> Result<RadarHit, HubError> {
    let (
        id,
        rule_id,
        account_id,
        species,
        level,
        iv_pct,
        is_shiny,
        price_pokedollars,
        price_gems,
        seller,
        listing_fingerprint,
        seen_at,
    ) = tuple;
    Ok(RadarHit {
        id,
        rule_id: parse_uuid(&rule_id)?,
        account_id: parse_uuid(&account_id)?,
        species,
        level: level.and_then(|v| u32::try_from(v).ok()),
        iv_pct,
        is_shiny: is_shiny != 0,
        price_pokedollars: price_pokedollars.and_then(|v| u64::try_from(v).ok()),
        price_gems: price_gems.and_then(|v| u64::try_from(v).ok()),
        seller,
        listing_fingerprint,
        seen_at,
    })
}

type AccountTuple = (
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    Option<String>,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
);
type EventTuple = (
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    i64,
);

fn read_event_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<EventTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn tuple_to_event(tuple: EventTuple) -> Result<SessionEvent, HubError> {
    let (
        id,
        account_id,
        game_name,
        account_name,
        data_store_uuid,
        event_kind,
        detail,
        attempt_number,
        max_attempts,
        backoff_ms,
        created_at,
    ) = tuple;
    Ok(SessionEvent {
        id,
        account_id: parse_uuid(&account_id)?,
        game_name,
        account_name,
        data_store_uuid: parse_uuid(&data_store_uuid)?,
        event_kind: SessionEventKind::parse(&event_kind).map_err(HubError::Storage)?,
        detail,
        attempt_number: attempt_number.and_then(|v| u32::try_from(v).ok()),
        max_attempts: max_attempts.and_then(|v| u32::try_from(v).ok()),
        backoff_ms: backoff_ms.and_then(|v| u64::try_from(v).ok()),
        created_at,
    })
}

fn read_account_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<AccountTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
        row.get(12)?,
        row.get(13)?,
    ))
}

fn tuple_to_account(tuple: AccountTuple) -> Result<AccountProfile, HubError> {
    let (
        id,
        group_id,
        account_name,
        url,
        data_store_uuid,
        is_active,
        sort_order,
        zoom_percent,
        is_muted,
        custom_tag,
        accent_color_idx,
        last_voted_at,
        created_at,
        updated_at,
    ) = tuple;
    Ok(AccountProfile {
        id: parse_uuid(&id)?,
        group_id: parse_uuid(&group_id)?,
        account_name,
        url,
        data_store_uuid: parse_uuid(&data_store_uuid)?,
        is_active: is_active != 0,
        sort_order,
        zoom_percent: clamp_zoom_percent(
            u16::try_from(zoom_percent).unwrap_or(DEFAULT_ZOOM_PERCENT),
        ),
        is_muted: is_muted != 0,
        custom_tag: custom_tag
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        accent_color_idx: accent_color_idx.and_then(|v| u8::try_from(v).ok()),
        last_voted_at,
        created_at,
        updated_at,
    })
}

fn table_column_names(conn: &Connection, table: &str) -> Result<HashSet<String>, HubError> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table});"))
        .map_err(map_db_err)?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(map_db_err)?;
    let mut cols = HashSet::new();
    for row in rows {
        cols.insert(row.map_err(map_db_err)?);
    }
    Ok(cols)
}

fn find_group_by_key_tx(
    tx: &Transaction<'_>,
    group_key: &str,
) -> Result<Option<GameGroup>, HubError> {
    let row = tx
        .query_row(
            "SELECT id, group_key, name, created_at FROM game_groups WHERE group_key = ?1",
            [group_key],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(map_db_err)?;

    match row {
        Some((id, group_key, name, created_at)) => Ok(Some(GameGroup {
            id: parse_uuid(&id)?,
            group_key,
            name,
            created_at,
        })),
        None => Ok(None),
    }
}

fn find_group_by_id_tx(
    tx: &Transaction<'_>,
    group_id: Uuid,
) -> Result<Option<GameGroup>, HubError> {
    let row = tx
        .query_row(
            "SELECT id, group_key, name, created_at FROM game_groups WHERE id = ?1",
            [group_id.to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(map_db_err)?;

    match row {
        Some((id, group_key, name, created_at)) => Ok(Some(GameGroup {
            id: parse_uuid(&id)?,
            group_key,
            name,
            created_at,
        })),
        None => Ok(None),
    }
}

fn find_account_tx(
    tx: &Transaction<'_>,
    account_id: Uuid,
) -> Result<Option<AccountProfile>, HubError> {
    let row = tx
        .query_row(
            "SELECT id, group_id, account_name, url, data_store_uuid, is_active, sort_order,
                    zoom_percent, is_muted, custom_tag, accent_color_idx, last_voted_at,
                    created_at, updated_at
             FROM account_profiles
             WHERE id = ?1",
            [account_id.to_string()],
            read_account_tuple,
        )
        .optional()
        .map_err(map_db_err)?;
    row.map(tuple_to_account).transpose()
}

fn count_active_sessions_tx(tx: &Transaction<'_>, group_id: Uuid) -> Result<usize, HubError> {
    let count: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM account_profiles WHERE group_id = ?1 AND is_active = 1",
            [group_id.to_string()],
            |row| row.get(0),
        )
        .map_err(map_db_err)?;
    Ok(count.max(0) as usize)
}

fn list_group_account_names_tx(
    tx: &Transaction<'_>,
    group_id: Uuid,
) -> Result<Vec<String>, HubError> {
    let mut stmt = tx
        .prepare("SELECT account_name FROM account_profiles WHERE group_id = ?1")
        .map_err(map_db_err)?;
    let rows = stmt
        .query_map([group_id.to_string()], |row| row.get::<_, String>(0))
        .map_err(map_db_err)?;
    let mut names = Vec::new();
    for item in rows {
        names.push(item.map_err(map_db_err)?);
    }
    Ok(names)
}

fn next_default_account_name(existing_names: &[String]) -> String {
    let taken: HashSet<String> = existing_names
        .iter()
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    for idx in 1..=9999 {
        let candidate = format!("Conta {idx}");
        if !taken.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("Conta {}", existing_names.len() + 1)
}

fn set_selected_account_tx(tx: &Transaction<'_>, account_id: Option<Uuid>) -> Result<(), HubError> {
    match account_id {
        Some(id) => {
            tx.execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![SELECTED_ACCOUNT_KEY, id.to_string()],
            )
            .map_err(map_db_err)?;
        }
        None => {
            tx.execute(
                "DELETE FROM app_state WHERE key = ?1",
                [SELECTED_ACCOUNT_KEY],
            )
            .map_err(map_db_err)?;
        }
    }
    Ok(())
}

fn parse_uuid(raw: &str) -> Result<Uuid, HubError> {
    Uuid::parse_str(raw)
        .map_err(|err| HubError::Storage(format!("UUID inválido '{raw}' no SQLite: {err}")))
}

fn map_db_err(err: rusqlite::Error) -> HubError {
    HubError::Storage(err.to_string())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url_policy::validate_game_url;

    #[test]
    fn initializes_only_hub_metadata_tables_in_sqlite() {
        let storage = HubStorage::open_in_memory().unwrap();
        let tables = storage.table_names().unwrap();
        assert_eq!(
            tables,
            vec![
                "account_profiles",
                "app_state",
                "catalog_snapshot",
                "game_groups",
                "pokeafk_bag_state",
                "pokeafk_diagnostic_samples",
                "pokeafk_encounters",
                "pokeafk_engine_cache",
                "pokeafk_farm_sessions",
                "pokeafk_market_prices",
                "pokeafk_radar_hits",
                "pokeafk_radar_rules",
                "pokeafk_trainer_state",
                "pokeafk_xp_snapshots",
                "session_events"
            ]
        );
    }

    #[test]
    fn web_panel_profile_is_stable_across_reopen_and_not_a_game_profile() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-panel-test-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");
        let (panel, account) = {
            let mut storage = HubStorage::open(&db_path).unwrap();
            let panel = storage.web_panel_data_store_uuid().unwrap();
            assert_eq!(storage.web_panel_data_store_uuid().unwrap(), panel);
            let url = validate_game_url("https://pmotschmann.github.io/Evolve/").unwrap();
            let account = storage
                .create_account_session(&url, Some("Evolve"), Some("Conta"))
                .unwrap()
                .1;
            (panel, account)
        };

        let mut reopened = HubStorage::open(&db_path).unwrap();
        assert_eq!(reopened.web_panel_data_store_uuid().unwrap(), panel);
        assert_ne!(account.data_store_uuid, panel);
        assert!(reopened
            .list_accounts()
            .unwrap()
            .iter()
            .all(|acc| acc.data_store_uuid != panel));
        // Excluir a conta remove o perfil dela, nunca o do painel.
        reopened.delete_account(account.id).unwrap();
        assert_eq!(reopened.web_panel_data_store_uuid().unwrap(), panel);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn persists_last_catalog_version_across_reopen_and_revalidation() {
        use crate::catalog::tests::SERVER_CATALOG_JSON;

        let dir =
            std::env::temp_dir().join(format!("idle-hub-catalog-test-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");
        let catalog = Catalog::parse(SERVER_CATALOG_JSON).unwrap();

        {
            let mut storage = HubStorage::open(&db_path).unwrap();
            assert_eq!(storage.load_catalog_snapshot().unwrap(), None);
            // 304 sem cópia local não cria nada.
            storage.touch_catalog_snapshot(50).unwrap();
            assert_eq!(storage.load_catalog_snapshot().unwrap(), None);

            storage
                .save_catalog_snapshot(&catalog, Some("\"v1\""), 100)
                .unwrap();
            storage.touch_catalog_snapshot(400).unwrap();
        }

        let mut reopened = HubStorage::open(&db_path).unwrap();
        let snapshot = reopened.load_catalog_snapshot().unwrap().unwrap();
        assert_eq!(snapshot.catalog, catalog);
        assert_eq!(snapshot.etag.as_deref(), Some("\"v1\""));
        assert_eq!(snapshot.fetched_at, 100);
        assert_eq!(snapshot.checked_at, 400);

        // Uma versão nova substitui a anterior (linha única).
        let mut newer = catalog.clone();
        newer.version = "2026-12-20.1".to_string();
        newer.games.truncate(1);
        reopened.save_catalog_snapshot(&newer, None, 900).unwrap();
        let snapshot = reopened.load_catalog_snapshot().unwrap().unwrap();
        assert_eq!(snapshot.catalog, newer);
        assert_eq!(snapshot.etag, None);
        assert_eq!((snapshot.fetched_at, snapshot.checked_at), (900, 900));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reports_corrupted_catalog_cache_as_storage_error() {
        let storage = HubStorage::open_in_memory().unwrap();
        storage
            .conn
            .execute(
                "INSERT INTO catalog_snapshot (id, version, etag, body, fetched_at, checked_at)
                 VALUES (1, 'x', NULL, '{nao e json', 1, 1)",
                [],
            )
            .unwrap();
        assert!(matches!(
            storage.load_catalog_snapshot(),
            Err(HubError::Storage(msg)) if msg.contains("catálogo")
        ));
    }

    #[test]
    fn upgrades_existing_v2_database_with_catalog_table() {
        let dir = std::env::temp_dir().join(format!(
            "idle-hub-catalog-upgrade-{}",
            Uuid::new_v4().simple()
        ));
        let db_path = dir.join("idle-hub.sqlite3");
        {
            let mut storage = HubStorage::open(&db_path).unwrap();
            let url = validate_game_url("https://trimps.github.io/").unwrap();
            storage
                .create_account_session(&url, Some("Trimps"), Some("Conta A"))
                .unwrap();
            storage
                .conn
                .execute_batch("DROP TABLE catalog_snapshot; PRAGMA user_version = 2;")
                .unwrap();
        }

        let storage = HubStorage::open(&db_path).unwrap();
        let version: i64 = storage
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 9);
        assert_eq!(storage.list_accounts().unwrap().len(), 1);
        assert_eq!(storage.load_catalog_snapshot().unwrap(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_groups_accounts_and_selection_across_reopen() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-db-test-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");

        let (group_a, acc_1, acc_2) = {
            let mut storage = HubStorage::open(&db_path).unwrap();
            let url1 = validate_game_url("https://pmotschmann.github.io/Evolve/").unwrap();
            let (g1, a1) = storage
                .create_account_session(&url1, Some("Evolve Idle"), Some("Principal"))
                .unwrap();
            let (g2, a2) = storage.create_account_session(&url1, None, None).unwrap();
            assert_eq!(g1.id, g2.id);
            assert_eq!(a2.account_name, "Conta 1");
            assert_ne!(a1.data_store_uuid, a2.data_store_uuid);
            (g1, a1, a2)
        };

        let reopened = HubStorage::open(&db_path).unwrap();
        let groups = reopened.list_groups().unwrap();
        let accounts = reopened.list_accounts().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0], group_a);
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0], acc_1);
        assert_eq!(accounts[1], acc_2);
        assert_eq!(reopened.get_selected_account_id().unwrap(), Some(acc_2.id));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deletes_empty_group_when_last_account_is_removed() {
        let mut storage = HubStorage::open_in_memory().unwrap();
        let url = validate_game_url("https://trimps.github.io/").unwrap();
        let (_, acc) = storage
            .create_account_session(&url, Some("Trimps"), Some("Conta A"))
            .unwrap();
        assert_eq!(storage.list_groups().unwrap().len(), 1);

        storage.delete_account(acc.id).unwrap();
        assert!(storage.list_accounts().unwrap().is_empty());
        assert!(storage.list_groups().unwrap().is_empty());
    }

    #[test]
    fn persists_live_panel_width_in_app_state() {
        let dir = std::env::temp_dir().join(format!(
            "idle-hub-db-panel-width-{}",
            Uuid::new_v4().simple()
        ));
        let db_path = dir.join("idle-hub.sqlite3");
        {
            let mut storage = HubStorage::open(&db_path).unwrap();
            assert_eq!(storage.get_live_panel_width().unwrap(), None);
            storage.set_live_panel_width(612.0).unwrap();
            storage.set_live_panel_width(640.0).unwrap();
        }
        let reopened = HubStorage::open(&db_path).unwrap();
        assert_eq!(reopened.get_live_panel_width().unwrap(), Some(640.0));
        // Valor corrompido não vira largura.
        reopened
            .conn
            .execute(
                "UPDATE app_state SET value = 'NaN' WHERE key = ?1",
                [LIVE_PANEL_WIDTH_KEY],
            )
            .unwrap();
        assert_eq!(reopened.get_live_panel_width().unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_view_mode_in_app_state_and_defaults_to_focus() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-db-viewmode-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");

        {
            let mut storage = HubStorage::open(&db_path).unwrap();
            assert_eq!(storage.get_view_mode().unwrap(), ViewMode::Focus);
            storage.set_view_mode(ViewMode::Grid).unwrap();
            assert_eq!(storage.get_view_mode().unwrap(), ViewMode::Grid);
        }

        {
            let mut reopened = HubStorage::open(&db_path).unwrap();
            assert_eq!(reopened.get_view_mode().unwrap(), ViewMode::Grid);
            assert_eq!(
                reopened.table_names().unwrap(),
                vec![
                    "account_profiles",
                    "app_state",
                    "catalog_snapshot",
                    "game_groups",
                    "pokeafk_bag_state",
                    "pokeafk_diagnostic_samples",
                    "pokeafk_encounters",
                    "pokeafk_engine_cache",
                    "pokeafk_farm_sessions",
                    "pokeafk_market_prices",
                    "pokeafk_radar_hits",
                    "pokeafk_radar_rules",
                    "pokeafk_trainer_state",
                    "pokeafk_xp_snapshots",
                    "session_events"
                ]
            );
            reopened.set_view_mode(ViewMode::Focus).unwrap();
        }

        let reopened_again = HubStorage::open(&db_path).unwrap();
        assert_eq!(reopened_again.get_view_mode().unwrap(), ViewMode::Focus);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_and_filters_session_events_across_reopen_and_cascades_on_delete() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-db-events-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");

        let (acc1, acc2) = {
            let mut storage = HubStorage::open(&db_path).unwrap();
            let url = validate_game_url("https://pmotschmann.github.io/Evolve/").unwrap();
            let (group, acc1) = storage
                .create_account_session(&url, Some("Evolve Idle"), Some("Conta 1"))
                .unwrap();
            let (_, acc2) = storage
                .create_account_session(&url, Some("Evolve Idle"), Some("Conta 2"))
                .unwrap();

            storage
                .record_session_event(&NewSessionEvent {
                    account_id: acc1.id,
                    game_name: group.name.clone(),
                    account_name: acc1.account_name.clone(),
                    data_store_uuid: acc1.data_store_uuid,
                    event_kind: SessionEventKind::Disconnected,
                    detail: "Falha controlada".into(),
                    attempt_number: None,
                    max_attempts: Some(3),
                    backoff_ms: None,
                    created_at: 1_700_000_001,
                })
                .unwrap();

            storage
                .record_session_event(&NewSessionEvent {
                    account_id: acc1.id,
                    game_name: group.name.clone(),
                    account_name: acc1.account_name.clone(),
                    data_store_uuid: acc1.data_store_uuid,
                    event_kind: SessionEventKind::ReconnectAttempt,
                    detail: "Tentativa 1/3".into(),
                    attempt_number: Some(1),
                    max_attempts: Some(3),
                    backoff_ms: Some(2_000),
                    created_at: 1_700_000_003,
                })
                .unwrap();

            storage
                .record_session_event(&NewSessionEvent {
                    account_id: acc1.id,
                    game_name: group.name.clone(),
                    account_name: acc1.account_name.clone(),
                    data_store_uuid: acc1.data_store_uuid,
                    event_kind: SessionEventKind::Recovered,
                    detail: "Recuperada na tentativa 1/3".into(),
                    attempt_number: Some(1),
                    max_attempts: Some(3),
                    backoff_ms: None,
                    created_at: 1_700_000_004,
                })
                .unwrap();

            storage
                .record_session_event(&NewSessionEvent {
                    account_id: acc2.id,
                    game_name: group.name.clone(),
                    account_name: acc2.account_name.clone(),
                    data_store_uuid: acc2.data_store_uuid,
                    event_kind: SessionEventKind::LoginRequired,
                    detail: "HTTP 401 — login necessário".into(),
                    attempt_number: None,
                    max_attempts: None,
                    backoff_ms: None,
                    created_at: 1_700_000_010,
                })
                .unwrap();

            (acc1, acc2)
        };

        let mut reopened = HubStorage::open(&db_path).unwrap();
        let all_events = reopened.list_session_events(None, 50).unwrap();
        assert_eq!(all_events.len(), 4);
        // Mais recente primeiro
        assert_eq!(all_events[0].event_kind, SessionEventKind::LoginRequired);
        assert_eq!(all_events[0].account_id, acc2.id);
        assert_eq!(all_events[1].event_kind, SessionEventKind::Recovered);
        assert_eq!(all_events[2].event_kind, SessionEventKind::ReconnectAttempt);
        assert_eq!(all_events[2].backoff_ms, Some(2_000));
        assert_eq!(all_events[3].event_kind, SessionEventKind::Disconnected);

        let acc1_events = reopened.list_session_events(Some(acc1.id), 50).unwrap();
        assert_eq!(acc1_events.len(), 3);
        assert!(acc1_events
            .iter()
            .all(|ev| ev.account_id == acc1.id && ev.data_store_uuid == acc1.data_store_uuid));

        // Remover perfil apaga eventos vinculados em cascata
        reopened.delete_account(acc1.id).unwrap();
        assert_eq!(reopened.count_session_events(Some(acc1.id)).unwrap(), 0);
        assert_eq!(reopened.count_session_events(None).unwrap(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_real_v3_database_through_v4_v5_v6_preserving_accounts() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-v3-migration-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");
        fs::create_dir_all(&dir).unwrap();

        let group_id = Uuid::new_v4();
        let acc_id = Uuid::new_v4();
        let ds_uuid = Uuid::new_v4();

        // Constrói um banco v3 autêntico (sem zoom_percent, sem is_muted, sem tabelas pokeafk_*)
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                PRAGMA foreign_keys = ON;
                CREATE TABLE game_groups (
                    id TEXT PRIMARY KEY NOT NULL,
                    group_key TEXT NOT NULL UNIQUE,
                    name TEXT NOT NULL,
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE account_profiles (
                    id TEXT PRIMARY KEY NOT NULL,
                    group_id TEXT NOT NULL REFERENCES game_groups(id) ON DELETE CASCADE,
                    account_name TEXT NOT NULL,
                    url TEXT NOT NULL,
                    data_store_uuid TEXT NOT NULL UNIQUE,
                    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
                    sort_order INTEGER NOT NULL DEFAULT 0,
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );
                CREATE TABLE app_state (
                    key TEXT PRIMARY KEY NOT NULL,
                    value TEXT NOT NULL
                );
                CREATE TABLE session_events (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    account_id TEXT NOT NULL REFERENCES account_profiles(id) ON DELETE CASCADE,
                    game_name TEXT NOT NULL,
                    account_name TEXT NOT NULL,
                    data_store_uuid TEXT NOT NULL,
                    event_kind TEXT NOT NULL,
                    detail TEXT NOT NULL,
                    attempt_number INTEGER,
                    max_attempts INTEGER,
                    backoff_ms INTEGER,
                    created_at INTEGER NOT NULL
                );
                CREATE TABLE catalog_snapshot (
                    id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1),
                    version TEXT NOT NULL,
                    etag TEXT,
                    body TEXT NOT NULL,
                    fetched_at INTEGER NOT NULL,
                    checked_at INTEGER NOT NULL
                );
                PRAGMA user_version = 3;
                ",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO game_groups (id, group_key, name, created_at) VALUES (?1, 'pokeafk.io', 'pokeAFK', 100)",
                [group_id.to_string()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO account_profiles (id, group_id, account_name, url, data_store_uuid, is_active, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, 'Principal', 'https://pokeafk.io/', ?3, 1, 0, 100, 100)",
                params![acc_id.to_string(), group_id.to_string(), ds_uuid.to_string()],
            )
            .unwrap();
        }

        // Reabre com HubStorage::open -> migra v3 -> v4 -> v5 -> v6 -> v7 -> v8
        let storage = HubStorage::open(&db_path).unwrap();
        let version: i64 = storage
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 9);

        let accounts = storage.list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, acc_id);
        assert_eq!(accounts[0].zoom_percent, DEFAULT_ZOOM_PERCENT);
        assert!(!accounts[0].is_muted);

        let tables = storage.table_names().unwrap();
        assert_eq!(tables.len(), 15);
        for expected in [
            "pokeafk_bag_state",
            "pokeafk_trainer_state",
            "pokeafk_encounters",
            "pokeafk_xp_snapshots",
            "pokeafk_radar_rules",
            "pokeafk_radar_hits",
            "pokeafk_market_prices",
            "pokeafk_diagnostic_samples",
            "pokeafk_farm_sessions",
            "pokeafk_engine_cache",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "tabela ausente: {expected}"
            );
        }

        // Banco novo em memória também nasce na versão atual
        let fresh = HubStorage::open_in_memory().unwrap();
        let fresh_ver: i64 = fresh
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(fresh_ver, 9);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_v6_database_to_v7_adding_bag_state_and_farm_columns() {
        let dir =
            std::env::temp_dir().join(format!("idle-hub-v6-migration-{}", Uuid::new_v4().simple()));
        let db_path = dir.join("idle-hub.sqlite3");
        fs::create_dir_all(&dir).unwrap();

        let existing_session_id = Uuid::new_v4();
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "
                CREATE TABLE game_groups (id TEXT PRIMARY KEY NOT NULL, group_key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, created_at INTEGER NOT NULL);
                CREATE TABLE account_profiles (id TEXT PRIMARY KEY NOT NULL, group_id TEXT NOT NULL, account_name TEXT NOT NULL, url TEXT NOT NULL, data_store_uuid TEXT NOT NULL UNIQUE, is_active INTEGER NOT NULL DEFAULT 1, sort_order INTEGER NOT NULL DEFAULT 0, zoom_percent INTEGER NOT NULL DEFAULT 100, is_muted INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                CREATE TABLE app_state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                CREATE TABLE session_events (id INTEGER PRIMARY KEY AUTOINCREMENT, account_id TEXT NOT NULL, game_name TEXT NOT NULL, account_name TEXT NOT NULL, data_store_uuid TEXT NOT NULL, event_kind TEXT NOT NULL, detail TEXT NOT NULL, attempt_number INTEGER, max_attempts INTEGER, backoff_ms INTEGER, created_at INTEGER NOT NULL);
                CREATE TABLE catalog_snapshot (id INTEGER PRIMARY KEY NOT NULL CHECK (id = 1), version TEXT NOT NULL, etag TEXT, body TEXT NOT NULL, fetched_at INTEGER NOT NULL, checked_at INTEGER NOT NULL);
                CREATE TABLE pokeafk_farm_sessions (
                    id TEXT PRIMARY KEY NOT NULL,
                    account_id TEXT,
                    hunt_name TEXT NOT NULL,
                    source TEXT NOT NULL,
                    active_minutes REAL NOT NULL,
                    idle_minutes REAL NOT NULL,
                    kills INTEGER NOT NULL,
                    faints INTEGER NOT NULL,
                    total_xp REAL NOT NULL,
                    xp_per_hour_active REAL NOT NULL,
                    xp_per_hour_real REAL NOT NULL,
                    model_xp_per_hour REAL,
                    notes TEXT,
                    started_at INTEGER NOT NULL,
                    ended_at INTEGER NOT NULL
                );
                PRAGMA user_version = 6;
                ",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO pokeafk_farm_sessions (id, account_id, hunt_name, source, active_minutes, idle_minutes, kills, faints, total_xp, xp_per_hour_active, xp_per_hour_real, model_xp_per_hour, notes, started_at, ended_at)
                 VALUES (?1, NULL, 'Magcargo', 'manual', 30.0, 2.0, 600, 0, 1200000.0, 2400000.0, 2250000.0, 2300000.0, 'v6 row', 100, 2020)",
                [existing_session_id.to_string()],
            )
            .unwrap();
        }

        let mut storage = HubStorage::open(&db_path).unwrap();
        let ver: i64 = storage
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .unwrap();
        assert_eq!(ver, 9);

        let sessions = storage.list_pokeafk_farm_sessions(None, None, 20).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, existing_session_id);
        assert_eq!(sessions[0].pokemon_build, None);
        assert_eq!(sessions[0].pokemon_xp, None);

        let acc_id = Uuid::new_v4();
        let bag = AccountBagState {
            account_id: acc_id,
            money_pokedollars: Some(208_115_224),
            gems: Some(21),
            diamonds: Some(5),
            items: vec![BagItemEntry {
                item_id: "ultra-ball".to_string(),
                name: "Ultra Ball".to_string(),
                category: "pokeballs".to_string(),
                quantity: 1075,
            }],
            updated_at: 1_700_000_999,
        };
        storage.upsert_pokeafk_bag_state(&bag).unwrap();
        assert_eq!(storage.load_pokeafk_bag_state(acc_id).unwrap(), Some(bag));
        assert_eq!(storage.list_pokeafk_bag_states().unwrap().len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_app_settings_zoom_and_mute_across_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "idle-hub-settings-test-{}",
            Uuid::new_v4().simple()
        ));
        let db_path = dir.join("idle-hub.sqlite3");

        let acc_id = {
            let mut storage = HubStorage::open(&db_path).unwrap();
            let url = validate_game_url("https://pokeafk.io/").unwrap();
            let (_, acc) = storage
                .create_account_session(&url, Some("pokeAFK"), Some("Main"))
                .unwrap();

            let updated_zoom = storage.set_account_zoom(acc.id, 999).unwrap();
            assert_eq!(updated_zoom.zoom_percent, 200);
            let updated_mute = storage.set_account_muted(acc.id, true).unwrap();
            assert!(updated_mute.is_muted);

            let custom = AppSettings {
                design_theme: DesignTheme::Claude,
                audio_mute_mode: AudioMuteMode::MuteGame,
                auto_reopen_enabled: false,
                freeze_timeout_secs: 90,
                disconnect_reopen_secs: 240,
                open_accounts_on_startup: false,
                alerts_enabled: true,
                alert_sound_enabled: false,
                ram_alert_threshold_mb: 1024,
                auto_optimize_ram_hours: 6,
                vote_reminder_enabled: false,
                dismissed_update_version: Some("0.4.0".to_string()),
                last_update_check_at: Some(1_700_000_123),
            };
            storage.save_app_settings(&custom).unwrap();
            acc.id
        };

        let reopened = HubStorage::open(&db_path).unwrap();
        let acc = reopened.find_account(acc_id).unwrap().unwrap();
        assert_eq!(acc.zoom_percent, 200);
        assert!(acc.is_muted);

        let loaded = reopened.load_app_settings().unwrap();
        assert_eq!(loaded.design_theme, DesignTheme::Claude);
        assert_eq!(loaded.audio_mute_mode, AudioMuteMode::MuteGame);
        assert!(!loaded.auto_reopen_enabled);
        assert_eq!(loaded.freeze_timeout_secs, 90);
        assert_eq!(loaded.disconnect_reopen_secs, 240);
        assert!(!loaded.open_accounts_on_startup);
        assert!(loaded.alerts_enabled);
        assert!(!loaded.alert_sound_enabled);
        assert_eq!(loaded.dismissed_update_version.as_deref(), Some("0.4.0"));
        assert_eq!(loaded.last_update_check_at, Some(1_700_000_123));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_pokeafk_tables_ring_buffer_measured_xp_and_backup_restore() {
        use crate::game_modules::pokeafk::models::export_encounters_csv;

        let mut storage = HubStorage::open_in_memory().unwrap();
        let acc_id = Uuid::new_v4();

        // 1. Trainer state
        let mut trainer = TrainerState::empty(acc_id, 1_700_000_100);
        trainer.trainer_name = Some("Red".to_string());
        trainer.trainer_level = Some(130);
        trainer.trainer_xp = Some(5_000_000);
        trainer.vip_active = true;
        trainer.badges = vec!["Boulder".to_string(), "Cascade".to_string()];
        trainer.party.push(PokemonSnapshot {
            uid: None,
            species: "Blastoise".to_string(),
            nickname: Some("Shell".to_string()),
            level: 133,
            iv_pct: Some(88.0),
            ivs_json: None,
            nature: Some("Modest".to_string()),
            moves: Vec::new(),
            is_shiny: false,
            slot: Some(0),
            storage: "party".to_string(),
        });
        storage.upsert_pokeafk_trainer_state(&trainer).unwrap();
        assert_eq!(
            storage.load_pokeafk_trainer_state(acc_id).unwrap(),
            Some(trainer.clone())
        );

        // 2. Encounters + CSV export
        let enc1 = storage
            .insert_pokeafk_encounter(&NewEncounterRecord {
                account_id: acc_id,
                kind: EncounterKind::Capture,
                species: "Pikachu".to_string(),
                level: Some(25),
                iv_pct: Some(82.5),
                nature: Some("Timid".to_string()),
                ball: Some("Ultra Ball".to_string()),
                location: Some("Viridian, Forest".to_string()),
                is_shiny: false,
                raw_meta_json: None,
                occurred_at: 1000,
            })
            .unwrap();
        let enc2 = storage
            .insert_pokeafk_encounter(&NewEncounterRecord {
                account_id: acc_id,
                kind: EncounterKind::Shiny,
                species: "Charizard".to_string(),
                level: Some(120),
                iv_pct: Some(95.0),
                nature: Some("Modest".to_string()),
                ball: Some("Master Ball".to_string()),
                location: Some("Mt. \"Ember\"".to_string()),
                is_shiny: true,
                raw_meta_json: None,
                occurred_at: 1005,
            })
            .unwrap();
        let _ = (enc1, enc2);

        let shiny_only = storage
            .query_pokeafk_encounters(&EncounterFilter {
                shiny_only: true,
                ..EncounterFilter::default()
            })
            .unwrap();
        assert_eq!(shiny_only.len(), 1);
        assert_eq!(shiny_only[0].species, "Charizard");

        let summary = storage.pokeafk_encounter_summary(Some(acc_id)).unwrap();
        assert_eq!(summary.total, 2);
        assert_eq!(summary.captures, 1);
        assert_eq!(summary.shinies, 1);

        let all_enc = storage
            .query_pokeafk_encounters(&EncounterFilter::default())
            .unwrap();
        let mut names = HashMap::new();
        names.insert(acc_id, "Conta Principal".to_string());
        let csv = export_encounters_csv(&all_enc, &names);
        assert!(csv.contains("\"Viridian, Forest\""));
        assert!(csv.contains("\"Mt. \"\"Ember\"\"\""));
        assert!(csv.contains("Charizard"));

        // 3. XP snapshots
        storage
            .insert_pokeafk_xp_snapshot(&NewXpSnapshot {
                account_id: acc_id,
                trainer_level: Some(130),
                trainer_xp: 5_000_000,
                hunt_name: Some("Magcargo".to_string()),
                measured_xp_per_hour: Some(1_250_000.0),
                recorded_at: 1000,
            })
            .unwrap();
        assert_eq!(
            storage
                .list_pokeafk_xp_snapshots(Some(acc_id), 10)
                .unwrap()
                .len(),
            1
        );

        // 4. Radar rules & deduped hits
        let rule = RadarRule {
            id: Uuid::new_v4(),
            name: "Magcargo Shiny".to_string(),
            species_filter: "Magcargo".to_string(),
            shiny_only: true,
            max_price_pokedollars: Some(500_000),
            max_price_gems: None,
            min_iv: Some(80.0),
            min_level: None,
            enabled: true,
            created_at: 1000,
            updated_at: 1000,
        };
        storage.upsert_radar_rule(&rule).unwrap();
        assert_eq!(storage.list_radar_rules().unwrap().len(), 1);

        let hit = NewRadarHit {
            rule_id: rule.id,
            account_id: acc_id,
            species: "Magcargo".to_string(),
            level: Some(110),
            iv_pct: Some(88.0),
            is_shiny: true,
            price_pokedollars: Some(400_000),
            price_gems: None,
            seller: Some("Ash".to_string()),
            listing_fingerprint: "magcargo:abc123".to_string(),
            seen_at: 1010,
        };
        assert!(storage.insert_radar_hit_if_new(&hit).unwrap().is_some());
        assert!(storage.insert_radar_hit_if_new(&hit).unwrap().is_none());
        assert_eq!(storage.list_radar_hits(10).unwrap().len(), 1);

        // 5. Diagnostics ring buffer cap (500)
        for i in 0..(MAX_DIAGNOSTIC_SAMPLES + 12) {
            storage
                .insert_diagnostic_sample(&NewDiagnosticSample {
                    account_id: acc_id,
                    transport: "ws".to_string(),
                    event_name: format!("ev_{i}"),
                    sanitized_schema_json: "{}".to_string(),
                    captured_at: 2000 + i,
                })
                .unwrap();
        }
        let samples = storage
            .list_diagnostic_samples((MAX_DIAGNOSTIC_SAMPLES + 50) as usize)
            .unwrap();
        assert_eq!(samples.len(), MAX_DIAGNOSTIC_SAMPLES as usize);
        assert_eq!(
            samples[0].event_name,
            format!("ev_{}", MAX_DIAGNOSTIC_SAMPLES + 11)
        );

        // 6. Farm sessions & measured_xp_by_hunt (>= 5 min rule)
        let short_session = FarmSession {
            id: Uuid::new_v4(),
            account_id: Some(acc_id),
            hunt_name: "Magcargo".to_string(),
            source: FarmSessionSource::Manual,
            active_minutes: 4.9,
            idle_minutes: 0.0,
            kills: 100,
            faints: 0,
            total_xp: 999_999.0,
            xp_per_hour_active: 12_000_000.0,
            xp_per_hour_real: 12_000_000.0,
            model_xp_per_hour: None,
            notes: None,
            pokemon_build: Some("Blastoise Nv. 133".to_string()),
            pokemon_xp: Some(500_000.0),
            started_at: 3000,
            ended_at: 3294,
        };
        let valid_session = FarmSession {
            id: Uuid::new_v4(),
            account_id: Some(acc_id),
            hunt_name: "Magcargo".to_string(),
            source: FarmSessionSource::Auto,
            active_minutes: 30.0,
            idle_minutes: 0.0,
            kills: 690,
            faints: 0,
            total_xp: 600_000.0,
            xp_per_hour_active: 1_200_000.0,
            xp_per_hour_real: 1_200_000.0,
            model_xp_per_hour: Some(1_250_000.0),
            notes: None,
            pokemon_build: Some("Blastoise Nv. 133 · Modest".to_string()),
            pokemon_xp: Some(1_200_000.0),
            started_at: 4000,
            ended_at: 5800,
        };
        storage.insert_pokeafk_farm_session(&short_session).unwrap();
        storage.insert_pokeafk_farm_session(&valid_session).unwrap();

        let bag_state = AccountBagState {
            account_id: acc_id,
            money_pokedollars: Some(21_000_000),
            gems: Some(42),
            diamonds: Some(3),
            items: vec![
                BagItemEntry {
                    item_id: "ultra-ball".to_string(),
                    name: "Ultra Ball".to_string(),
                    category: "pokeballs".to_string(),
                    quantity: 540,
                },
                BagItemEntry {
                    item_id: "hyper-potion".to_string(),
                    name: "Hiper Poção".to_string(),
                    category: "healing".to_string(),
                    quantity: 120,
                },
            ],
            updated_at: 5_900,
        };
        storage.upsert_pokeafk_bag_state(&bag_state).unwrap();
        assert_eq!(
            storage.load_pokeafk_bag_state(acc_id).unwrap(),
            Some(bag_state.clone())
        );

        let measured = storage.measured_xp_by_hunt(Some(acc_id)).unwrap();
        let mag = measured.get("Magcargo").expect("Magcargo medido");
        // Sessão de 4.9 min deve ser ignorada; apenas a sessão de 30 min entra
        assert_eq!(mag.session_count, 1);
        assert_eq!(mag.avg_xp_per_hour_real, 1_200_000.0);

        // 7. Engine cache
        storage
            .save_pokeafk_engine_cache("reference_check", r#"{"status":"ok"}"#, Some("2.4"))
            .unwrap();
        let cache = storage
            .load_pokeafk_engine_cache("reference_check")
            .unwrap()
            .expect("cache");
        assert_eq!(cache.payload_json, r#"{"status":"ok"}"#);
        assert_eq!(cache.game_version.as_deref(), Some("2.4"));

        // 8. JSON backup & restore roundtrip + backward-compatible v5 bundle sem farm_sessions/bag_states
        let exported = storage.export_pokeafk_backup_json().unwrap();
        let mut target = HubStorage::open_in_memory().unwrap();
        let report1 = target.import_pokeafk_backup_json(&exported).unwrap();
        assert_eq!(report1.trainer_states, 1);
        assert_eq!(report1.encounters, 2);
        assert_eq!(report1.xp_snapshots, 1);
        assert_eq!(report1.radar_rules, 1);
        assert_eq!(report1.radar_hits, 1);
        assert_eq!(report1.farm_sessions, 2);
        assert_eq!(report1.bag_states_imported, 1);
        assert_eq!(
            target.load_pokeafk_bag_state(acc_id).unwrap(),
            Some(bag_state)
        );
        let imported_sessions = target.list_pokeafk_farm_sessions(None, None, 10).unwrap();
        assert_eq!(
            imported_sessions[0].pokemon_build.as_deref(),
            Some("Blastoise Nv. 133 · Modest")
        );
        assert_eq!(imported_sessions[0].pokemon_xp, Some(1_200_000.0));

        // Re-importação idempotente não duplica encontros/xp/radar_hits
        let report2 = target.import_pokeafk_backup_json(&exported).unwrap();
        assert_eq!(report2.encounters, 0);
        assert_eq!(report2.xp_snapshots, 0);
        assert_eq!(report2.radar_hits, 0);

        // Bundle legado v5 (schema_version = 1, sem campo `farm_sessions` nem `bag_states`)
        let v5_json = format!(
            r#"{{"schema_version":1,"exported_at":1700000000,"trainer_states":[],"encounters":[],"xp_snapshots":[],"radar_rules":[{}],"radar_hits":[]}}"#,
            serde_json::to_string(&rule).unwrap()
        );
        let mut v5_target = HubStorage::open_in_memory().unwrap();
        let v5_report = v5_target.import_pokeafk_backup_json(&v5_json).unwrap();
        assert_eq!(v5_report.radar_rules, 1);
        assert_eq!(v5_report.farm_sessions, 0);
        assert_eq!(v5_report.bag_states_imported, 0);
    }

    #[test]
    fn v8_reordering_customization_voting_and_market_price_history() {
        let mut storage = HubStorage::open_in_memory().unwrap();
        let u1 = validate_game_url("https://pokeafk.io").unwrap();
        let u2 = validate_game_url("https://pokeidle.io").unwrap();

        let (g1, a1) = storage
            .create_account_session(&u1, Some("pokeAFK"), Some("Conta 1"))
            .unwrap();
        let (_, a2) = storage
            .create_account_session(&u1, Some("pokeAFK"), Some("Conta 2"))
            .unwrap();
        let (g2, _) = storage
            .create_account_session(&u2, Some("PokeIdle"), Some("Main"))
            .unwrap();

        // Reorder groups (move g2 up)
        assert!(storage.move_group_order(g2.id, -1).unwrap());
        let groups = storage.list_groups().unwrap();
        assert_eq!(groups[0].id, g2.id);
        assert_eq!(groups[1].id, g1.id);

        // Reorder accounts inside g1 (move a2 up)
        assert!(storage.move_account_order(a2.id, -1).unwrap());
        let accs: Vec<AccountProfile> = storage
            .list_accounts()
            .unwrap()
            .into_iter()
            .filter(|a| a.group_id == g1.id)
            .collect();
        assert_eq!(accs[0].id, a2.id);
        assert_eq!(accs[1].id, a1.id);

        // Customization & voting
        let customized = storage
            .set_account_customization(a1.id, Some("Principal"), Some(3))
            .unwrap();
        assert_eq!(customized.custom_tag.as_deref(), Some("Principal"));
        assert_eq!(customized.accent_color_idx, Some(3));

        let voted = storage.mark_account_voted(a1.id, 1_750_000_000).unwrap();
        assert_eq!(voted.last_voted_at, Some(1_750_000_000));

        // Rename & group mute
        let renamed = storage.rename_group(g1.id, "pokeAFK Principal").unwrap();
        assert_eq!(renamed.name, "pokeAFK Principal");
        storage.set_group_muted(g1.id, true).unwrap();
        assert!(storage
            .list_accounts()
            .unwrap()
            .into_iter()
            .filter(|a| a.group_id == g1.id)
            .all(|a| a.is_muted));

        // Market price history & median stats
        storage
            .record_pokeafk_market_price(
                "lid-a",
                "Alakazam",
                false,
                "pokedollar",
                100_000,
                Some(80),
                Some(100.0),
                1_750_000_001,
            )
            .unwrap();
        storage
            .record_pokeafk_market_price(
                "lid-b",
                "Alakazam",
                false,
                "pokedollar",
                200_000,
                Some(85),
                Some(110.0),
                1_750_000_002,
            )
            .unwrap();
        storage
            .record_pokeafk_market_price(
                "lid-c",
                "Alakazam",
                false,
                "pokedollar",
                300_000,
                Some(90),
                Some(120.0),
                1_750_000_003,
            )
            .unwrap();
        let (samples, avg, min, median) = storage
            .lookup_pokeafk_market_price_stats("Alakazam", false, "pokedollar")
            .unwrap()
            .expect("market stats");
        assert_eq!(samples, 3);
        assert_eq!(avg, 200_000);
        assert_eq!(min, 100_000);
        assert_eq!(median, 200_000);

        // Alert prefs roundtrip
        let raw_prefs = r#"{"enabled":true,"min_potions":150,"min_pokeballs":80,"max_faint_streak":4,"boost_ending_mins":10}"#;
        storage.save_pokeafk_alert_prefs_json(raw_prefs).unwrap();
        assert_eq!(
            storage.load_pokeafk_alert_prefs_json().unwrap().as_deref(),
            Some(raw_prefs)
        );
    }

    #[test]
    fn deleting_an_account_removes_its_pokeafk_data() {
        let mut storage = HubStorage::open_in_memory().unwrap();
        let url = crate::url_policy::validate_game_url("https://pokeafk.io/").unwrap();
        let mut ids = Vec::new();
        for name in ["A", "B"] {
            let (_, acc) = storage
                .create_account_session(&url, None, Some(name))
                .unwrap();
            storage
                .upsert_pokeafk_trainer_state(&TrainerState::empty(acc.id, 1))
                .unwrap();
            storage
                .upsert_pokeafk_bag_state(&AccountBagState::empty(acc.id, 1))
                .unwrap();
            ids.push(acc.id);
        }
        storage.delete_account(ids[0]).unwrap();
        let left: Vec<Uuid> = storage
            .list_pokeafk_trainer_states()
            .unwrap()
            .iter()
            .map(|t| t.account_id)
            .collect();
        assert_eq!(left, [ids[1]]);
        assert_eq!(storage.list_pokeafk_bag_states().unwrap().len(), 1);
    }

    #[test]
    fn the_same_listing_counts_once_in_price_stats() {
        let mut storage = HubStorage::open_in_memory().unwrap();
        for t in 0..10 {
            storage
                .record_pokeafk_market_price(
                    "x",
                    "Snorlax",
                    false,
                    "pokedollars",
                    100,
                    None,
                    None,
                    t,
                )
                .unwrap();
        }
        for (id, price) in [("a", 900), ("b", 1_000)] {
            storage
                .record_pokeafk_market_price(
                    id,
                    "Snorlax",
                    false,
                    "pokedollars",
                    price,
                    None,
                    None,
                    20,
                )
                .unwrap();
        }
        let (samples, _, min, median) = storage
            .lookup_pokeafk_market_price_stats("Snorlax", false, "pokedollars")
            .unwrap()
            .unwrap();
        assert_eq!((samples, min, median), (3, 100, 900));
    }
}
