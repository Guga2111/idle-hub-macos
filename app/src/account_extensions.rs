//! Extensões de navegador por conta: o que o usuário aprovou e em qual pasta está.
//!
//! Só a pasta e as permissões mostradas na confirmação ficam salvas. Se a extensão passar a
//! pedir mais do que foi aprovado, ela não carrega até ser aprovada de novo.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_EXTENSIONS_PER_ACCOUNT: usize = 8;

/// Permissões e sites pedidos no `manifest.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionAccess {
    pub permissions: BTreeSet<String>,
    pub hosts: BTreeSet<String>,
}

impl ExtensionAccess {
    pub fn covers(&self, requested: &Self) -> bool {
        requested.permissions.is_subset(&self.permissions) && requested.hosts.is_subset(&self.hosts)
    }

    /// Texto da confirmação, com todos os sites e permissões pedidos.
    pub fn describe(&self) -> String {
        let list = |items: &BTreeSet<String>| {
            if items.is_empty() {
                "nenhum".to_string()
            } else {
                items.iter().cloned().collect::<Vec<_>>().join(", ")
            }
        };
        format!(
            "Sites: {}\nPermissões: {}",
            list(&self.hosts),
            list(&self.permissions)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedExtension {
    /// Identidade estável no WebKit: mantém os dados da extensão entre aberturas.
    pub id: Uuid,
    pub name: String,
    pub path: PathBuf,
    pub access: ExtensionAccess,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountExtensions(BTreeMap<Uuid, Vec<ApprovedExtension>>);

impl AccountExtensions {
    pub fn for_account(&self, account_id: Uuid) -> &[ApprovedExtension] {
        self.0.get(&account_id).map_or(&[], Vec::as_slice)
    }

    /// Adiciona ou, se a pasta já estiver na conta, renova a aprovação mantendo a identidade.
    pub fn approve(
        &mut self,
        account_id: Uuid,
        name: String,
        path: PathBuf,
        access: ExtensionAccess,
    ) -> Result<(), String> {
        let list = self.0.entry(account_id).or_default();
        if let Some(existing) = list.iter_mut().find(|ext| ext.path == path) {
            existing.name = name;
            existing.access = access;
            return Ok(());
        }
        if list.len() >= MAX_EXTENSIONS_PER_ACCOUNT {
            return Err(format!(
                "Cada conta aceita até {MAX_EXTENSIONS_PER_ACCOUNT} extensões."
            ));
        }
        list.push(ApprovedExtension {
            id: Uuid::new_v4(),
            name,
            path,
            access,
        });
        Ok(())
    }

    pub fn remove(&mut self, account_id: Uuid, extension_id: Uuid) {
        if let Some(list) = self.0.get_mut(&account_id) {
            list.retain(|ext| ext.id != extension_id);
            if list.is_empty() {
                self.0.remove(&account_id);
            }
        }
    }

    pub fn forget_account(&mut self, account_id: Uuid) -> bool {
        self.0.remove(&account_id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(permissions: &[&str], hosts: &[&str]) -> ExtensionAccess {
        ExtensionAccess {
            permissions: permissions.iter().map(|s| s.to_string()).collect(),
            hosts: hosts.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn new_permission_or_site_needs_new_approval() {
        let approved = access(&["storage"], &["https://pokeidle.io/*"]);
        assert!(approved.covers(&approved));
        assert!(approved.covers(&access(&[], &["https://pokeidle.io/*"])));
        assert!(!approved.covers(&access(&["storage", "cookies"], &[])));
        assert!(!approved.covers(&access(&[], &["<all_urls>"])));
    }

    #[test]
    fn extensions_stay_isolated_per_account_and_survive_json() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut all = AccountExtensions::default();
        all.approve(a, "X".into(), "/x".into(), access(&[], &[]))
            .unwrap();
        assert!(all.for_account(b).is_empty());
        let raw = serde_json::to_string(&all).unwrap();
        let mut back: AccountExtensions = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, all);

        let id = back.for_account(a)[0].id;
        back.approve(a, "X2".into(), "/x".into(), access(&["storage"], &[]))
            .unwrap();
        assert_eq!(back.for_account(a).len(), 1);
        assert_eq!(back.for_account(a)[0].id, id);
        back.remove(a, id);
        assert_eq!(back, AccountExtensions::default());
    }

    #[test]
    fn account_limit_is_enforced() {
        let a = Uuid::new_v4();
        let mut all = AccountExtensions::default();
        for i in 0..MAX_EXTENSIONS_PER_ACCOUNT {
            all.approve(a, "X".into(), format!("/{i}").into(), access(&[], &[]))
                .unwrap();
        }
        assert!(all
            .approve(a, "X".into(), "/outra".into(), access(&[], &[]))
            .is_err());
        assert!(all.forget_account(a));
    }
}
