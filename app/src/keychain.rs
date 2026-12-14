use std::fmt;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const DEFAULT_KEYCHAIN_SERVICE: &str = "com.idlehub.macos.device-link";
pub const DEFAULT_KEYCHAIN_ACCOUNT: &str = "device-credential";
const KEYCHAIN_LABEL: &str = "Idle Hub — Vínculo do Mac";
const KEYCHAIN_DESCRIPTION: &str = "Credencial local de vínculo do aplicativo Idle Hub";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredDeviceCredential {
    pub hub_url: String,
    pub device_id: Uuid,
    pub device_name: String,
    pub user_email: String,
    pub device_token: String,
    pub linked_at: i64,
    pub last_verified_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeychainError {
    Serialization(String),
    OsError { status: i32, message: String },
    Unavailable(String),
}

impl fmt::Display for KeychainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Serialization(msg) => write!(f, "erro ao serializar credencial: {msg}"),
            Self::OsError { status, message } => {
                write!(f, "erro nas Chaves do macOS (OSStatus {status}): {message}")
            }
            Self::Unavailable(msg) => write!(f, "Keychain indisponível: {msg}"),
        }
    }
}

impl std::error::Error for KeychainError {}

pub trait DeviceCredentialStore: Send + Sync {
    fn load(&self) -> Result<Option<StoredDeviceCredential>, KeychainError>;
    fn save(&self, credential: &StoredDeviceCredential) -> Result<(), KeychainError>;
    fn delete(&self) -> Result<(), KeychainError>;
    fn backend_name(&self) -> &'static str;
    fn service_name(&self) -> &str;
    fn account_name(&self) -> &str;
}

/// Backend em memória determinístico para testes unitários.
#[derive(Debug)]
pub struct InMemoryCredentialStore {
    service: String,
    account: String,
    slot: Mutex<Option<StoredDeviceCredential>>,
}

impl InMemoryCredentialStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: DEFAULT_KEYCHAIN_ACCOUNT.to_string(),
            slot: Mutex::new(None),
        }
    }

    pub fn with_credential(service: impl Into<String>, credential: StoredDeviceCredential) -> Self {
        Self {
            service: service.into(),
            account: DEFAULT_KEYCHAIN_ACCOUNT.to_string(),
            slot: Mutex::new(Some(credential)),
        }
    }
}

impl Default for InMemoryCredentialStore {
    fn default() -> Self {
        Self::new(DEFAULT_KEYCHAIN_SERVICE)
    }
}

impl DeviceCredentialStore for InMemoryCredentialStore {
    fn load(&self) -> Result<Option<StoredDeviceCredential>, KeychainError> {
        let guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.clone())
    }

    fn save(&self, credential: &StoredDeviceCredential) -> Result<(), KeychainError> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(credential.clone());
        Ok(())
    }

    fn delete(&self) -> Result<(), KeychainError> {
        let mut guard = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        *guard = None;
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "in_memory"
    }

    fn service_name(&self) -> &str {
        &self.service
    }

    fn account_name(&self) -> &str {
        &self.account
    }
}

#[cfg(target_os = "macos")]
pub use macos_keychain::MacOsKeychainStore;

#[cfg(target_os = "macos")]
mod macos_keychain {
    use std::ptr::{self, NonNull};

    use objc2_core_foundation::{
        kCFBooleanTrue, CFData, CFDictionary, CFRetained, CFString, CFType,
    };
    use objc2_security::{
        errSecDuplicateItem, errSecItemNotFound, errSecSuccess, kSecAttrAccount,
        kSecAttrDescription, kSecAttrLabel, kSecAttrService, kSecClass, kSecClassGenericPassword,
        kSecMatchLimit, kSecMatchLimitOne, kSecReturnData, kSecValueData, SecItemAdd,
        SecItemCopyMatching, SecItemDelete, SecItemUpdate,
    };

    use super::*;

    /// Armazenamento real na Keychain do macOS (`Security.framework`, `kSecClassGenericPassword`).
    #[derive(Debug, Clone)]
    pub struct MacOsKeychainStore {
        service: String,
        account: String,
    }

    impl MacOsKeychainStore {
        pub fn new(service: impl Into<String>) -> Self {
            Self {
                service: service.into(),
                account: DEFAULT_KEYCHAIN_ACCOUNT.to_string(),
            }
        }

        fn build_lookup_query(&self) -> CFRetained<CFDictionary<CFString, CFType>> {
            let service_cf = CFString::from_str(&self.service);
            let account_cf = CFString::from_str(&self.account);
            unsafe {
                let keys: [&CFString; 3] = [kSecClass, kSecAttrService, kSecAttrAccount];
                let values: [&CFType; 3] = [
                    kSecClassGenericPassword.as_ref(),
                    service_cf.as_ref(),
                    account_cf.as_ref(),
                ];
                CFDictionary::from_slices(&keys, &values)
            }
        }
    }

    impl Default for MacOsKeychainStore {
        fn default() -> Self {
            Self::new(DEFAULT_KEYCHAIN_SERVICE)
        }
    }

    impl DeviceCredentialStore for MacOsKeychainStore {
        fn load(&self) -> Result<Option<StoredDeviceCredential>, KeychainError> {
            let service_cf = CFString::from_str(&self.service);
            let account_cf = CFString::from_str(&self.account);
            let bool_true = unsafe { kCFBooleanTrue }.ok_or_else(|| {
                KeychainError::Unavailable("kCFBooleanTrue indisponível".to_string())
            })?;

            let query: CFRetained<CFDictionary<CFString, CFType>> = unsafe {
                let keys: [&CFString; 5] = [
                    kSecClass,
                    kSecAttrService,
                    kSecAttrAccount,
                    kSecReturnData,
                    kSecMatchLimit,
                ];
                let values: [&CFType; 5] = [
                    kSecClassGenericPassword.as_ref(),
                    service_cf.as_ref(),
                    account_cf.as_ref(),
                    bool_true.as_ref(),
                    kSecMatchLimitOne.as_ref(),
                ];
                CFDictionary::from_slices(&keys, &values)
            };

            let mut out_ptr: *const CFType = ptr::null();
            let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut out_ptr) };

            if status == errSecItemNotFound {
                return Ok(None);
            }
            if status != errSecSuccess {
                return Err(KeychainError::OsError {
                    status,
                    message: describe_os_status(status),
                });
            }

            let Some(non_null) = NonNull::new(out_ptr as *mut CFType) else {
                return Ok(None);
            };
            let retained = unsafe { CFRetained::from_raw(non_null) };
            let data = retained.downcast::<CFData>().map_err(|_| {
                KeychainError::Serialization("item do Keychain não retornou CFData".to_string())
            })?;
            let bytes = data.to_vec();
            let credential: StoredDeviceCredential =
                serde_json::from_slice(&bytes).map_err(|err| {
                    KeychainError::Serialization(format!("JSON inválido no Keychain: {err}"))
                })?;
            Ok(Some(credential))
        }

        fn save(&self, credential: &StoredDeviceCredential) -> Result<(), KeychainError> {
            let payload = serde_json::to_vec(credential)
                .map_err(|err| KeychainError::Serialization(err.to_string()))?;

            let service_cf = CFString::from_str(&self.service);
            let account_cf = CFString::from_str(&self.account);
            let label_cf = CFString::from_str(KEYCHAIN_LABEL);
            let desc_cf = CFString::from_str(KEYCHAIN_DESCRIPTION);
            let data_cf = CFData::from_bytes(&payload);

            let add_attrs: CFRetained<CFDictionary<CFString, CFType>> = unsafe {
                let keys: [&CFString; 6] = [
                    kSecClass,
                    kSecAttrService,
                    kSecAttrAccount,
                    kSecAttrLabel,
                    kSecAttrDescription,
                    kSecValueData,
                ];
                let values: [&CFType; 6] = [
                    kSecClassGenericPassword.as_ref(),
                    service_cf.as_ref(),
                    account_cf.as_ref(),
                    label_cf.as_ref(),
                    desc_cf.as_ref(),
                    data_cf.as_ref(),
                ];
                CFDictionary::from_slices(&keys, &values)
            };

            let status = unsafe { SecItemAdd(add_attrs.as_opaque(), ptr::null_mut()) };
            if status == errSecSuccess {
                return Ok(());
            }

            if status == errSecDuplicateItem {
                let query = self.build_lookup_query();
                let update_attrs: CFRetained<CFDictionary<CFString, CFType>> = unsafe {
                    let keys: [&CFString; 3] = [kSecAttrLabel, kSecAttrDescription, kSecValueData];
                    let values: [&CFType; 3] =
                        [label_cf.as_ref(), desc_cf.as_ref(), data_cf.as_ref()];
                    CFDictionary::from_slices(&keys, &values)
                };
                let update_status =
                    unsafe { SecItemUpdate(query.as_opaque(), update_attrs.as_opaque()) };
                if update_status == errSecSuccess {
                    return Ok(());
                }

                // Fallback seguro: remove item anterior e recria com novos dados.
                let _ = unsafe { SecItemDelete(query.as_opaque()) };
                let retry_status = unsafe { SecItemAdd(add_attrs.as_opaque(), ptr::null_mut()) };
                if retry_status == errSecSuccess {
                    return Ok(());
                }
                return Err(KeychainError::OsError {
                    status: retry_status,
                    message: describe_os_status(retry_status),
                });
            }

            Err(KeychainError::OsError {
                status,
                message: describe_os_status(status),
            })
        }

        fn delete(&self) -> Result<(), KeychainError> {
            let query = self.build_lookup_query();
            let status = unsafe { SecItemDelete(query.as_opaque()) };
            if status == errSecSuccess || status == errSecItemNotFound {
                Ok(())
            } else {
                Err(KeychainError::OsError {
                    status,
                    message: describe_os_status(status),
                })
            }
        }

        fn backend_name(&self) -> &'static str {
            "macos_keychain"
        }

        fn service_name(&self) -> &str {
            &self.service
        }

        fn account_name(&self) -> &str {
            &self.account
        }
    }

    fn describe_os_status(status: i32) -> String {
        match status {
            -25291 => "nenhuma chave disponível (errSecNotAvailable)".to_string(),
            -25293 => "autenticação no Keychain falhou (errSecAuthFailed)".to_string(),
            -25299 => "item duplicado no Keychain (errSecDuplicateItem)".to_string(),
            -25300 => "item não encontrado no Keychain (errSecItemNotFound)".to_string(),
            -25308 => {
                "interação com o usuário não permitida (errSecInteractionNotAllowed)".to_string()
            }
            -34018 => {
                "permissão/entitlement ausente para Keychain (errSecMissingEntitlement)".to_string()
            }
            other => format!("código de erro Security.framework {other}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_credential() -> StoredDeviceCredential {
        StoredDeviceCredential {
            hub_url: "http://127.0.0.1:3000".to_string(),
            device_id: Uuid::new_v4(),
            device_name: "MacBook Pro".to_string(),
            user_email: "jogadora@example.com".to_string(),
            device_token: "ihd_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_string(),
            linked_at: 1_700_000_000,
            last_verified_at: Some(1_700_000_010),
        }
    }

    #[test]
    fn in_memory_store_roundtrips_save_load_update_and_delete() {
        let store = InMemoryCredentialStore::new("com.idlehub.test");
        assert_eq!(store.backend_name(), "in_memory");
        assert_eq!(store.service_name(), "com.idlehub.test");
        assert!(store.load().unwrap().is_none());

        let cred = sample_credential();
        store.save(&cred).unwrap();
        assert_eq!(store.load().unwrap(), Some(cred.clone()));

        let mut updated = cred;
        updated.device_name = "Mac Studio".to_string();
        updated.last_verified_at = Some(1_700_000_999);
        store.save(&updated).unwrap();
        assert_eq!(store.load().unwrap(), Some(updated));

        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_keychain_store_roundtrips_real_security_framework_item() {
        let require_keychain = std::env::var("CI_REQUIRE_MACOS_KEYCHAIN")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let service = format!("com.idlehub.macos.unit.{}", Uuid::new_v4().simple());
        let store = MacOsKeychainStore::new(service);
        struct Cleanup<'a>(&'a MacOsKeychainStore);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = self.0.delete();
            }
        }
        let _cleanup = Cleanup(&store);

        let cred = sample_credential();
        if let Err(err) = store.save(&cred) {
            if require_keychain {
                panic!("CI_REQUIRE_MACOS_KEYCHAIN ativo, mas SecItemAdd falhou: {err}");
            }
            eprintln!("Aviso: pulando teste real de Keychain fora de sessão Keychain ({err}).");
            return;
        }

        assert_eq!(store.backend_name(), "macos_keychain");
        assert_eq!(store.load().unwrap(), Some(cred.clone()));

        let mut updated = cred;
        updated.device_name = "MacBook Air Atualizado".to_string();
        updated.last_verified_at = Some(1_700_001_234);
        store.save(&updated).unwrap();
        assert_eq!(store.load().unwrap(), Some(updated));

        store.delete().unwrap();
        assert!(store.load().unwrap().is_none());
    }
}
