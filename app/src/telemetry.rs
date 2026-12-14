use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::profile::AccountProfile;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetryPayload {
    pub slot_id: String,
    pub seed_mode: bool,
    pub document_cookie: String,
    pub local_storage_account: Option<String>,
    pub local_storage_token: Option<String>,
    pub local_storage_boot_origin: Option<String>,
    pub local_storage_ticks: u64,
    pub indexed_db_account: Option<String>,
    pub indexed_db_token: Option<String>,
    pub indexed_db_boot_origin: Option<String>,
    pub indexed_db_ticks: u64,
    pub interval_ticks: u64,
    pub worker_ticks: u64,
    pub raf_ticks: u64,
    pub recent_interval_ms: f64,
    pub max_interval_ms: f64,
    pub recent_worker_ms: f64,
    pub visibility_state: String,
    pub document_hidden: bool,
    pub page_timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionTelemetry {
    pub slot_id: String,
    pub current_boot_id: String,
    pub seed_mode: bool,
    pub http_only_cookie: Option<String>,
    pub client_cookie_value: Option<String>,
    pub document_cookie: String,
    pub local_storage_account: Option<String>,
    pub local_storage_token: Option<String>,
    pub local_storage_boot_origin: Option<String>,
    pub local_storage_ticks: u64,
    pub indexed_db_account: Option<String>,
    pub indexed_db_token: Option<String>,
    pub indexed_db_boot_origin: Option<String>,
    pub indexed_db_ticks: u64,
    pub interval_ticks: u64,
    pub worker_ticks: u64,
    pub raf_ticks: u64,
    pub recent_interval_ms: f64,
    pub max_interval_ms: f64,
    pub recent_worker_ms: f64,
    pub visibility_state: String,
    pub document_hidden: bool,
    pub page_timestamp_ms: u64,
    pub beacon_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IsolationCheck {
    pub passed: bool,
    pub checked_slots: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub boot_id: String,
    pub sessions: BTreeMap<String, SessionTelemetry>,
    pub isolation: IsolationCheck,
}

#[derive(Debug)]
pub struct TelemetryStore {
    boot_id: String,
    expected_profiles: Vec<AccountProfile>,
    sessions: Mutex<BTreeMap<String, SessionTelemetry>>,
}

impl TelemetryStore {
    pub fn new(boot_id: String, expected_profiles: Vec<AccountProfile>) -> Arc<Self> {
        Arc::new(Self {
            boot_id,
            expected_profiles,
            sessions: Mutex::new(BTreeMap::new()),
        })
    }

    pub fn boot_id(&self) -> &str {
        &self.boot_id
    }

    pub fn record(
        &self,
        payload: TelemetryPayload,
        http_only_cookie: Option<String>,
        client_cookie_value: Option<String>,
    ) {
        let mut guard = self.sessions.lock().expect("telemetry mutex poisoned");
        let beacon_count = guard
            .get(&payload.slot_id)
            .map_or(1, |prev| prev.beacon_count + 1);

        let entry = SessionTelemetry {
            slot_id: payload.slot_id.clone(),
            current_boot_id: self.boot_id.clone(),
            seed_mode: payload.seed_mode,
            http_only_cookie,
            client_cookie_value,
            document_cookie: payload.document_cookie,
            local_storage_account: payload.local_storage_account,
            local_storage_token: payload.local_storage_token,
            local_storage_boot_origin: payload.local_storage_boot_origin,
            local_storage_ticks: payload.local_storage_ticks,
            indexed_db_account: payload.indexed_db_account,
            indexed_db_token: payload.indexed_db_token,
            indexed_db_boot_origin: payload.indexed_db_boot_origin,
            indexed_db_ticks: payload.indexed_db_ticks,
            interval_ticks: payload.interval_ticks,
            worker_ticks: payload.worker_ticks,
            raf_ticks: payload.raf_ticks,
            recent_interval_ms: payload.recent_interval_ms,
            max_interval_ms: payload.max_interval_ms,
            recent_worker_ms: payload.recent_worker_ms,
            visibility_state: payload.visibility_state,
            document_hidden: payload.document_hidden,
            page_timestamp_ms: payload.page_timestamp_ms,
            beacon_count,
        };
        guard.insert(payload.slot_id, entry);
    }

    pub fn snapshot(&self) -> TelemetrySnapshot {
        let guard = self.sessions.lock().expect("telemetry mutex poisoned");
        let isolation = verify_isolation(&guard, &self.expected_profiles);
        TelemetrySnapshot {
            boot_id: self.boot_id.clone(),
            sessions: guard.clone(),
            isolation,
        }
    }
}

pub fn verify_isolation(
    sessions: &BTreeMap<String, SessionTelemetry>,
    expected_profiles: &[AccountProfile],
) -> IsolationCheck {
    let mut errors = Vec::new();
    let mut seen_http_only = HashSet::new();
    let mut seen_client_cookie = HashSet::new();
    let mut seen_ls_tokens = HashSet::new();
    let mut seen_idb_tokens = HashSet::new();

    for profile in expected_profiles {
        let Some(entry) = sessions.get(&profile.id) else {
            errors.push(format!("{}: sem telemetria recebida ainda", profile.id));
            continue;
        };

        let expected_cookie = format!("{}:{}", profile.id, profile.expected_token);

        match entry.http_only_cookie.as_deref() {
            Some(actual) if actual == expected_cookie => {
                if !seen_http_only.insert(actual.to_string()) {
                    errors.push(format!(
                        "{}: cookie HttpOnly duplicado entre perfis ({actual})",
                        profile.id
                    ));
                }
            }
            other => errors.push(format!(
                "{}: cookie HttpOnly divergente (esperado '{expected_cookie}', obtido '{other:?}')",
                profile.id
            )),
        }

        match entry.client_cookie_value.as_deref() {
            Some(actual) if actual == expected_cookie => {
                if !seen_client_cookie.insert(actual.to_string()) {
                    errors.push(format!(
                        "{}: cookie JS duplicado entre perfis ({actual})",
                        profile.id
                    ));
                }
            }
            other => errors.push(format!(
                "{}: cookie JS divergente (esperado '{expected_cookie}', obtido '{other:?}')",
                profile.id
            )),
        }

        if entry.local_storage_account.as_deref() != Some(profile.id.as_str())
            || entry.local_storage_token.as_deref() != Some(profile.expected_token.as_str())
        {
            errors.push(format!(
                "{}: localStorage divergente (conta={:?}, token={:?})",
                profile.id, entry.local_storage_account, entry.local_storage_token
            ));
        } else if let Some(tok) = &entry.local_storage_token {
            if !seen_ls_tokens.insert(tok.clone()) {
                errors.push(format!(
                    "{}: token de localStorage compartilhado ({tok})",
                    profile.id
                ));
            }
        }

        if entry.indexed_db_account.as_deref() != Some(profile.id.as_str())
            || entry.indexed_db_token.as_deref() != Some(profile.expected_token.as_str())
        {
            errors.push(format!(
                "{}: IndexedDB divergente (conta={:?}, token={:?})",
                profile.id, entry.indexed_db_account, entry.indexed_db_token
            ));
        } else if let Some(tok) = &entry.indexed_db_token {
            if !seen_idb_tokens.insert(tok.clone()) {
                errors.push(format!(
                    "{}: token de IndexedDB compartilhado ({tok})",
                    profile.id
                ));
            }
        }
    }

    IsolationCheck {
        passed: errors.is_empty(),
        checked_slots: expected_profiles.len(),
        errors,
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn sample_profiles() -> Vec<AccountProfile> {
        (0..4)
            .map(|idx| AccountProfile {
                slot_index: idx,
                id: format!("conta-{}", idx + 1),
                label: format!("Conta {}", idx + 1),
                data_store_uuid: Uuid::new_v4(),
                expected_token: format!("tok-{}", idx + 1),
            })
            .collect()
    }

    fn make_payload(profile: &AccountProfile) -> TelemetryPayload {
        TelemetryPayload {
            slot_id: profile.id.clone(),
            seed_mode: false,
            document_cookie: format!("idle_hub_client={}:{}", profile.id, profile.expected_token),
            local_storage_account: Some(profile.id.clone()),
            local_storage_token: Some(profile.expected_token.clone()),
            local_storage_boot_origin: Some("boot-1".into()),
            local_storage_ticks: 12,
            indexed_db_account: Some(profile.id.clone()),
            indexed_db_token: Some(profile.expected_token.clone()),
            indexed_db_boot_origin: Some("boot-1".into()),
            indexed_db_ticks: 12,
            interval_ticks: 12,
            worker_ticks: 12,
            raf_ticks: 600,
            recent_interval_ms: 1001.2,
            max_interval_ms: 1010.0,
            recent_worker_ms: 1000.4,
            visibility_state: "visible".into(),
            document_hidden: false,
            page_timestamp_ms: 1_700_000_000_000,
        }
    }

    #[test]
    fn confirms_strict_four_profile_isolation() {
        let profiles = sample_profiles();
        let store = TelemetryStore::new("boot-2".into(), profiles.clone());

        for profile in &profiles {
            let cookie_val = format!("{}:{}", profile.id, profile.expected_token);
            store.record(
                make_payload(profile),
                Some(cookie_val.clone()),
                Some(cookie_val),
            );
        }

        let snap = store.snapshot();
        assert!(snap.isolation.passed, "erros: {:?}", snap.isolation.errors);
        assert_eq!(snap.isolation.checked_slots, 4);
    }

    #[test]
    fn detects_cookie_or_storage_leakage() {
        let profiles = sample_profiles();
        let store = TelemetryStore::new("boot-2".into(), profiles.clone());

        for (idx, profile) in profiles.iter().enumerate() {
            let mut payload = make_payload(profile);
            let mut http_only = format!("{}:{}", profile.id, profile.expected_token);
            let client = http_only.clone();
            if idx == 2 {
                // Simula vazamento do perfil 1 para o perfil 3
                http_only = format!("{}:{}", profiles[0].id, profiles[0].expected_token);
                payload.indexed_db_token = Some(profiles[0].expected_token.clone());
            }
            store.record(payload, Some(http_only), Some(client));
        }

        let snap = store.snapshot();
        assert!(!snap.isolation.passed);
        assert!(snap
            .isolation
            .errors
            .iter()
            .any(|msg| msg.contains("conta-3") && msg.contains("HttpOnly")));
        assert!(snap
            .isolation
            .errors
            .iter()
            .any(|msg| msg.contains("conta-3") && msg.contains("IndexedDB")));
    }
}
