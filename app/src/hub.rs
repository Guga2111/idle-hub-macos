use std::collections::HashMap;
use std::path::Path;

use uuid::Uuid;

use crate::catalog::{CatalogFetch, CatalogFreshness, CatalogRefresh, CatalogSnapshot};
use crate::hub_client::HubApiError;
use crate::layout::{
    clamp_live_panel_preference, select_grid_account_ids, select_shortcut_account_ids,
    LIVE_PANEL_DEFAULT_WIDTH,
};
use crate::model::{
    AccountProfile, GameGroup, GameGroupView, HubError, NewSessionEvent, NewTabPrefill,
    SessionEvent, SidebarMode, SidebarState, ViewMode, MAX_CONCURRENT_SESSIONS_PER_GAME,
};
use crate::settings::AppSettings;
use crate::storage::HubStorage;
use crate::url_policy::validate_game_url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectOutcome {
    Focused(AccountProfile),
    Activated(AccountProfile),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseSessionOutcome {
    pub closed_account: AccountProfile,
    pub next_selected: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteAccountOutcome {
    pub deleted_account: AccountProfile,
    pub next_selected: Option<Uuid>,
}

pub struct HubManager {
    storage: HubStorage,
    selected_account_id: Option<Uuid>,
    /// Grupo atual da barra lateral: acompanha a conta selecionada e pode ser
    /// escolhido pelo cabeçalho, mesmo sem sessão ativa.
    current_group_id: Option<Uuid>,
    /// Última conta selecionada em cada grupo, para voltar a ela ao escolher o grupo.
    last_selected_by_group: HashMap<Uuid, Uuid>,
    view_mode: ViewMode,
    sidebar: SidebarState,
    web_panel_data_store_uuid: Uuid,
    /// Largura preferida do painel lateral (divisória), já dentro dos limites.
    live_panel_width: f64,
    /// Preferências globais persistidas em `app_state`.
    settings: AppSettings,
}

impl HubManager {
    pub fn open(db_path: &Path) -> Result<Self, HubError> {
        let storage = HubStorage::open(db_path)?;
        Self::from_storage(storage)
    }

    pub fn open_in_memory() -> Result<Self, HubError> {
        let storage = HubStorage::open_in_memory()?;
        Self::from_storage(storage)
    }

    fn from_storage(mut storage: HubStorage) -> Result<Self, HubError> {
        let accounts = storage.list_accounts()?;
        let stored_selected = storage.get_selected_account_id()?;
        let view_mode = storage.get_view_mode()?;
        let sidebar = storage.get_sidebar_state()?;
        let web_panel_data_store_uuid = storage.web_panel_data_store_uuid()?;
        let live_panel_width = clamp_live_panel_preference(
            storage
                .get_live_panel_width()?
                .unwrap_or(LIVE_PANEL_DEFAULT_WIDTH),
        );
        let settings = storage.load_app_settings()?;

        let resolved_selected = stored_selected
            .filter(|id| accounts.iter().any(|acc| acc.id == *id && acc.is_active))
            .or_else(|| accounts.iter().find(|acc| acc.is_active).map(|acc| acc.id));

        if resolved_selected != stored_selected {
            storage.set_selected_account_id(resolved_selected)?;
        }

        let mut hub = Self {
            storage,
            selected_account_id: None,
            current_group_id: None,
            last_selected_by_group: HashMap::new(),
            view_mode,
            sidebar,
            web_panel_data_store_uuid,
            live_panel_width,
            settings,
        };
        if let Some(account) =
            resolved_selected.and_then(|id| accounts.into_iter().find(|acc| acc.id == id))
        {
            hub.note_selected(&account);
        }
        Ok(hub)
    }

    /// Acesso direto ao SQLite subjacente para módulos por jogo (Fases 3 e 4).
    pub fn storage(&self) -> &HubStorage {
        &self.storage
    }

    /// Acesso mutável ao SQLite subjacente para módulos por jogo (Fases 3 e 4).
    pub fn storage_mut(&mut self) -> &mut HubStorage {
        &mut self.storage
    }

    /// Perfil WebKit persistente do painel lateral, separado de todos os perfis de jogo.
    pub fn web_panel_data_store_uuid(&self) -> Uuid {
        self.web_panel_data_store_uuid
    }

    /// Registra a conta selecionada; o grupo atual passa a ser o dela.
    fn note_selected(&mut self, account: &AccountProfile) {
        self.selected_account_id = Some(account.id);
        self.current_group_id = Some(account.group_id);
        self.last_selected_by_group
            .insert(account.group_id, account.id);
    }

    /// Aplica a conta escolhida depois de encerrar ou excluir a selecionada.
    fn note_fallback(&mut self, fallback: Option<Uuid>) -> Result<(), HubError> {
        self.storage.set_selected_account_id(fallback)?;
        match fallback
            .map(|id| self.storage.find_account(id))
            .transpose()?
        {
            Some(Some(account)) => self.note_selected(&account),
            _ => self.selected_account_id = None,
        }
        Ok(())
    }

    pub fn open_new_tab(
        &mut self,
        raw_url: &str,
        game_name: Option<&str>,
        account_name: Option<&str>,
    ) -> Result<(GameGroup, AccountProfile), HubError> {
        let validated = validate_game_url(raw_url)?;
        let (group, account) =
            self.storage
                .create_account_session(&validated, game_name, account_name)?;
        self.note_selected(&account);
        Ok((group, account))
    }

    pub fn select_account(&mut self, account_id: Uuid) -> Result<SelectOutcome, HubError> {
        let account = self
            .storage
            .find_account(account_id)?
            .ok_or(HubError::AccountNotFound(account_id))?;

        if account.is_active {
            self.storage.set_selected_account_id(Some(account.id))?;
            self.note_selected(&account);
            Ok(SelectOutcome::Focused(account))
        } else {
            let activated = self.storage.set_account_active(account.id, true)?;
            self.note_selected(&activated);
            Ok(SelectOutcome::Activated(activated))
        }
    }

    /// Seleciona o grupo pelo cabeçalho. Se a conta em foco já é do grupo, ela fica;
    /// senão, foca a sessão ativa mais recente do grupo ou a primeira da lista.
    /// Sem sessão ativa, só o grupo muda. Devolve a conta focada quando ela muda.
    pub fn select_group(&mut self, group_id: Uuid) -> Result<Option<AccountProfile>, HubError> {
        if self.storage.find_group(group_id)?.is_none() {
            return Err(HubError::GroupNotFound(group_id));
        }
        self.current_group_id = Some(group_id);

        let active: Vec<AccountProfile> = self
            .active_accounts()?
            .into_iter()
            .filter(|acc| acc.group_id == group_id)
            .collect();
        if self
            .selected_account_id
            .is_some_and(|id| active.iter().any(|acc| acc.id == id))
        {
            return Ok(None);
        }
        let remembered = self.last_selected_by_group.get(&group_id).copied();
        let Some(target) = remembered
            .and_then(|id| active.iter().find(|acc| acc.id == id))
            .or_else(|| active.first())
            .map(|acc| acc.id)
        else {
            return Ok(None);
        };
        match self.select_account(target)? {
            SelectOutcome::Focused(acc) | SelectOutcome::Activated(acc) => Ok(Some(acc)),
        }
    }

    pub fn current_group_id(&self) -> Option<Uuid> {
        self.current_group_id
    }

    /// Destinos de `⌘1`–`⌘4` no grupo atual, na ordem da barra lateral.
    pub fn shortcut_account_ids(&self) -> Result<Vec<Uuid>, HubError> {
        let active = self.active_accounts()?;
        Ok(select_shortcut_account_ids(&active, self.current_group_id))
    }

    /// Largura preferida do painel lateral: a última escolhida na divisória, ou o padrão.
    pub fn live_panel_width(&self) -> f64 {
        self.live_panel_width
    }

    /// Guarda a largura escolhida na divisória, limitada a [`LIVE_PANEL_MIN_WIDTH`,
    /// `LIVE_PANEL_MAX_WIDTH`]; devolve o valor guardado.
    pub fn set_live_panel_width(&mut self, width: f64) -> Result<f64, HubError> {
        let width = clamp_live_panel_preference(width);
        if self.live_panel_width != width {
            self.storage.set_live_panel_width(width)?;
            self.live_panel_width = width;
        }
        Ok(self.live_panel_width)
    }

    pub fn sidebar_state(&self) -> SidebarState {
        self.sidebar
    }

    pub fn set_sidebar_state(&mut self, state: SidebarState) -> Result<SidebarState, HubError> {
        if self.sidebar != state {
            self.storage.set_sidebar_state(state)?;
            self.sidebar = state;
        }
        Ok(self.sidebar)
    }

    pub fn set_sidebar_mode(&mut self, mode: SidebarMode) -> Result<SidebarState, HubError> {
        self.set_sidebar_state(self.sidebar.with_mode(mode))
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn update_settings(&mut self, settings: AppSettings) -> Result<AppSettings, HubError> {
        let sanitized = settings.sanitized();
        self.storage.save_app_settings(&sanitized)?;
        self.settings = sanitized.clone();
        Ok(sanitized)
    }

    pub fn set_account_zoom(
        &mut self,
        account_id: Uuid,
        zoom_percent: u16,
    ) -> Result<AccountProfile, HubError> {
        self.storage.set_account_zoom(account_id, zoom_percent)
    }

    pub fn set_account_muted(
        &mut self,
        account_id: Uuid,
        is_muted: bool,
    ) -> Result<AccountProfile, HubError> {
        self.storage.set_account_muted(account_id, is_muted)
    }

    pub fn clear_account_session_metadata(
        &mut self,
        account_id: Uuid,
    ) -> Result<AccountProfile, HubError> {
        self.storage.clear_account_session_metadata(account_id)
    }

    pub fn set_account_customization(
        &mut self,
        account_id: Uuid,
        custom_tag: Option<&str>,
        accent_color_idx: Option<u8>,
    ) -> Result<AccountProfile, HubError> {
        self.storage
            .set_account_customization(account_id, custom_tag, accent_color_idx)
    }

    pub fn mark_account_voted(
        &mut self,
        account_id: Uuid,
        voted_at: i64,
    ) -> Result<AccountProfile, HubError> {
        self.storage.mark_account_voted(account_id, voted_at)
    }

    pub fn rename_group(&mut self, group_id: Uuid, new_name: &str) -> Result<GameGroup, HubError> {
        self.storage.rename_group(group_id, new_name)
    }

    pub fn set_group_muted(
        &mut self,
        group_id: Uuid,
        muted: bool,
    ) -> Result<Vec<AccountProfile>, HubError> {
        self.storage.set_group_muted(group_id, muted)
    }

    pub fn move_group_order(&mut self, group_id: Uuid, delta: i32) -> Result<bool, HubError> {
        self.storage.move_group_order(group_id, delta)
    }

    pub fn move_account_order(&mut self, account_id: Uuid, delta: i32) -> Result<bool, HubError> {
        self.storage.move_account_order(account_id, delta)
    }

    pub fn accounts_in_group(&self, group_id: Uuid) -> Result<Vec<AccountProfile>, HubError> {
        Ok(self
            .storage
            .list_accounts()?
            .into_iter()
            .filter(|acc| acc.group_id == group_id)
            .collect())
    }

    /// Ativa contas fechadas do grupo até `MAX_CONCURRENT_SESSIONS_PER_GAME` e devolve
    /// todas as contas ativas do grupo (na ordem da barra lateral).
    pub fn activate_group_accounts_up_to_limit(
        &mut self,
        group_id: Uuid,
    ) -> Result<Vec<AccountProfile>, HubError> {
        let group_accounts = self.accounts_in_group(group_id)?;
        let mut active_count = group_accounts.iter().filter(|acc| acc.is_active).count();
        for acc in &group_accounts {
            if active_count >= MAX_CONCURRENT_SESSIONS_PER_GAME {
                break;
            }
            if !acc.is_active {
                self.storage.set_account_active(acc.id, true)?;
                active_count += 1;
            }
        }
        let updated: Vec<AccountProfile> = self
            .accounts_in_group(group_id)?
            .into_iter()
            .filter(|acc| acc.is_active)
            .collect();
        if self.selected_account_id.is_none() {
            if let Some(first) = updated.first() {
                self.note_selected(first);
            }
        }
        Ok(updated)
    }

    pub fn close_session(&mut self, account_id: Uuid) -> Result<CloseSessionOutcome, HubError> {
        let closed = self.storage.set_account_active(account_id, false)?;
        let next_selected = if self.selected_account_id == Some(account_id) {
            let fallback = self.pick_fallback_active(closed.group_id, Some(account_id))?;
            self.note_fallback(fallback)?;
            fallback
        } else {
            self.selected_account_id
        };

        Ok(CloseSessionOutcome {
            closed_account: closed,
            next_selected,
        })
    }

    pub fn delete_account(&mut self, account_id: Uuid) -> Result<DeleteAccountOutcome, HubError> {
        let deleted = self.storage.delete_account(account_id)?;
        if self.last_selected_by_group.get(&deleted.group_id) == Some(&account_id) {
            self.last_selected_by_group.remove(&deleted.group_id);
        }
        let next_selected = if self.selected_account_id == Some(account_id) {
            let fallback = self.pick_fallback_active(deleted.group_id, Some(account_id))?;
            self.note_fallback(fallback)?;
            fallback
        } else {
            self.selected_account_id
        };
        // O grupo some com a última conta: o atual volta a ser o da conta em foco.
        if let Some(group_id) = self.current_group_id {
            if self.storage.find_group(group_id)?.is_none() {
                self.current_group_id = match self.selected_account_id {
                    Some(id) => self.storage.find_account(id)?.map(|acc| acc.group_id),
                    None => None,
                };
            }
        }

        Ok(DeleteAccountOutcome {
            deleted_account: deleted,
            next_selected,
        })
    }

    pub fn sidebar_groups(&self) -> Result<Vec<GameGroupView>, HubError> {
        let groups = self.storage.list_groups()?;
        let accounts = self.storage.list_accounts()?;

        let mut grouped: HashMap<Uuid, Vec<AccountProfile>> = HashMap::new();
        for account in accounts {
            grouped.entry(account.group_id).or_default().push(account);
        }

        let mut views = Vec::with_capacity(groups.len());
        for group in groups {
            let group_accounts = grouped.remove(&group.id).unwrap_or_default();
            let active_count = group_accounts.iter().filter(|acc| acc.is_active).count();
            views.push(GameGroupView {
                group,
                accounts: group_accounts,
                active_count,
                max_concurrent_sessions: MAX_CONCURRENT_SESSIONS_PER_GAME,
            });
        }

        Ok(views)
    }

    pub fn active_accounts(&self) -> Result<Vec<AccountProfile>, HubError> {
        Ok(self
            .storage
            .list_accounts()?
            .into_iter()
            .filter(|acc| acc.is_active)
            .collect())
    }

    pub fn active_session_count(&self) -> Result<usize, HubError> {
        Ok(self.active_accounts()?.len())
    }

    pub fn find_account(&self, account_id: Uuid) -> Result<Option<AccountProfile>, HubError> {
        self.storage.find_account(account_id)
    }

    pub fn find_group(&self, group_id: Uuid) -> Result<Option<GameGroup>, HubError> {
        self.storage.find_group(group_id)
    }

    pub fn group_name_for_account(&self, account_id: Uuid) -> Result<String, HubError> {
        let Some(account) = self.storage.find_account(account_id)? else {
            return Err(HubError::AccountNotFound(account_id));
        };
        Ok(self
            .storage
            .find_group(account.group_id)?
            .map(|g| g.name)
            .unwrap_or_else(|| "Jogo".to_string()))
    }

    pub fn record_session_event(&self, event: &NewSessionEvent) -> Result<SessionEvent, HubError> {
        self.storage.record_session_event(event)
    }

    pub fn list_session_events(
        &self,
        account_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<SessionEvent>, HubError> {
        self.storage.list_session_events(account_id, limit)
    }

    pub fn group_prefill(&self, group_id: Uuid) -> Result<Option<NewTabPrefill>, HubError> {
        let Some(group) = self.storage.find_group(group_id)? else {
            return Ok(None);
        };
        let accounts = self.storage.list_accounts()?;
        let url = accounts
            .into_iter()
            .find(|acc| acc.group_id == group_id)
            .map(|acc| acc.url)
            .unwrap_or_else(|| format!("https://{}/", group.group_key));
        Ok(Some(NewTabPrefill {
            url,
            game_name: group.name,
        }))
    }

    /// Última versão do catálogo guardada localmente (consultável sem o serviço).
    pub fn catalog_snapshot(&self) -> Result<Option<CatalogSnapshot>, HubError> {
        self.storage.load_catalog_snapshot()
    }

    /// `ETag` para revalidar a cópia local (`If-None-Match`), se houver cópia.
    pub fn catalog_if_none_match(&self) -> Result<Option<String>, HubError> {
        Ok(self.catalog_snapshot()?.and_then(|snapshot| snapshot.etag))
    }

    /// Aplica o resultado de uma consulta ao serviço: guarda a versão nova,
    /// registra a revalidação (`304`) ou, se o serviço falhou, mantém a última
    /// lista armazenada e informa que ela pode estar desatualizada.
    pub fn apply_catalog_fetch(
        &mut self,
        result: Result<CatalogFetch, HubApiError>,
        now: i64,
    ) -> Result<CatalogRefresh, HubError> {
        let freshness = match result {
            Ok(CatalogFetch::Updated { catalog, etag }) => {
                self.storage
                    .save_catalog_snapshot(&catalog, etag.as_deref(), now)?;
                CatalogFreshness::Current
            }
            Ok(CatalogFetch::NotModified) if self.catalog_snapshot()?.is_some() => {
                self.storage.touch_catalog_snapshot(now)?;
                CatalogFreshness::Current
            }
            Ok(CatalogFetch::NotModified) => CatalogFreshness::Unavailable {
                reason: "o serviço respondeu 304 sem cópia local do catálogo".to_string(),
            },
            Err(err) => CatalogFreshness::Unavailable {
                reason: err.to_string(),
            },
        };
        Ok(CatalogRefresh {
            snapshot: self.catalog_snapshot()?,
            freshness,
        })
    }

    /// Sessões ativas do jogo (mesma origem) de uma URL, para a ficha do catálogo.
    pub fn active_sessions_for_url(&self, raw_url: &str) -> Result<usize, HubError> {
        let group_key = validate_game_url(raw_url)?.group_key;
        Ok(self
            .sidebar_groups()?
            .into_iter()
            .find(|view| view.group.group_key == group_key)
            .map_or(0, |view| view.active_count))
    }

    pub fn selected_account_id(&self) -> Option<Uuid> {
        self.selected_account_id
    }

    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    pub fn set_view_mode(&mut self, mode: ViewMode) -> Result<ViewMode, HubError> {
        if self.view_mode != mode {
            self.storage.set_view_mode(mode)?;
            self.view_mode = mode;
        }
        Ok(self.view_mode)
    }

    pub fn toggle_view_mode(&mut self) -> Result<ViewMode, HubError> {
        self.set_view_mode(self.view_mode.toggle())
    }

    pub fn grid_account_ids(&self) -> Result<Vec<Uuid>, HubError> {
        let active = self.active_accounts()?;
        Ok(select_grid_account_ids(&active, self.selected_account_id))
    }

    pub fn select_account_by_slot(
        &mut self,
        slot_index: usize,
    ) -> Result<Option<AccountProfile>, HubError> {
        let slots = self.shortcut_account_ids()?;
        let Some(&account_id) = slots.get(slot_index) else {
            return Ok(None);
        };
        match self.select_account(account_id)? {
            SelectOutcome::Focused(acc) | SelectOutcome::Activated(acc) => Ok(Some(acc)),
        }
    }

    pub fn select_adjacent_account(
        &mut self,
        forward: bool,
    ) -> Result<Option<AccountProfile>, HubError> {
        let active = self.active_accounts()?;
        if active.is_empty() {
            return Ok(None);
        }
        let target_index = match self
            .selected_account_id
            .and_then(|sel_id| active.iter().position(|acc| acc.id == sel_id))
        {
            Some(idx) => {
                if forward {
                    (idx + 1) % active.len()
                } else {
                    (idx + active.len() - 1) % active.len()
                }
            }
            None => 0,
        };
        let target_id = active[target_index].id;
        match self.select_account(target_id)? {
            SelectOutcome::Focused(acc) | SelectOutcome::Activated(acc) => Ok(Some(acc)),
        }
    }

    fn pick_fallback_active(
        &self,
        preferred_group_id: Uuid,
        exclude_account_id: Option<Uuid>,
    ) -> Result<Option<Uuid>, HubError> {
        let accounts = self.storage.list_accounts()?;
        if let Some(same_group) = accounts.iter().find(|acc| {
            acc.is_active
                && acc.group_id == preferred_group_id
                && Some(acc.id) != exclude_account_id
        }) {
            return Ok(Some(same_group.id));
        }
        Ok(accounts
            .iter()
            .find(|acc| acc.is_active && Some(acc.id) != exclude_account_id)
            .map(|acc| acc.id))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;

    use super::*;
    use crate::url_policy::UrlValidationError;

    fn temp_db_path(label: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "idle-hub-mgr-test-{label}-{}",
            Uuid::new_v4().simple()
        ));
        let db = dir.join("idle-hub.sqlite3");
        (dir, db)
    }

    #[test]
    fn rejects_non_https_urls_without_mutating_state() {
        let mut hub = HubManager::open_in_memory().unwrap();

        let err = hub
            .open_new_tab("http://pmotschmann.github.io/Evolve/", Some("Evolve"), None)
            .unwrap_err();
        assert_eq!(err, HubError::InvalidUrl(UrlValidationError::InsecureHttp));
        assert!(err.to_string().contains("https://"));

        let err2 = hub
            .open_new_tab("file:///etc/hosts", None, None)
            .unwrap_err();
        assert!(matches!(
            err2,
            HubError::InvalidUrl(UrlValidationError::UnsupportedScheme(_))
        ));

        assert!(hub.sidebar_groups().unwrap().is_empty());
        assert_eq!(hub.selected_account_id(), None);
    }

    #[test]
    fn groups_tabs_by_game_origin_and_assigns_distinct_profile_uuids() {
        let mut hub = HubManager::open_in_memory().unwrap();

        let (g1, a1) = hub
            .open_new_tab(
                "https://pmotschmann.github.io/Evolve/",
                Some("Evolve Idle"),
                Some("Conta Principal"),
            )
            .unwrap();
        let (g2, a2) = hub
            .open_new_tab(
                "https://www.pmotschmann.github.io/Evolve/?tab=2",
                Some("Nome Ignorado Pois Grupo Existe"),
                Some("Farm 2"),
            )
            .unwrap();
        let (g3, a3) = hub
            .open_new_tab(
                "https://trimps.github.io/",
                Some("Trimps"),
                Some("Trimps 1"),
            )
            .unwrap();

        assert_eq!(g1.id, g2.id);
        assert_eq!(g1.name, "Evolve Idle");
        assert_ne!(g1.id, g3.id);
        assert_ne!(a1.data_store_uuid, a2.data_store_uuid);
        assert_ne!(a1.data_store_uuid, a3.data_store_uuid);
        assert_ne!(a2.data_store_uuid, a3.data_store_uuid);

        let sidebar = hub.sidebar_groups().unwrap();
        assert_eq!(sidebar.len(), 2);
        assert_eq!(sidebar[0].group.name, "Evolve Idle");
        assert_eq!(sidebar[0].active_count, 2);
        assert_eq!(sidebar[0].accounts.len(), 2);
        assert_eq!(sidebar[0].accounts[0].account_name, "Conta Principal");
        assert_eq!(sidebar[0].accounts[1].account_name, "Farm 2");

        assert_eq!(sidebar[1].group.name, "Trimps");
        assert_eq!(sidebar[1].active_count, 1);
        assert_eq!(sidebar[1].accounts[0].account_name, "Trimps 1");
    }

    #[test]
    fn blocks_fifth_simultaneous_session_in_same_game_and_allows_after_closing_one() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let game_url = "https://pmotschmann.github.io/Evolve/";

        let mut accounts = Vec::new();
        for idx in 1..=4 {
            let (_, acc) = hub
                .open_new_tab(game_url, Some("Evolve Idle"), Some(&format!("Conta {idx}")))
                .unwrap();
            accounts.push(acc);
        }

        let uuids: HashSet<Uuid> = accounts.iter().map(|a| a.data_store_uuid).collect();
        assert_eq!(uuids.len(), 4);

        // 5a sessão simultânea no mesmo jogo deve ser bloqueada com orientação clara.
        let fifth_err = hub
            .open_new_tab(game_url, Some("Evolve Idle"), Some("Conta 5"))
            .unwrap_err();
        match &fifth_err {
            HubError::GameSessionLimitReached {
                group_name,
                active_count,
                limit,
                ..
            } => {
                assert_eq!(group_name, "Evolve Idle");
                assert_eq!(*active_count, 4);
                assert_eq!(*limit, 4);
            }
            other => panic!("esperado GameSessionLimitReached, obtido {other:?}"),
        }
        assert!(fifth_err.to_string().contains("Encerre uma sessão"));

        // Encerrar a Conta 1 mantém o perfil salvo (inativo) e libera vaga para abrir a Conta 5.
        let close_out = hub.close_session(accounts[0].id).unwrap();
        assert!(!close_out.closed_account.is_active);
        assert_eq!(
            close_out.closed_account.data_store_uuid,
            accounts[0].data_store_uuid
        );

        let (_, acc5) = hub
            .open_new_tab(game_url, Some("Evolve Idle"), Some("Conta 5"))
            .unwrap();
        assert_ne!(acc5.data_store_uuid, accounts[0].data_store_uuid);

        // Com Contas 2, 3, 4 e 5 ativas (4/4), tentar reativar a Conta 1 salva também é bloqueado.
        let reactivate_err = hub.select_account(accounts[0].id).unwrap_err();
        assert!(matches!(
            reactivate_err,
            HubError::GameSessionLimitReached {
                active_count: 4,
                limit: 4,
                ..
            }
        ));

        // Encerrar Conta 5 permite reativar Conta 1 preservando exatamente seu UUID original.
        hub.close_session(acc5.id).unwrap();
        let reopened = hub.select_account(accounts[0].id).unwrap();
        match reopened {
            SelectOutcome::Activated(acc) => {
                assert!(acc.is_active);
                assert_eq!(acc.id, accounts[0].id);
                assert_eq!(acc.data_store_uuid, accounts[0].data_store_uuid);
            }
            other => panic!("esperado SelectOutcome::Activated, obtido {other:?}"),
        }
    }

    #[test]
    fn enforces_session_limit_independently_per_game() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let game_a = "https://pmotschmann.github.io/Evolve/";
        let game_b = "https://trimps.github.io/";

        let mut game_a_accounts = Vec::new();
        for idx in 1..=4 {
            let (_, acc) = hub
                .open_new_tab(game_a, Some("Jogo A"), Some(&format!("A-{idx}")))
                .unwrap();
            game_a_accounts.push(acc);
        }

        // Jogo A atingiu 4/4.
        assert!(matches!(
            hub.open_new_tab(game_a, Some("Jogo A"), Some("A-5")),
            Err(HubError::GameSessionLimitReached { .. })
        ));

        // Jogo B continua completamente livre para abrir até 4 sessões simultâneas.
        let mut game_b_accounts = Vec::new();
        for idx in 1..=4 {
            let (_, acc) = hub
                .open_new_tab(game_b, Some("Jogo B"), Some(&format!("B-{idx}")))
                .unwrap();
            game_b_accounts.push(acc);
        }

        // 5a sessão no Jogo B é bloqueada.
        assert!(matches!(
            hub.open_new_tab(game_b, Some("Jogo B"), Some("B-5")),
            Err(HubError::GameSessionLimitReached { .. })
        ));

        // Encerrar uma sessão no Jogo B NÃO libera vaga no Jogo A.
        hub.close_session(game_b_accounts[0].id).unwrap();
        assert!(matches!(
            hub.open_new_tab(game_a, Some("Jogo A"), Some("A-5")),
            Err(HubError::GameSessionLimitReached { .. })
        ));

        // Mas libera vaga no próprio Jogo B.
        hub.open_new_tab(game_b, Some("Jogo B"), Some("B-5"))
            .unwrap();

        let sidebar = hub.sidebar_groups().unwrap();
        assert_eq!(sidebar.len(), 2);
        assert_eq!(sidebar[0].active_count, 4);
        assert_eq!(sidebar[1].active_count, 4);
        assert_eq!(hub.active_session_count().unwrap(), 8);
    }

    #[test]
    fn restores_groups_accounts_uuids_and_selection_after_app_reopen() {
        let (dir, db_path) = temp_db_path("reopen");

        let (expected_groups, expected_active_uuids, expected_selected) = {
            let mut hub = HubManager::open(&db_path).unwrap();
            let (_, a1) = hub
                .open_new_tab(
                    "https://pmotschmann.github.io/Evolve/",
                    Some("Evolve Idle"),
                    Some("Conta 1"),
                )
                .unwrap();
            let (_, a2) = hub
                .open_new_tab(
                    "https://pmotschmann.github.io/Evolve/",
                    Some("Evolve Idle"),
                    Some("Conta 2"),
                )
                .unwrap();
            let (_, b1) = hub
                .open_new_tab(
                    "https://trimps.github.io/",
                    Some("Trimps"),
                    Some("Trimps 1"),
                )
                .unwrap();

            // Deixa a2 inativa e seleciona a1 explicitamente.
            hub.close_session(a2.id).unwrap();
            hub.select_account(a1.id).unwrap();

            let groups = hub.sidebar_groups().unwrap();
            let active_uuids = vec![a1.data_store_uuid, b1.data_store_uuid];
            (groups, active_uuids, Some(a1.id))
        };

        let reopened = HubManager::open(&db_path).unwrap();
        assert_eq!(reopened.selected_account_id(), expected_selected);
        assert_eq!(reopened.sidebar_groups().unwrap(), expected_groups);

        let restored_active_uuids: Vec<Uuid> = reopened
            .active_accounts()
            .unwrap()
            .into_iter()
            .map(|a| a.data_store_uuid)
            .collect();
        assert_eq!(restored_active_uuids, expected_active_uuids);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generates_non_colliding_default_account_names_and_frees_slot_on_delete() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let url = "https://trimps.github.io/";

        let (group, a1) = hub.open_new_tab(url, None, None).unwrap();
        let (_, a2) = hub.open_new_tab(url, None, None).unwrap();
        let (_, a3) = hub.open_new_tab(url, None, None).unwrap();
        let (_, a4) = hub.open_new_tab(url, None, None).unwrap();

        assert_eq!(group.name, "trimps.github.io");
        assert_eq!(a1.account_name, "Conta 1");
        assert_eq!(a2.account_name, "Conta 2");
        assert_eq!(a3.account_name, "Conta 3");
        assert_eq!(a4.account_name, "Conta 4");

        let prefill = hub.group_prefill(group.id).unwrap().unwrap();
        assert_eq!(prefill.game_name, group.name);
        assert_eq!(prefill.url, "https://trimps.github.io/");

        // Remover Conta 2 libera vaga e próximo nome padrão reutiliza "Conta 2" sem colisão.
        hub.delete_account(a2.id).unwrap();
        let (_, replacement) = hub.open_new_tab(url, None, None).unwrap();
        assert_eq!(replacement.account_name, "Conta 2");
        assert_ne!(replacement.data_store_uuid, a2.data_store_uuid);

        // Remover todas as contas limpa o grupo e zera seleção.
        for id in [a1.id, a3.id, a4.id, replacement.id] {
            hub.delete_account(id).unwrap();
        }
        assert!(hub.sidebar_groups().unwrap().is_empty());
        assert_eq!(hub.selected_account_id(), None);
        assert_eq!(hub.active_session_count().unwrap(), 0);
    }

    #[test]
    fn preserves_deterministic_group_and_account_order_under_same_second_inserts() {
        for iteration in 0..20 {
            let (dir, db_path) = temp_db_path(&format!("det-order-{iteration}"));
            let expected_uuids = {
                let mut hub = HubManager::open(&db_path).unwrap();
                let (_, z1) = hub
                    .open_new_tab("https://zeta.example.com/", Some("Zeta"), Some("Z1"))
                    .unwrap();
                let (_, a1) = hub
                    .open_new_tab("https://alpha.example.com/", Some("Alpha"), Some("A1"))
                    .unwrap();
                let (_, z2) = hub
                    .open_new_tab("https://zeta.example.com/", Some("Zeta"), Some("Z2"))
                    .unwrap();
                vec![z1.data_store_uuid, z2.data_store_uuid, a1.data_store_uuid]
            };

            let reopened = HubManager::open(&db_path).unwrap();
            let group_names: Vec<String> = reopened
                .sidebar_groups()
                .unwrap()
                .into_iter()
                .map(|g| g.group.name)
                .collect();
            assert_eq!(group_names, vec!["Zeta", "Alpha"]);

            let restored_uuids: Vec<Uuid> = reopened
                .active_accounts()
                .unwrap()
                .into_iter()
                .map(|a| a.data_store_uuid)
                .collect();
            assert_eq!(restored_uuids, expected_uuids);

            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn toggles_focus_and_grid_preserving_sessions_uuids_and_persisting_view_mode() {
        let (dir, db_path) = temp_db_path("view-mode");

        let (ids, uuids) = {
            let mut hub = HubManager::open(&db_path).unwrap();
            assert_eq!(hub.view_mode(), ViewMode::Focus);

            let mut ids = Vec::new();
            let mut uuids = Vec::new();
            for idx in 1..=4 {
                let (_, acc) = hub
                    .open_new_tab(
                        "https://pmotschmann.github.io/Evolve/",
                        Some("Evolve Idle"),
                        Some(&format!("Conta {idx}")),
                    )
                    .unwrap();
                ids.push(acc.id);
                uuids.push(acc.data_store_uuid);
            }

            assert_eq!(hub.toggle_view_mode().unwrap(), ViewMode::Grid);
            assert_eq!(hub.grid_account_ids().unwrap(), ids);

            let active_after_grid: Vec<Uuid> = hub
                .active_accounts()
                .unwrap()
                .into_iter()
                .map(|a| a.data_store_uuid)
                .collect();
            assert_eq!(active_after_grid, uuids);

            (ids, uuids)
        };

        // Reabrir o hub restaura o modo grade e todas as sessões/UUIDs intactos.
        let mut reopened = HubManager::open(&db_path).unwrap();
        assert_eq!(reopened.view_mode(), ViewMode::Grid);
        assert_eq!(reopened.grid_account_ids().unwrap(), ids);
        let restored_uuids: Vec<Uuid> = reopened
            .active_accounts()
            .unwrap()
            .into_iter()
            .map(|a| a.data_store_uuid)
            .collect();
        assert_eq!(restored_uuids, uuids);

        // Alternar de volta para foco preserva todas as sessões e persiste.
        assert_eq!(reopened.toggle_view_mode().unwrap(), ViewMode::Focus);
        assert_eq!(reopened.active_session_count().unwrap(), 4);
        drop(reopened);

        let reopened_focus = HubManager::open(&db_path).unwrap();
        assert_eq!(reopened_focus.view_mode(), ViewMode::Focus);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keyboard_account_navigation_supports_slots_and_adjacent_wrapping() {
        let mut hub = HubManager::open_in_memory().unwrap();

        let mut a_ids = Vec::new();
        for idx in 1..=4 {
            let (_, acc) = hub
                .open_new_tab(
                    "https://pmotschmann.github.io/Evolve/",
                    Some("Evolve Idle"),
                    Some(&format!("Evolve {idx}")),
                )
                .unwrap();
            a_ids.push(acc.id);
        }

        let mut b_ids = Vec::new();
        for idx in 1..=2 {
            let (_, acc) = hub
                .open_new_tab(
                    "https://trimps.github.io/",
                    Some("Trimps"),
                    Some(&format!("Trimps {idx}")),
                )
                .unwrap();
            b_ids.push(acc.id);
        }

        // Seleciona Evolve 1: slots ⌘1..⌘4 correspondem às 4 contas de Evolve Idle.
        hub.select_account(a_ids[0]).unwrap();
        assert_eq!(hub.select_account_by_slot(2).unwrap().unwrap().id, a_ids[2]);
        assert_eq!(hub.select_account_by_slot(3).unwrap().unwrap().id, a_ids[3]);
        assert!(hub.select_account_by_slot(4).unwrap().is_none());

        // ⌘] avança de Evolve 4 para Trimps 1, depois Trimps 2, depois dá a volta para Evolve 1.
        assert_eq!(
            hub.select_adjacent_account(true).unwrap().unwrap().id,
            b_ids[0]
        );
        assert_eq!(hub.grid_account_ids().unwrap(), b_ids);
        assert_eq!(hub.select_account_by_slot(1).unwrap().unwrap().id, b_ids[1]);
        assert_eq!(
            hub.select_adjacent_account(true).unwrap().unwrap().id,
            a_ids[0]
        );

        // ⌘[ volta de Evolve 1 para Trimps 2.
        assert_eq!(
            hub.select_adjacent_account(false).unwrap().unwrap().id,
            b_ids[1]
        );
    }

    fn open_accounts(hub: &mut HubManager, url: &str, game: &str, count: usize) -> Vec<Uuid> {
        (1..=count)
            .map(|idx| {
                hub.open_new_tab(url, Some(game), Some(&format!("{game} {idx}")))
                    .unwrap()
                    .1
                    .id
            })
            .collect()
    }

    #[test]
    fn selecting_group_focuses_its_latest_or_first_session_and_scopes_shortcuts() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let evolve = open_accounts(
            &mut hub,
            "https://pmotschmann.github.io/Evolve/",
            "Evolve",
            4,
        );
        let trimps = open_accounts(&mut hub, "https://trimps.github.io/", "Trimps", 2);
        let groups = hub.sidebar_groups().unwrap();
        let (group_a, group_b) = (groups[0].group.id, groups[1].group.id);

        // A última conta aberta (Trimps 2) define o grupo atual.
        assert_eq!(hub.current_group_id(), Some(group_b));
        assert_eq!(hub.shortcut_account_ids().unwrap(), trimps);

        // Evolve ainda não teve seleção: o cabeçalho foca a primeira sessão ativa.
        hub.select_account(evolve[2]).unwrap();
        hub.select_account(trimps[0]).unwrap();
        let focused = hub.select_group(group_a).unwrap().unwrap();
        assert_eq!(
            focused.id, evolve[2],
            "volta à sessão mais recente do grupo"
        );
        assert_eq!(hub.selected_account_id(), Some(evolve[2]));
        assert_eq!(hub.current_group_id(), Some(group_a));
        assert_eq!(hub.shortcut_account_ids().unwrap(), evolve);

        // Clicar no grupo da conta em foco não troca a conta.
        assert!(hub.select_group(group_a).unwrap().is_none());
        assert_eq!(hub.selected_account_id(), Some(evolve[2]));

        // Voltar a Trimps restaura Trimps 1, e ⌘1–⌘4 não alcançam Evolve.
        assert_eq!(hub.select_group(group_b).unwrap().unwrap().id, trimps[0]);
        assert_eq!(
            hub.select_account_by_slot(1).unwrap().unwrap().id,
            trimps[1]
        );
        assert!(hub.select_account_by_slot(2).unwrap().is_none());
        assert!(hub.select_account_by_slot(3).unwrap().is_none());
        assert_eq!(hub.selected_account_id(), Some(trimps[1]));

        // Sessão lembrada encerrada: cai na primeira ativa do grupo.
        hub.close_session(evolve[2]).unwrap();
        assert_eq!(hub.select_group(group_a).unwrap().unwrap().id, evolve[0]);

        let unknown = Uuid::new_v4();
        assert_eq!(
            hub.select_group(unknown).unwrap_err(),
            HubError::GroupNotFound(unknown)
        );
        assert_eq!(hub.current_group_id(), Some(group_a));
    }

    #[test]
    fn group_without_sessions_is_selectable_and_leaves_shortcuts_empty() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let evolve = open_accounts(
            &mut hub,
            "https://pmotschmann.github.io/Evolve/",
            "Evolve",
            1,
        );
        let trimps = open_accounts(&mut hub, "https://trimps.github.io/", "Trimps", 1);
        let group_a = hub.sidebar_groups().unwrap()[0].group.id;
        hub.close_session(evolve[0]).unwrap();
        assert_eq!(hub.selected_account_id(), Some(trimps[0]));

        assert!(hub.select_group(group_a).unwrap().is_none());
        assert_eq!(hub.current_group_id(), Some(group_a));
        assert_eq!(hub.selected_account_id(), Some(trimps[0]));
        assert!(hub.shortcut_account_ids().unwrap().is_empty());
        assert!(hub.select_account_by_slot(0).unwrap().is_none());
        assert_eq!(hub.selected_account_id(), Some(trimps[0]));

        // Reabrir uma conta do grupo volta a dar destino aos números.
        hub.select_account(evolve[0]).unwrap();
        assert_eq!(hub.shortcut_account_ids().unwrap(), evolve);

        // Excluir a última conta do grupo atual devolve o grupo à conta em foco.
        hub.select_group(group_a).unwrap();
        hub.close_session(evolve[0]).unwrap();
        hub.delete_account(evolve[0]).unwrap();
        assert_eq!(
            hub.current_group_id(),
            Some(hub.sidebar_groups().unwrap()[0].group.id)
        );
        assert_eq!(hub.shortcut_account_ids().unwrap(), trimps);
    }

    #[test]
    fn two_games_with_four_sessions_fill_grid_but_number_only_current_group() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let evolve = open_accounts(
            &mut hub,
            "https://pmotschmann.github.io/Evolve/",
            "Evolve",
            2,
        );
        let trimps = open_accounts(&mut hub, "https://trimps.github.io/", "Trimps", 2);

        hub.select_account(evolve[1]).unwrap();
        let grid = hub.grid_account_ids().unwrap();
        assert_eq!(grid, [evolve.clone(), trimps.clone()].concat());
        assert_eq!(hub.shortcut_account_ids().unwrap(), evolve);
        // A posição 3 da Grade é Trimps 1, mas ⌘3 fica sem ação no grupo Evolve.
        assert!(hub.select_account_by_slot(2).unwrap().is_none());
        assert_eq!(hub.selected_account_id(), Some(evolve[1]));
        assert_eq!(
            hub.select_account_by_slot(0).unwrap().unwrap().id,
            evolve[0]
        );
        // A Grade continua com as mesmas 4 sessões na mesma ordem.
        assert_eq!(hub.grid_account_ids().unwrap(), grid);
    }

    #[test]
    fn sidebar_state_persists_and_restores_selected_group() {
        let (dir, db_path) = temp_db_path("sidebar-state");
        let trimps = {
            let mut hub = HubManager::open(&db_path).unwrap();
            assert_eq!(hub.sidebar_state(), SidebarState::default());
            open_accounts(
                &mut hub,
                "https://pmotschmann.github.io/Evolve/",
                "Evolve",
                1,
            );
            let trimps = open_accounts(&mut hub, "https://trimps.github.io/", "Trimps", 2);
            hub.select_account(trimps[1]).unwrap();
            let compact = hub.sidebar_state().toggle_compact();
            hub.set_sidebar_state(compact).unwrap();
            hub.set_sidebar_state(compact.toggle_hidden()).unwrap();
            trimps
        };

        let mut reopened = HubManager::open(&db_path).unwrap();
        let state = reopened.sidebar_state();
        assert_eq!(state.mode, SidebarMode::Hidden);
        assert_eq!(state.last_visible, SidebarMode::Compact);
        assert_eq!(state.toggle_hidden().mode, SidebarMode::Compact);
        assert_eq!(reopened.shortcut_account_ids().unwrap(), trimps);
        assert_eq!(
            reopened.set_sidebar_mode(SidebarMode::Expanded).unwrap(),
            SidebarState::new(SidebarMode::Expanded, SidebarMode::Expanded)
        );
        drop(reopened);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_panel_width_defaults_clamps_and_persists() {
        use crate::layout::{LIVE_PANEL_MAX_WIDTH, LIVE_PANEL_MIN_WIDTH};
        let (dir, db_path) = temp_db_path("live-panel-width");
        {
            let mut hub = HubManager::open(&db_path).unwrap();
            assert_eq!(hub.live_panel_width(), LIVE_PANEL_DEFAULT_WIDTH);
            assert_eq!(hub.set_live_panel_width(1.0).unwrap(), LIVE_PANEL_MIN_WIDTH);
            assert_eq!(hub.set_live_panel_width(1e9).unwrap(), LIVE_PANEL_MAX_WIDTH);
            assert_eq!(hub.set_live_panel_width(611.6).unwrap(), 612.0);
        }
        let reopened = HubManager::open(&db_path).unwrap();
        assert_eq!(reopened.live_panel_width(), 612.0);
        drop(reopened);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_all_sessions_preserves_view_mode_preference() {
        let mut hub = HubManager::open_in_memory().unwrap();
        let (_, a1) = hub
            .open_new_tab(
                "https://pmotschmann.github.io/Evolve/",
                Some("Evolve Idle"),
                Some("Conta 1"),
            )
            .unwrap();
        hub.set_view_mode(ViewMode::Grid).unwrap();
        hub.close_session(a1.id).unwrap();

        assert_eq!(hub.selected_account_id(), None);
        assert_eq!(hub.active_session_count().unwrap(), 0);
        assert_eq!(hub.view_mode(), ViewMode::Grid);
        assert!(hub.select_adjacent_account(true).unwrap().is_none());
        assert!(hub.select_account_by_slot(0).unwrap().is_none());
    }

    mod catalog_flow {
        use std::sync::Mutex;

        use super::*;
        use crate::catalog::tests::SERVER_CATALOG_JSON;
        use crate::catalog::{Catalog, CatalogGame};
        use crate::hub_client::{
            DeviceStatusOutcome, ExchangeDeviceLinkRequest, ExchangeDeviceLinkResponse,
            HubApiClient, StartDeviceLinkRequest, StartDeviceLinkResponse,
        };

        fn catalog_game(id: &str) -> CatalogGame {
            Catalog::parse(SERVER_CATALOG_JSON)
                .unwrap()
                .games
                .into_iter()
                .find(|game| game.id == id)
                .unwrap()
        }

        /// Caminho que o app percorre em **Adicionar conta**: formulário de nova
        /// aba preenchido pela ficha e enviado sem alterações.
        fn add_account_from_catalog(
            hub: &mut HubManager,
            game: &CatalogGame,
            account_name: Option<&str>,
        ) -> Result<(GameGroup, AccountProfile), HubError> {
            let prefill = game.new_tab_prefill();
            hub.open_new_tab(&prefill.url, Some(&prefill.game_name), account_name)
        }

        #[test]
        fn adding_accounts_from_catalog_respects_the_per_game_limit() {
            let mut hub = HubManager::open_in_memory().unwrap();
            let evolve = catalog_game("evolve-idle");
            let trimps = catalog_game("trimps");

            // Uma conta aberta antes pela aba manual (outro caminho, mesma origem) conta no limite.
            let (manual_group, _) = hub
                .open_new_tab(
                    "https://pmotschmann.github.io/Evolve/?save=2",
                    Some("Evolve"),
                    Some("Manual"),
                )
                .unwrap();

            let mut from_catalog = Vec::new();
            for _ in 0..3 {
                let (group, account) = add_account_from_catalog(&mut hub, &evolve, None).unwrap();
                assert_eq!(group.id, manual_group.id);
                assert_eq!(account.url, "https://pmotschmann.github.io/Evolve/");
                from_catalog.push(account);
            }
            assert_eq!(hub.active_sessions_for_url(&evolve.url).unwrap(), 4);
            let names: Vec<&str> = from_catalog
                .iter()
                .map(|acc| acc.account_name.as_str())
                .collect();
            assert_eq!(names, ["Conta 1", "Conta 2", "Conta 3"]);

            // 5ª sessão simultânea do mesmo jogo: mesma regra e mesma mensagem da aba manual.
            let err = add_account_from_catalog(&mut hub, &evolve, Some("Extra")).unwrap_err();
            let manual_err = hub
                .open_new_tab("https://pmotschmann.github.io/Evolve/", None, Some("Extra"))
                .unwrap_err();
            assert_eq!(err, manual_err);
            assert!(matches!(
                err,
                HubError::GameSessionLimitReached {
                    active_count: 4,
                    limit: MAX_CONCURRENT_SESSIONS_PER_GAME,
                    ..
                }
            ));
            assert_eq!(
                err.to_string(),
                "Limite de 4 sessões simultâneas atingido para \"Evolve\" (4/4 ativas). Encerre uma sessão deste jogo antes de abrir outra."
            );
            assert_eq!(hub.active_accounts().unwrap().len(), 4);

            // O limite é por jogo: outro jogo do catálogo continua disponível.
            let (trimps_group, _) = add_account_from_catalog(&mut hub, &trimps, None).unwrap();
            assert_eq!(trimps_group.name, "Trimps");
            assert_eq!(hub.active_sessions_for_url(&trimps.url).unwrap(), 1);

            // Encerrar uma sessão libera a vaga para uma nova conta pelo catálogo.
            hub.close_session(from_catalog[0].id).unwrap();
            assert_eq!(hub.active_sessions_for_url(&evolve.url).unwrap(), 3);
            let (_, extra) = add_account_from_catalog(&mut hub, &evolve, Some("Extra")).unwrap();
            assert_eq!(extra.account_name, "Extra");
            assert_eq!(hub.active_sessions_for_url(&evolve.url).unwrap(), 4);
        }

        /// Serviço do hub simulado: registra o `If-None-Match` e devolve respostas roteirizadas.
        struct ScriptedCatalogService {
            replies: Mutex<Vec<Result<CatalogFetch, HubApiError>>>,
            seen_if_none_match: Mutex<Vec<Option<String>>>,
        }

        impl ScriptedCatalogService {
            fn new(replies: Vec<Result<CatalogFetch, HubApiError>>) -> Self {
                Self {
                    replies: Mutex::new(replies.into_iter().rev().collect()),
                    seen_if_none_match: Mutex::new(Vec::new()),
                }
            }
        }

        impl HubApiClient for ScriptedCatalogService {
            fn start_device_link(
                &self,
                _: &str,
                _: &StartDeviceLinkRequest,
            ) -> Result<StartDeviceLinkResponse, HubApiError> {
                unreachable!()
            }
            fn exchange_device_link(
                &self,
                _: &str,
                _: &ExchangeDeviceLinkRequest,
            ) -> Result<ExchangeDeviceLinkResponse, HubApiError> {
                unreachable!()
            }
            fn check_device_status(
                &self,
                _: &str,
                _: &str,
            ) -> Result<DeviceStatusOutcome, HubApiError> {
                unreachable!()
            }
            fn revoke_self_device(&self, _: &str, _: &str) -> Result<(), HubApiError> {
                unreachable!()
            }
            fn fetch_catalog(
                &self,
                _hub_url: &str,
                if_none_match: Option<&str>,
            ) -> Result<CatalogFetch, HubApiError> {
                self.seen_if_none_match
                    .lock()
                    .unwrap()
                    .push(if_none_match.map(str::to_string));
                self.replies
                    .lock()
                    .unwrap()
                    .pop()
                    .expect("resposta roteirizada")
            }
        }

        /// Mesma sequência do app: lê o ETag local, consulta o serviço e aplica o resultado.
        fn refresh(
            hub: &mut HubManager,
            service: &dyn HubApiClient,
            now: i64,
        ) -> crate::catalog::CatalogRefresh {
            let etag = hub.catalog_if_none_match().unwrap();
            let result = service.fetch_catalog("https://hub.example.com", etag.as_deref());
            hub.apply_catalog_fetch(result, now).unwrap()
        }

        fn unavailable() -> Result<CatalogFetch, HubApiError> {
            Err(HubApiError::Unavailable("connection refused".to_string()))
        }

        #[test]
        fn keeps_last_catalog_available_while_the_service_is_down() {
            let (dir, db) = temp_db_path("catalog");
            let catalog = Catalog::parse(SERVER_CATALOG_JSON).unwrap();

            {
                let mut hub = HubManager::open(&db).unwrap();
                let service = ScriptedCatalogService::new(vec![
                    unavailable(),
                    Ok(CatalogFetch::Updated {
                        catalog: catalog.clone(),
                        etag: Some("\"v1\"".to_string()),
                    }),
                    Ok(CatalogFetch::NotModified),
                ]);

                // Primeiro uso sem serviço: nada para exibir, com o motivo.
                let first = refresh(&mut hub, &service, 10);
                assert_eq!(first.snapshot, None);
                assert!(matches!(
                    first.freshness,
                    CatalogFreshness::Unavailable { ref reason } if reason.contains("connection refused")
                ));

                let updated = refresh(&mut hub, &service, 20);
                assert_eq!(updated.freshness, CatalogFreshness::Current);
                assert_eq!(updated.snapshot.as_ref().unwrap().catalog, catalog);

                // Revalidação com o ETag guardado: 304 mantém a lista e marca a confirmação.
                let revalidated = refresh(&mut hub, &service, 30);
                assert_eq!(revalidated.freshness, CatalogFreshness::Current);
                let snapshot = revalidated.snapshot.unwrap();
                assert_eq!((snapshot.fetched_at, snapshot.checked_at), (20, 30));

                assert_eq!(
                    *service.seen_if_none_match.lock().unwrap(),
                    vec![None, None, Some("\"v1\"".to_string())]
                );
            }

            // App reaberto com o serviço fora do ar: a última lista continua consultável.
            let mut hub = HubManager::open(&db).unwrap();
            let service = ScriptedCatalogService::new(vec![
                unavailable(),
                Err(HubApiError::Unavailable(
                    "catálogo JSON inválido: portal cativo".to_string(),
                )),
            ]);
            for now in [40, 50] {
                let offline = refresh(&mut hub, &service, now);
                assert!(matches!(
                    offline.freshness,
                    CatalogFreshness::Unavailable { .. }
                ));
                let snapshot = offline.snapshot.expect("última lista armazenada");
                assert_eq!(snapshot.catalog, catalog);
                assert_eq!(snapshot.etag.as_deref(), Some("\"v1\""));
                assert_eq!(snapshot.checked_at, 30);
            }
            assert_eq!(hub.catalog_snapshot().unwrap().unwrap().catalog, catalog);

            // A ficha também abre conta com o serviço fora do ar (a criação é local).
            let evolve = catalog_game("evolve-idle");
            add_account_from_catalog(&mut hub, &evolve, None).unwrap();

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn not_modified_without_local_copy_is_reported_as_unavailable() {
            let mut hub = HubManager::open_in_memory().unwrap();
            let refresh = hub
                .apply_catalog_fetch(Ok(CatalogFetch::NotModified), 1)
                .unwrap();
            assert_eq!(refresh.snapshot, None);
            assert!(matches!(
                refresh.freshness,
                CatalogFreshness::Unavailable { .. }
            ));
        }
    }
}
