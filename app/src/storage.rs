use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use uuid::Uuid;

use crate::model::{
    sanitize_optional_label, AccountProfile, GameGroup, HubError, ViewMode,
    MAX_CONCURRENT_SESSIONS_PER_GAME,
};
use crate::url_policy::ValidatedGameUrl;

const SELECTED_ACCOUNT_KEY: &str = "selected_account_id";
const VIEW_MODE_KEY: &str = "view_mode";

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
                    created_at INTEGER NOT NULL,
                    updated_at INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_account_profiles_group_id
                    ON account_profiles(group_id, sort_order, created_at);

                CREATE TABLE IF NOT EXISTS app_state (
                    key TEXT PRIMARY KEY NOT NULL,
                    value TEXT NOT NULL
                );
                ",
            )
            .map_err(|err| HubError::Storage(format!("falha ao inicializar esquema: {err}")))?;

        let user_version: i64 = self
            .conn
            .query_row("PRAGMA user_version;", [], |row| row.get(0))
            .map_err(|err| HubError::Storage(format!("falha ao consultar versão: {err}")))?;
        if user_version == 0 {
            self.conn
                .execute_batch("PRAGMA user_version = 1;")
                .map_err(|err| HubError::Storage(format!("falha ao gravar user_version: {err}")))?;
        }

        Ok(())
    }

    pub fn list_groups(&self) -> Result<Vec<GameGroup>, HubError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, group_key, name, created_at
                 FROM game_groups
                 ORDER BY rowid ASC",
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
                        a.is_active, a.sort_order, a.created_at, a.updated_at
                 FROM account_profiles a
                 INNER JOIN game_groups g ON g.id = a.group_id
                 ORDER BY g.rowid ASC, a.sort_order ASC, a.rowid ASC",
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
                "SELECT id, group_id, account_name, url, data_store_uuid, is_active, sort_order, created_at, updated_at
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
            tx.execute(
                "INSERT INTO game_groups (id, group_key, name, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![
                    new_group.id.to_string(),
                    &new_group.group_key,
                    &new_group.name,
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
            created_at: now,
            updated_at: now,
        };

        tx.execute(
            "INSERT INTO account_profiles (
                id, group_id, account_name, url, data_store_uuid,
                is_active, sort_order, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8)",
            params![
                account.id.to_string(),
                account.group_id.to_string(),
                &account.account_name,
                &account.url,
                account.data_store_uuid.to_string(),
                account.sort_order,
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

    pub fn delete_account(&mut self, account_id: Uuid) -> Result<AccountProfile, HubError> {
        let tx = self.conn.transaction().map_err(map_db_err)?;
        let account =
            find_account_tx(&tx, account_id)?.ok_or(HubError::AccountNotFound(account_id))?;

        tx.execute(
            "DELETE FROM account_profiles WHERE id = ?1",
            [account.id.to_string()],
        )
        .map_err(map_db_err)?;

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
}

type AccountTuple = (String, String, String, String, String, i64, i64, i64, i64);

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
        created_at,
        updated_at,
    })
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
            "SELECT id, group_id, account_name, url, data_store_uuid, is_active, sort_order, created_at, updated_at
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
        assert_eq!(tables, vec!["account_profiles", "app_state", "game_groups"]);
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
                vec!["account_profiles", "app_state", "game_groups"]
            );
            reopened.set_view_mode(ViewMode::Focus).unwrap();
        }

        let reopened_again = HubStorage::open(&db_path).unwrap();
        assert_eq!(reopened_again.get_view_mode().unwrap(), ViewMode::Focus);

        let _ = fs::remove_dir_all(&dir);
    }
}
