use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::MAX_SESSIONS;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountProfile {
    pub slot_index: usize,
    pub id: String,
    pub label: String,
    pub data_store_uuid: Uuid,
    pub expected_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileStore {
    pub version: u32,
    pub profiles: Vec<AccountProfile>,
}

impl ProfileStore {
    const CURRENT_VERSION: u32 = 1;

    pub fn load_or_create(state_dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(state_dir)?;
        let path = Self::store_path(state_dir);

        if path.exists() {
            let raw = fs::read_to_string(&path)?;
            let parsed: Self = serde_json::from_str(&raw).map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("profiles.json inválido em {}: {err}", path.display()),
                )
            })?;
            if parsed.profiles.len() == MAX_SESSIONS && parsed.has_distinct_uuids() {
                return Ok(parsed);
            }
        }

        let created = Self::generate_default();
        created.save(&path)?;
        Ok(created)
    }

    pub fn store_path(state_dir: &Path) -> PathBuf {
        state_dir.join("profiles.json")
    }

    pub fn active_profiles(&self, count: usize) -> &[AccountProfile] {
        let bounded = count.min(self.profiles.len());
        &self.profiles[..bounded]
    }

    pub fn has_distinct_uuids(&self) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.profiles
            .iter()
            .all(|profile| seen.insert(profile.data_store_uuid))
    }

    fn generate_default() -> Self {
        let profiles = (0..MAX_SESSIONS)
            .map(|slot_index| {
                let number = slot_index + 1;
                let data_store_uuid = Uuid::new_v4();
                let short_id = data_store_uuid.simple().to_string();
                AccountProfile {
                    slot_index,
                    id: format!("conta-{number}"),
                    label: format!("Conta {number}"),
                    data_store_uuid,
                    expected_token: format!("tok-{number}-{}", &short_id[..8]),
                }
            })
            .collect();

        Self {
            version: Self::CURRENT_VERSION,
            profiles,
        }
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let payload = serde_json::to_string_pretty(self)
            .map_err(|err| io::Error::other(format!("falha ao serializar profiles.json: {err}")))?;
        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, payload)?;
        fs::rename(tmp_path, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "idle-hub-probe-test-{name}-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn creates_four_distinct_profiles_and_persists_across_reloads() {
        let dir = temp_state_dir("persist");

        let first = ProfileStore::load_or_create(&dir).unwrap();
        assert_eq!(first.profiles.len(), 4);
        assert!(first.has_distinct_uuids());
        assert_eq!(first.profiles[0].id, "conta-1");
        assert_eq!(first.profiles[3].id, "conta-4");

        let second = ProfileStore::load_or_create(&dir).unwrap();
        assert_eq!(first, second);

        assert_eq!(second.active_profiles(0).len(), 0);
        assert_eq!(second.active_profiles(1).len(), 1);
        assert_eq!(second.active_profiles(4).len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }
}
