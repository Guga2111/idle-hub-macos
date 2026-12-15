use std::fmt;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const DEFAULT_KEYCHAIN_SERVICE: &str = "com.idlehub.macos.device-link";
pub const DEFAULT_KEYCHAIN_ACCOUNT: &str = "device-credential";
const KEYCHAIN_LABEL: &str = "Idle Hub — Vínculo do Mac";
const KEYCHAIN_DESCRIPTION: &str = "Credencial local de vínculo do aplicativo Idle Hub";
pub const DEFAULT_LOGIN_VAULT_SERVICE: &str = "com.idlehub.macos.game-login";
const GAME_LOGIN_KEYCHAIN_LABEL: &str = "Idle Hub — Login de conta de jogo";
const GAME_LOGIN_KEYCHAIN_DESCRIPTION: &str = "Login de jogo guardado localmente pelo Idle Hub";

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
pub use macos_keychain::{MacOsGameLoginStore, MacOsKeychainStore};

#[cfg(target_os = "macos")]
mod macos_keychain {
    use std::ptr::{self, NonNull};

    use objc2_core_foundation::{
        kCFBooleanFalse, kCFBooleanTrue, CFBoolean, CFData, CFDictionary, CFRetained, CFString,
        CFType,
    };
    use objc2_security::{
        errSecDuplicateItem, errSecItemNotFound, errSecSuccess, kSecAttrAccount,
        kSecAttrDescription, kSecAttrGeneric, kSecAttrLabel, kSecAttrService,
        kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword, kSecMatchLimit,
        kSecMatchLimitOne, kSecReturnAttributes, kSecReturnData, kSecValueData, SecItemAdd,
        SecItemCopyMatching, SecItemDelete, SecItemUpdate,
    };
    use uuid::Uuid;

    use super::*;
    use crate::login_vault::{GameLoginDetails, GameLoginStore, RevealedPassword};

    /// Item `kSecClassGenericPassword` das Chaves do macOS, identificado por serviço e conta.
    ///
    /// Os itens ficam no Keychain de login local (sem `kSecUseDataProtectionKeychain`, que
    /// exigiria o entitlement restrito `keychain-access-groups`) e são criados com
    /// `kSecAttrSynchronizable = false`: nunca entram na sincronização do iCloud.
    struct GenericPasswordItem<'a> {
        service: &'a str,
        account: &'a str,
    }

    /// Atributos não secretos gravados junto do item.
    struct ItemAttributes<'a> {
        label: &'a str,
        description: &'a str,
        /// `kSecAttrGeneric`: metadado legível sem ler o segredo (`kSecValueData`).
        generic: Option<&'a [u8]>,
    }

    fn cf_true() -> Result<&'static CFBoolean, KeychainError> {
        unsafe { kCFBooleanTrue }
            .ok_or_else(|| KeychainError::Unavailable("kCFBooleanTrue indisponível".to_string()))
    }

    fn cf_false() -> Result<&'static CFBoolean, KeychainError> {
        unsafe { kCFBooleanFalse }
            .ok_or_else(|| KeychainError::Unavailable("kCFBooleanFalse indisponível".to_string()))
    }

    fn dictionary(pairs: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
        let keys: Vec<&CFString> = pairs.iter().map(|(key, _)| *key).collect();
        let values: Vec<&CFType> = pairs.iter().map(|(_, value)| *value).collect();
        CFDictionary::from_slices(&keys, &values)
    }

    fn os_error(status: i32) -> KeychainError {
        KeychainError::OsError {
            status,
            message: describe_os_status(status),
        }
    }

    impl GenericPasswordItem<'_> {
        /// Consulta um único item; `return_key` escolhe dados (`kSecReturnData`) ou atributos.
        fn copy_matching(
            &self,
            return_key: &CFString,
        ) -> Result<Option<CFRetained<CFType>>, KeychainError> {
            let service_cf = CFString::from_str(self.service);
            let account_cf = CFString::from_str(self.account);
            let bool_true = cf_true()?;
            let query = unsafe {
                dictionary(&[
                    (kSecClass, kSecClassGenericPassword.as_ref()),
                    (kSecAttrService, service_cf.as_ref()),
                    (kSecAttrAccount, account_cf.as_ref()),
                    (return_key, bool_true.as_ref()),
                    (kSecMatchLimit, kSecMatchLimitOne.as_ref()),
                ])
            };

            let mut out_ptr: *const CFType = ptr::null();
            let status = unsafe { SecItemCopyMatching(query.as_opaque(), &mut out_ptr) };
            if status == errSecItemNotFound {
                return Ok(None);
            }
            if status != errSecSuccess {
                return Err(os_error(status));
            }
            Ok(NonNull::new(out_ptr as *mut CFType)
                .map(|non_null| unsafe { CFRetained::from_raw(non_null) }))
        }

        /// Lê o segredo (`kSecValueData`). Pode exigir permissão do macOS para o item.
        fn read_data(&self) -> Result<Option<Vec<u8>>, KeychainError> {
            let Some(value) = self.copy_matching(unsafe { kSecReturnData })? else {
                return Ok(None);
            };
            let data = value.downcast::<CFData>().map_err(|_| {
                KeychainError::Serialization("item do Keychain não retornou CFData".to_string())
            })?;
            Ok(Some(data.to_vec()))
        }

        /// Lê só o atributo `kSecAttrGeneric`, sem tocar no segredo do item.
        /// `Ok(None)`: item inexistente; `Ok(Some(vec![]))`: item sem o atributo.
        fn read_generic_attribute(&self) -> Result<Option<Vec<u8>>, KeychainError> {
            let Some(value) = self.copy_matching(unsafe { kSecReturnAttributes })? else {
                return Ok(None);
            };
            let attrs = value.downcast::<CFDictionary>().map_err(|_| {
                KeychainError::Serialization(
                    "item do Keychain não retornou dicionário de atributos".to_string(),
                )
            })?;
            // SAFETY: SecItemCopyMatching com kSecReturnAttributes devolve chaves CFString.
            let attrs: CFRetained<CFDictionary<CFString, CFType>> =
                unsafe { CFRetained::cast_unchecked(attrs) };
            let generic = attrs
                .get(unsafe { kSecAttrGeneric })
                .and_then(|value| value.downcast::<CFData>().ok())
                .map(|data| data.to_vec())
                .unwrap_or_default();
            Ok(Some(generic))
        }

        /// Cria o item ou substitui atributos e segredo do item existente.
        fn upsert(
            &self,
            attributes: &ItemAttributes<'_>,
            data: &[u8],
        ) -> Result<(), KeychainError> {
            let service_cf = CFString::from_str(self.service);
            let account_cf = CFString::from_str(self.account);
            let label_cf = CFString::from_str(attributes.label);
            let desc_cf = CFString::from_str(attributes.description);
            let generic_cf = attributes.generic.map(CFData::from_bytes);
            let data_cf = CFData::from_bytes(data);
            let bool_false = cf_false()?;

            let mut add_pairs: Vec<(&CFString, &CFType)> = unsafe {
                vec![
                    (kSecClass, kSecClassGenericPassword.as_ref()),
                    (kSecAttrService, service_cf.as_ref()),
                    (kSecAttrAccount, account_cf.as_ref()),
                    (kSecAttrLabel, label_cf.as_ref()),
                    (kSecAttrDescription, desc_cf.as_ref()),
                    (kSecAttrSynchronizable, bool_false.as_ref()),
                    (kSecValueData, data_cf.as_ref()),
                ]
            };
            let mut update_pairs: Vec<(&CFString, &CFType)> = unsafe {
                vec![
                    (kSecAttrLabel, label_cf.as_ref()),
                    (kSecAttrDescription, desc_cf.as_ref()),
                    (kSecValueData, data_cf.as_ref()),
                ]
            };
            if let Some(generic) = &generic_cf {
                add_pairs.push((unsafe { kSecAttrGeneric }, generic.as_ref()));
                update_pairs.push((unsafe { kSecAttrGeneric }, generic.as_ref()));
            }
            let add_attrs = dictionary(&add_pairs);

            let status = unsafe { SecItemAdd(add_attrs.as_opaque(), ptr::null_mut()) };
            if status == errSecSuccess {
                return Ok(());
            }
            if status != errSecDuplicateItem {
                return Err(os_error(status));
            }

            let query = self.lookup_query();
            let update_attrs = dictionary(&update_pairs);
            let update_status =
                unsafe { SecItemUpdate(query.as_opaque(), update_attrs.as_opaque()) };
            if update_status == errSecSuccess {
                return Ok(());
            }

            // Fallback seguro: remove item anterior e recria com novos dados.
            let _ = unsafe { SecItemDelete(query.as_opaque()) };
            let retry_status = unsafe { SecItemAdd(add_attrs.as_opaque(), ptr::null_mut()) };
            if retry_status == errSecSuccess {
                Ok(())
            } else {
                Err(os_error(retry_status))
            }
        }

        /// Atualiza só `kSecAttrGeneric` de um item existente, preservando o segredo.
        /// `Ok(false)`: item inexistente.
        fn update_generic_attribute(&self, generic: &[u8]) -> Result<bool, KeychainError> {
            let generic_cf = CFData::from_bytes(generic);
            let update_attrs = unsafe { dictionary(&[(kSecAttrGeneric, generic_cf.as_ref())]) };
            let query = self.lookup_query();
            let status = unsafe { SecItemUpdate(query.as_opaque(), update_attrs.as_opaque()) };
            if status == errSecSuccess {
                Ok(true)
            } else if status == errSecItemNotFound {
                Ok(false)
            } else {
                Err(os_error(status))
            }
        }

        fn delete(&self) -> Result<(), KeychainError> {
            let query = self.lookup_query();
            let status = unsafe { SecItemDelete(query.as_opaque()) };
            if status == errSecSuccess || status == errSecItemNotFound {
                Ok(())
            } else {
                Err(os_error(status))
            }
        }

        fn lookup_query(&self) -> CFRetained<CFDictionary<CFString, CFType>> {
            let service_cf = CFString::from_str(self.service);
            let account_cf = CFString::from_str(self.account);
            unsafe {
                dictionary(&[
                    (kSecClass, kSecClassGenericPassword.as_ref()),
                    (kSecAttrService, service_cf.as_ref()),
                    (kSecAttrAccount, account_cf.as_ref()),
                ])
            }
        }
    }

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

        fn item(&self) -> GenericPasswordItem<'_> {
            GenericPasswordItem {
                service: &self.service,
                account: &self.account,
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
            let Some(bytes) = self.item().read_data()? else {
                return Ok(None);
            };
            let credential: StoredDeviceCredential =
                serde_json::from_slice(&bytes).map_err(|err| {
                    KeychainError::Serialization(format!("JSON inválido no Keychain: {err}"))
                })?;
            Ok(Some(credential))
        }

        fn save(&self, credential: &StoredDeviceCredential) -> Result<(), KeychainError> {
            let payload = serde_json::to_vec(credential)
                .map_err(|err| KeychainError::Serialization(err.to_string()))?;
            self.item().upsert(
                &ItemAttributes {
                    label: KEYCHAIN_LABEL,
                    description: KEYCHAIN_DESCRIPTION,
                    generic: None,
                },
                &payload,
            )
        }

        fn delete(&self) -> Result<(), KeychainError> {
            self.item().delete()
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

    /// Cofre de logins de jogos nas Chaves do macOS: um item por conta de jogo
    /// (`kSecAttrAccount` = identificador persistente da conta).
    ///
    /// Usuário e nota ficam em `kSecAttrGeneric` (consultáveis sem ler o segredo); a senha
    /// fica só em `kSecValueData` e é lida apenas para revelar ou copiar.
    #[derive(Debug, Clone)]
    pub struct MacOsGameLoginStore {
        service: String,
    }

    impl MacOsGameLoginStore {
        pub fn new(service: impl Into<String>) -> Self {
            Self {
                service: service.into(),
            }
        }
    }

    impl GameLoginStore for MacOsGameLoginStore {
        fn details(&self, account_id: Uuid) -> Result<Option<GameLoginDetails>, KeychainError> {
            let account = account_id.to_string();
            let item = GenericPasswordItem {
                service: &self.service,
                account: &account,
            };
            item.read_generic_attribute()?
                .map(|bytes| GameLoginDetails::from_keychain_metadata(&bytes))
                .transpose()
        }

        fn password(&self, account_id: Uuid) -> Result<Option<RevealedPassword>, KeychainError> {
            let account = account_id.to_string();
            let item = GenericPasswordItem {
                service: &self.service,
                account: &account,
            };
            item.read_data()?
                .map(|bytes| {
                    String::from_utf8(bytes)
                        .map(RevealedPassword::new)
                        .map_err(|_| {
                            KeychainError::Serialization("senha salva não é UTF-8".to_string())
                        })
                })
                .transpose()
        }

        fn save(
            &self,
            account_id: Uuid,
            details: &GameLoginDetails,
            password: Option<&str>,
        ) -> Result<(), KeychainError> {
            let account = account_id.to_string();
            let item = GenericPasswordItem {
                service: &self.service,
                account: &account,
            };
            let metadata = details.to_keychain_metadata()?;
            match password {
                Some(password) => item.upsert(
                    &ItemAttributes {
                        label: GAME_LOGIN_KEYCHAIN_LABEL,
                        description: GAME_LOGIN_KEYCHAIN_DESCRIPTION,
                        generic: Some(&metadata),
                    },
                    password.as_bytes(),
                ),
                None => {
                    if item.update_generic_attribute(&metadata)? {
                        Ok(())
                    } else {
                        Err(os_error(errSecItemNotFound))
                    }
                }
            }
        }

        fn delete(&self, account_id: Uuid) -> Result<(), KeychainError> {
            let account = account_id.to_string();
            GenericPasswordItem {
                service: &self.service,
                account: &account,
            }
            .delete()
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
            -128 => "acesso ao item cancelado pelo usuário (errSecUserCanceled)".to_string(),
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

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_game_login_store_roundtrips_real_security_framework_item() {
        use crate::login_vault::{GameLoginDetails, GameLoginStore};

        let require_keychain = std::env::var("CI_REQUIRE_MACOS_KEYCHAIN")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let service = format!("com.idlehub.macos.unit.login.{}", Uuid::new_v4().simple());
        let store = MacOsGameLoginStore::new(service);
        let account_id = Uuid::new_v4();
        struct Cleanup<'a>(&'a MacOsGameLoginStore, Uuid);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = self.0.delete(self.1);
            }
        }
        let _cleanup = Cleanup(&store, account_id);

        let details = GameLoginDetails {
            username: "jogador-teste".to_string(),
            note: Some("conta de teste".to_string()),
        };
        if let Err(err) = store.save(account_id, &details, Some("senha-teste-1")) {
            if require_keychain {
                panic!("CI_REQUIRE_MACOS_KEYCHAIN ativo, mas SecItemAdd falhou: {err}");
            }
            eprintln!("Aviso: pulando teste real do cofre fora de sessão Keychain ({err}).");
            return;
        }

        assert_eq!(store.details(account_id).unwrap(), Some(details));
        assert_eq!(
            store.password(account_id).unwrap().unwrap().expose(),
            "senha-teste-1"
        );

        // Editar só usuário/nota preserva a senha.
        let edited = GameLoginDetails {
            username: "jogador-editado".to_string(),
            note: None,
        };
        store.save(account_id, &edited, None).unwrap();
        assert_eq!(store.details(account_id).unwrap(), Some(edited.clone()));
        assert_eq!(
            store.password(account_id).unwrap().unwrap().expose(),
            "senha-teste-1"
        );

        store
            .save(account_id, &edited, Some("senha-teste-2"))
            .unwrap();
        assert_eq!(
            store.password(account_id).unwrap().unwrap().expose(),
            "senha-teste-2"
        );

        store.delete(account_id).unwrap();
        assert_eq!(store.details(account_id).unwrap(), None);
        assert!(store.password(account_id).unwrap().is_none());
        assert!(store.save(account_id, &edited, None).is_err());
        store.delete(account_id).unwrap();
    }
}
