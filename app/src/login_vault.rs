//! Cofre local de logins das contas de jogo.
//!
//! Usuário, senha e nota opcional de cada conta (identificada pelo seu id persistente)
//! ficam somente nas Chaves do macOS ([`crate::keychain::MacOsGameLoginStore`]). Este módulo
//! não grava no SQLite, não registra eventos de sessão, não envia notificações e não chama o
//! serviço do hub. A senha só sai do Keychain por [`LoginVault::reveal_password`], que consome
//! um [`LocalAuthGrant`] emitido após a autenticação local (LocalAuthentication) ter sucesso.
//! Tipos que carregam segredos têm `Debug` mascarado para não vazar em logs.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::keychain::KeychainError;

pub const MAX_USERNAME_LEN: usize = 256;
pub const MAX_PASSWORD_LEN: usize = 1024;
pub const MAX_NOTE_LEN: usize = 500;

/// Usuário e nota do login: consultáveis sem ler a senha (ficam em `kSecAttrGeneric`).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameLoginDetails {
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl GameLoginDetails {
    pub(crate) fn to_keychain_metadata(&self) -> Result<Vec<u8>, KeychainError> {
        serde_json::to_vec(self).map_err(|err| KeychainError::Serialization(err.to_string()))
    }

    pub(crate) fn from_keychain_metadata(bytes: &[u8]) -> Result<Self, KeychainError> {
        serde_json::from_slice(bytes).map_err(|err| {
            KeychainError::Serialization(format!("metadado de login inválido no Keychain: {err}"))
        })
    }
}

impl fmt::Debug for GameLoginDetails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameLoginDetails")
            .field("username", &"<oculto>")
            .field("has_note", &self.note.is_some())
            .finish()
    }
}

/// Senha lida do Keychain após autenticação local. `Debug` nunca mostra o valor.
pub struct RevealedPassword(String);

impl RevealedPassword {
    pub fn new(password: String) -> Self {
        Self(password)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RevealedPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RevealedPassword(<oculta>)")
    }
}

/// Dados digitados no formulário do cofre. Senha vazia mantém a senha já salva.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct GameLoginDraft {
    pub username: String,
    pub password: String,
    pub note: String,
}

impl fmt::Debug for GameLoginDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameLoginDraft")
            .field("username", &"<oculto>")
            .field("password_provided", &!self.password.is_empty())
            .field("has_note", &!self.note.trim().is_empty())
            .finish()
    }
}

impl GameLoginDraft {
    /// Valida e normaliza o formulário. Devolve a senha só quando o usuário digitou uma.
    fn validate(&self) -> Result<(GameLoginDetails, Option<&str>), LoginVaultError> {
        let username = self.username.trim();
        if username.is_empty() {
            return Err(LoginVaultError::InvalidInput(
                "Informe o usuário ou login da conta.".to_string(),
            ));
        }
        if username.chars().count() > MAX_USERNAME_LEN {
            return Err(LoginVaultError::InvalidInput(format!(
                "O usuário pode ter no máximo {MAX_USERNAME_LEN} caracteres."
            )));
        }
        if username.chars().any(char::is_control) {
            return Err(LoginVaultError::InvalidInput(
                "O usuário não pode conter caracteres de controle.".to_string(),
            ));
        }

        let password = if self.password.is_empty() {
            None
        } else {
            if self.password.chars().count() > MAX_PASSWORD_LEN {
                return Err(LoginVaultError::InvalidInput(format!(
                    "A senha pode ter no máximo {MAX_PASSWORD_LEN} caracteres."
                )));
            }
            if self.password.chars().any(char::is_control) {
                return Err(LoginVaultError::InvalidInput(
                    "A senha não pode conter caracteres de controle.".to_string(),
                ));
            }
            Some(self.password.as_str())
        };

        let note = self.note.trim();
        if note.chars().count() > MAX_NOTE_LEN {
            return Err(LoginVaultError::InvalidInput(format!(
                "A nota pode ter no máximo {MAX_NOTE_LEN} caracteres."
            )));
        }
        if note
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(LoginVaultError::InvalidInput(
                "A nota não pode conter caracteres de controle.".to_string(),
            ));
        }

        Ok((
            GameLoginDetails {
                username: username.to_string(),
                note: (!note.is_empty()).then(|| note.to_string()),
            },
            password,
        ))
    }
}

/// Erros do cofre. As mensagens nunca incluem usuário, senha ou nota.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginVaultError {
    InvalidInput(String),
    PasswordRequired,
    NotFound,
    Keychain(KeychainError),
}

impl fmt::Display for LoginVaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => f.write_str(msg),
            Self::PasswordRequired => f.write_str("Informe a senha para salvar o login."),
            Self::NotFound => f.write_str("Nenhum login salvo para esta conta."),
            Self::Keychain(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for LoginVaultError {}

impl From<KeychainError> for LoginVaultError {
    fn from(value: KeychainError) -> Self {
        Self::Keychain(value)
    }
}

/// Backend de armazenamento dos logins (Keychain real no macOS; memória nos testes).
pub trait GameLoginStore: Send + Sync {
    /// Usuário e nota, sem ler a senha. `None` quando a conta não tem login salvo.
    fn details(&self, account_id: Uuid) -> Result<Option<GameLoginDetails>, KeychainError>;
    fn password(&self, account_id: Uuid) -> Result<Option<RevealedPassword>, KeychainError>;
    /// Com `password = None`, atualiza só usuário e nota de um login existente.
    fn save(
        &self,
        account_id: Uuid,
        details: &GameLoginDetails,
        password: Option<&str>,
    ) -> Result<(), KeychainError>;
    /// Idempotente: excluir um login inexistente não é erro.
    fn delete(&self, account_id: Uuid) -> Result<(), KeychainError>;
}

/// Backend em memória determinístico para testes unitários.
#[derive(Default)]
pub struct InMemoryGameLoginStore {
    items: Mutex<HashMap<Uuid, (GameLoginDetails, String)>>,
}

impl GameLoginStore for InMemoryGameLoginStore {
    fn details(&self, account_id: Uuid) -> Result<Option<GameLoginDetails>, KeychainError> {
        let guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.get(&account_id).map(|(details, _)| details.clone()))
    }

    fn password(&self, account_id: Uuid) -> Result<Option<RevealedPassword>, KeychainError> {
        let guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .get(&account_id)
            .map(|(_, password)| RevealedPassword::new(password.clone())))
    }

    fn save(
        &self,
        account_id: Uuid,
        details: &GameLoginDetails,
        password: Option<&str>,
    ) -> Result<(), KeychainError> {
        let mut guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
        match (password, guard.get_mut(&account_id)) {
            (Some(password), _) => {
                guard.insert(account_id, (details.clone(), password.to_string()));
            }
            (None, Some(entry)) => entry.0 = details.clone(),
            (None, None) => {
                return Err(KeychainError::OsError {
                    status: -25300,
                    message: "item não encontrado no Keychain (errSecItemNotFound)".to_string(),
                })
            }
        }
        Ok(())
    }

    fn delete(&self, account_id: Uuid) -> Result<(), KeychainError> {
        let mut guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&account_id);
        Ok(())
    }
}

/// Prova de que a autenticação local acabou de ter sucesso. É consumida por uma única
/// leitura de senha: cada revelação ou cópia pede nova autenticação.
#[derive(Debug)]
pub struct LocalAuthGrant {
    _private: (),
}

impl LocalAuthGrant {
    /// Só deve ser chamado no retorno bem-sucedido de `LAContext.evaluatePolicy`.
    pub(crate) fn after_successful_local_authentication() -> Self {
        Self { _private: () }
    }
}

/// Cofre de logins: valida o formulário, guarda no backend e mantém em memória quais contas
/// têm login salvo (para a sidebar, sem consultar o Keychain a cada redesenho).
pub struct LoginVault {
    store: Arc<dyn GameLoginStore>,
    accounts_with_login: HashSet<Uuid>,
}

impl LoginVault {
    pub fn new(store: Arc<dyn GameLoginStore>) -> Self {
        Self {
            store,
            accounts_with_login: HashSet::new(),
        }
    }

    /// Recalcula quais das contas informadas têm login salvo (só atributos, sem senha).
    pub fn refresh_index(
        &mut self,
        account_ids: impl IntoIterator<Item = Uuid>,
    ) -> Result<(), LoginVaultError> {
        let mut found = HashSet::new();
        for account_id in account_ids {
            if self.store.details(account_id)?.is_some() {
                found.insert(account_id);
            }
        }
        self.accounts_with_login = found;
        Ok(())
    }

    pub fn has_login(&self, account_id: Uuid) -> bool {
        self.accounts_with_login.contains(&account_id)
    }

    pub fn details(&self, account_id: Uuid) -> Result<Option<GameLoginDetails>, LoginVaultError> {
        Ok(self.store.details(account_id)?)
    }

    /// Cria ou edita o login da conta. Senha vazia no formulário mantém a senha salva;
    /// um login novo exige senha.
    pub fn save(
        &mut self,
        account_id: Uuid,
        draft: &GameLoginDraft,
    ) -> Result<GameLoginDetails, LoginVaultError> {
        let (details, password) = draft.validate()?;
        if password.is_none() && self.store.details(account_id)?.is_none() {
            return Err(LoginVaultError::PasswordRequired);
        }
        self.store.save(account_id, &details, password)?;
        self.accounts_with_login.insert(account_id);
        Ok(details)
    }

    /// Lê a senha para revelar ou copiar. Exige autenticação local recém-concluída.
    pub fn reveal_password(
        &self,
        account_id: Uuid,
        _grant: LocalAuthGrant,
    ) -> Result<RevealedPassword, LoginVaultError> {
        self.store
            .password(account_id)?
            .ok_or(LoginVaultError::NotFound)
    }

    /// Exclui o login da conta (idempotente).
    pub fn delete(&mut self, account_id: Uuid) -> Result<(), LoginVaultError> {
        self.store.delete(account_id)?;
        self.accounts_with_login.remove(&account_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::hub::HubManager;
    use crate::model::{NewSessionEvent, SessionEventKind};

    const SECRET_USERNAME: &str = "farmer.idlehub.teste@example.com";
    const SECRET_PASSWORD: &str = "S3nh@-Secreta-Do-Cofre-9f2c";
    const SECRET_NOTE: &str = "PIN de recuperacao 4471-cofre";

    fn vault() -> LoginVault {
        LoginVault::new(Arc::new(InMemoryGameLoginStore::default()))
    }

    fn draft(username: &str, password: &str, note: &str) -> GameLoginDraft {
        GameLoginDraft {
            username: username.to_string(),
            password: password.to_string(),
            note: note.to_string(),
        }
    }

    fn grant() -> LocalAuthGrant {
        LocalAuthGrant::after_successful_local_authentication()
    }

    #[test]
    fn save_read_edit_and_delete_cycle() {
        let mut vault = vault();
        let account = Uuid::new_v4();
        let other = Uuid::new_v4();
        assert!(!vault.has_login(account));
        assert_eq!(vault.details(account).unwrap(), None);

        let saved = vault
            .save(account, &draft("  jogador1 ", "senha-1", " nota "))
            .unwrap();
        assert_eq!(saved.username, "jogador1");
        assert_eq!(saved.note.as_deref(), Some("nota"));
        assert!(vault.has_login(account));
        assert!(!vault.has_login(other));
        assert_eq!(vault.details(account).unwrap(), Some(saved));
        assert_eq!(
            vault.reveal_password(account, grant()).unwrap().expose(),
            "senha-1"
        );

        // Editar sem digitar senha mantém a senha salva e remove a nota vazia.
        let edited = vault.save(account, &draft("jogador1-alt", "", "")).unwrap();
        assert_eq!(edited.username, "jogador1-alt");
        assert_eq!(edited.note, None);
        assert_eq!(
            vault.reveal_password(account, grant()).unwrap().expose(),
            "senha-1"
        );

        vault
            .save(account, &draft("jogador1-alt", "senha-2", ""))
            .unwrap();
        assert_eq!(
            vault.reveal_password(account, grant()).unwrap().expose(),
            "senha-2"
        );

        vault.delete(account).unwrap();
        assert!(!vault.has_login(account));
        assert_eq!(vault.details(account).unwrap(), None);
        assert_eq!(
            vault.reveal_password(account, grant()).unwrap_err(),
            LoginVaultError::NotFound
        );
        // Excluir de novo é idempotente.
        vault.delete(account).unwrap();
    }

    #[test]
    fn new_login_requires_password_and_valid_fields() {
        let mut vault = vault();
        let account = Uuid::new_v4();
        assert_eq!(
            vault.save(account, &draft("jogador", "", "")).unwrap_err(),
            LoginVaultError::PasswordRequired
        );
        assert!(!vault.has_login(account));

        let invalid = [
            draft("   ", "x", ""),
            draft("a\u{7}b", "x", ""),
            draft("ok", "linha\nquebrada", ""),
            draft(&"u".repeat(MAX_USERNAME_LEN + 1), "x", ""),
            draft("ok", &"p".repeat(MAX_PASSWORD_LEN + 1), ""),
            draft("ok", "x", &"n".repeat(MAX_NOTE_LEN + 1)),
            draft("ok", "x", "nota\u{0}"),
        ];
        for item in &invalid {
            assert!(matches!(
                vault.save(account, item),
                Err(LoginVaultError::InvalidInput(_))
            ));
        }
        assert!(!vault.has_login(account));

        // Senhas mantêm espaços nas pontas; notas aceitam quebra de linha.
        vault.save(account, &draft("ok", " p w ", "a\nb")).unwrap();
        assert_eq!(
            vault.reveal_password(account, grant()).unwrap().expose(),
            " p w "
        );
    }

    #[test]
    fn refresh_index_reflects_store_contents() {
        let store = Arc::new(InMemoryGameLoginStore::default());
        let with_login = Uuid::new_v4();
        let without_login = Uuid::new_v4();
        store
            .save(
                with_login,
                &GameLoginDetails {
                    username: "u".into(),
                    note: None,
                },
                Some("p"),
            )
            .unwrap();

        let mut vault = LoginVault::new(store);
        assert!(!vault.has_login(with_login));
        vault.refresh_index([with_login, without_login]).unwrap();
        assert!(vault.has_login(with_login));
        assert!(!vault.has_login(without_login));
    }

    #[test]
    fn secrets_never_appear_in_debug_or_error_output() {
        let mut vault = vault();
        let account = Uuid::new_v4();
        let form = draft(SECRET_USERNAME, SECRET_PASSWORD, SECRET_NOTE);
        let details = vault.save(account, &form).unwrap();
        let revealed = vault.reveal_password(account, grant()).unwrap();

        let invalid_password = format!("{SECRET_PASSWORD}\n");
        let errors = [
            vault
                .save(account, &draft(SECRET_USERNAME, &invalid_password, ""))
                .unwrap_err(),
            vault
                .save(Uuid::new_v4(), &draft(SECRET_USERNAME, "", SECRET_NOTE))
                .unwrap_err(),
            LoginVaultError::NotFound,
        ];

        let mut rendered = vec![
            format!("{form:?}"),
            format!("{details:?}"),
            format!("{revealed:?}"),
        ];
        for err in &errors {
            rendered.push(format!("{err}"));
            rendered.push(format!("{err:?}"));
        }
        for text in rendered {
            for secret in [SECRET_USERNAME, SECRET_PASSWORD, SECRET_NOTE] {
                assert!(!text.contains(secret), "segredo vazou em: {text}");
            }
        }
    }

    fn temp_db_path() -> PathBuf {
        std::env::temp_dir()
            .join(format!("idle-hub-cofre-{}", Uuid::new_v4().simple()))
            .join("idle-hub.sqlite3")
    }

    fn sqlite_files_bytes(db_path: &Path) -> Vec<u8> {
        let mut bytes = Vec::new();
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let path = PathBuf::from(format!("{}{suffix}", db_path.display()));
            if let Ok(content) = fs::read(&path) {
                bytes.extend(content);
            }
        }
        bytes
    }

    fn contains_bytes(haystack: &[u8], needle: &str) -> bool {
        haystack
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    }

    #[test]
    fn vault_cycle_leaves_no_secret_in_sqlite_files() {
        let db_path = temp_db_path();
        let mut vault = vault();
        {
            let mut hub = HubManager::open(&db_path).unwrap();
            let (_, account) = hub
                .open_new_tab("https://example.com/jogo", Some("Jogo"), Some("Principal"))
                .unwrap();
            let (_, second) = hub
                .open_new_tab("https://example.com/jogo", Some("Jogo"), Some("Farm"))
                .unwrap();

            vault
                .save(
                    account.id,
                    &draft(SECRET_USERNAME, SECRET_PASSWORD, SECRET_NOTE),
                )
                .unwrap();
            vault
                .save(second.id, &draft(SECRET_USERNAME, SECRET_PASSWORD, ""))
                .unwrap();
            vault
                .save(account.id, &draft(SECRET_USERNAME, "", SECRET_NOTE))
                .unwrap();
            let _ = vault.reveal_password(account.id, grant()).unwrap();

            // Uso normal do hub em volta do cofre: seleção, histórico, encerramento.
            hub.select_account(account.id).unwrap();
            hub.record_session_event(&NewSessionEvent {
                account_id: account.id,
                game_name: "Jogo".into(),
                account_name: account.account_name.clone(),
                data_store_uuid: account.data_store_uuid,
                event_kind: SessionEventKind::LoginRequired,
                detail: "Login necessário".into(),
                attempt_number: None,
                max_attempts: None,
                backoff_ms: None,
                created_at: 1_700_000_000,
            })
            .unwrap();
            hub.close_session(second.id).unwrap();

            // Exclusão coerente: o login sai do cofre antes da conta sair do SQLite.
            vault.delete(second.id).unwrap();
            hub.delete_account(second.id).unwrap();
            assert!(!vault.has_login(second.id));
            assert!(vault.has_login(account.id));
        }

        let bytes = sqlite_files_bytes(&db_path);
        assert!(!bytes.is_empty(), "banco SQLite não foi gravado");
        assert!(
            contains_bytes(&bytes, "Principal"),
            "sanidade: nome da conta"
        );
        for secret in [SECRET_USERNAME, SECRET_PASSWORD, SECRET_NOTE] {
            assert!(
                !contains_bytes(&bytes, secret),
                "segredo do cofre encontrado nos arquivos SQLite"
            );
        }

        if let Some(dir) = db_path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
