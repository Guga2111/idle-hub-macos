use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use tracing::error;
use uuid::Uuid;

use crate::crypto::{
    canonicalize_recovery_code, generate_opaque_token, generate_recovery_code, hash_session_token,
    CryptoError, CryptoService,
};
use crate::db::{self, AccountOverview, DbError, SessionUser, UserRecord};
use crate::rate_limit::{RateLimitExceeded, RateLimiter};
use crate::validation::{
    normalize_and_validate_email, validate_password_confirmation, validate_password_nist,
    ValidationError,
};

const MAX_USER_AGENT_LEN: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct PublicUser {
    pub id: Uuid,
    pub email: String,
    pub created_at: DateTime<Utc>,
}

impl From<UserRecord> for PublicUser {
    fn from(user: UserRecord) -> Self {
        Self {
            id: user.id,
            email: user.email,
            created_at: user.created_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RegisterOutcome {
    pub user: PublicUser,
    pub recovery_code: String,
    pub session_token: String,
}

#[derive(Debug, Clone)]
pub struct LoginOutcome {
    pub user: PublicUser,
    pub session_token: String,
}

#[derive(Debug, Clone)]
pub struct RecoverOutcome {
    pub new_recovery_code: String,
    pub sessions_revoked: u64,
}

#[derive(Debug)]
pub enum AuthError {
    Validation(ValidationError),
    EmailAlreadyExists,
    InvalidCredentials,
    InvalidRecoveryCode,
    RateLimited(RateLimitExceeded),
    Internal,
}

impl AuthError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(err) => err.code(),
            Self::EmailAlreadyExists => "email_already_exists",
            Self::InvalidCredentials => "invalid_credentials",
            Self::InvalidRecoveryCode => "invalid_recovery_code",
            Self::RateLimited(_) => "rate_limited",
            Self::Internal => "internal_error",
        }
    }

    pub fn user_message(&self) -> String {
        match self {
            Self::Validation(err) => err.message().to_string(),
            Self::EmailAlreadyExists => {
                "Já existe uma conta cadastrada com este e-mail. Entre com sua senha ou use a recuperação de conta."
                    .to_string()
            }
            Self::InvalidCredentials => "E-mail ou senha inválidos.".to_string(),
            Self::InvalidRecoveryCode => {
                "E-mail ou código de recuperação inválido ou já utilizado.".to_string()
            }
            Self::RateLimited(exceeded) => format!(
                "Muitas tentativas em pouco tempo. Aguarde {} segundos antes de tentar novamente.",
                exceeded.retry_after_secs
            ),
            Self::Internal => {
                "Erro interno ao processar sua solicitação. Tente novamente em instantes."
                    .to_string()
            }
        }
    }
}

impl From<ValidationError> for AuthError {
    fn from(err: ValidationError) -> Self {
        Self::Validation(err)
    }
}

impl From<RateLimitExceeded> for AuthError {
    fn from(err: RateLimitExceeded) -> Self {
        Self::RateLimited(err)
    }
}

impl From<CryptoError> for AuthError {
    fn from(err: CryptoError) -> Self {
        error!("erro criptográfico: {err}");
        Self::Internal
    }
}

impl From<DbError> for AuthError {
    fn from(err: DbError) -> Self {
        match err {
            DbError::EmailAlreadyExists => Self::EmailAlreadyExists,
            DbError::Sqlx(sqlx_err) => {
                error!("erro de banco de dados: {sqlx_err}");
                Self::Internal
            }
        }
    }
}

#[derive(Clone)]
pub struct AuthService {
    pool: PgPool,
    crypto: Arc<CryptoService>,
    rate_limiter: Arc<RateLimiter>,
    session_ttl: Duration,
}

impl AuthService {
    pub fn new(
        pool: PgPool,
        crypto: Arc<CryptoService>,
        rate_limiter: Arc<RateLimiter>,
        session_ttl: Duration,
    ) -> Self {
        Self {
            pool,
            crypto,
            rate_limiter,
            session_ttl,
        }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub fn session_ttl(&self) -> Duration {
        self.session_ttl
    }

    pub async fn register(
        &self,
        client_ip: IpAddr,
        raw_email: &str,
        password: &str,
        password_confirmation: Option<&str>,
        user_agent: Option<&str>,
    ) -> Result<RegisterOutcome, AuthError> {
        self.rate_limiter.check_and_record_register(client_ip)?;

        let normalized_email = normalize_and_validate_email(raw_email)?;
        if let Some(confirm) = password_confirmation {
            validate_password_confirmation(password, confirm)?;
        }
        validate_password_nist(password, &normalized_email)?;

        let password_hash = self.crypto.hash_password(password.to_string()).await?;
        let (display_code, canonical_code) = generate_recovery_code();
        let recovery_code_hash = self.crypto.hash_recovery_code(canonical_code).await?;

        let raw_session_token = generate_opaque_token();
        let session_token_hash = hash_session_token(&raw_session_token);
        let session_expires_at = self.next_session_expiry()?;
        let sanitized_ua = sanitize_user_agent(user_agent);

        let user = db::create_user_with_recovery_and_session(
            &self.pool,
            &normalized_email,
            &password_hash,
            &recovery_code_hash,
            &session_token_hash,
            sanitized_ua.as_deref(),
            session_expires_at,
        )
        .await?;

        Ok(RegisterOutcome {
            user: PublicUser::from(user),
            recovery_code: display_code,
            session_token: raw_session_token,
        })
    }

    pub async fn login(
        &self,
        client_ip: IpAddr,
        raw_email: &str,
        password: &str,
        user_agent: Option<&str>,
    ) -> Result<LoginOutcome, AuthError> {
        let email_key = raw_email.trim().to_lowercase();
        self.rate_limiter
            .check_and_record_login_attempt(client_ip, &email_key)?;

        if email_key.is_empty() || password.is_empty() {
            if !email_key.is_empty() {
                self.rate_limiter.record_login_failure(&email_key);
            }
            return Err(AuthError::InvalidCredentials);
        }

        let normalized_email = match normalize_and_validate_email(raw_email) {
            Ok(email) => email,
            Err(_) => {
                self.crypto.verify_dummy(password.to_string()).await?;
                self.rate_limiter.record_login_failure(&email_key);
                return Err(AuthError::InvalidCredentials);
            }
        };

        let Some(user) = db::find_user_by_email(&self.pool, &normalized_email).await? else {
            self.crypto.verify_dummy(password.to_string()).await?;
            self.rate_limiter.record_login_failure(&normalized_email);
            return Err(AuthError::InvalidCredentials);
        };

        let password_ok = self
            .crypto
            .verify_password(password.to_string(), user.password_hash.clone())
            .await?;

        if !password_ok {
            self.rate_limiter.record_login_failure(&normalized_email);
            return Err(AuthError::InvalidCredentials);
        }

        self.rate_limiter.reset_login_email(&normalized_email);

        let raw_session_token = generate_opaque_token();
        let session_token_hash = hash_session_token(&raw_session_token);
        let session_expires_at = self.next_session_expiry()?;
        let sanitized_ua = sanitize_user_agent(user_agent);

        db::create_session(
            &self.pool,
            user.id,
            &session_token_hash,
            sanitized_ua.as_deref(),
            session_expires_at,
        )
        .await?;

        Ok(LoginOutcome {
            user: PublicUser::from(user),
            session_token: raw_session_token,
        })
    }

    pub async fn recover(
        &self,
        client_ip: IpAddr,
        raw_email: &str,
        raw_recovery_code: &str,
        new_password: &str,
        new_password_confirmation: Option<&str>,
    ) -> Result<RecoverOutcome, AuthError> {
        let email_key = raw_email.trim().to_lowercase();
        // Limita tentativas antes de qualquer operação cara de hash ou consulta ao banco.
        self.rate_limiter
            .check_and_record_recovery_attempt(client_ip, &email_key)?;

        if email_key.is_empty() {
            return Err(AuthError::Validation(ValidationError::InvalidEmail(
                "Informe um e-mail.",
            )));
        }

        let normalized_email = normalize_and_validate_email(raw_email)?;
        if let Some(confirm) = new_password_confirmation {
            validate_password_confirmation(new_password, confirm)?;
        }
        validate_password_nist(new_password, &normalized_email)?;

        let canonical_code = match canonicalize_recovery_code(raw_recovery_code) {
            Ok(code) => code,
            Err(_) => {
                self.crypto
                    .verify_dummy(raw_recovery_code.to_string())
                    .await?;
                return Err(AuthError::InvalidRecoveryCode);
            }
        };

        let Some(active_code) =
            db::find_active_recovery_code_by_email(&self.pool, &normalized_email).await?
        else {
            self.crypto.verify_dummy(canonical_code).await?;
            return Err(AuthError::InvalidRecoveryCode);
        };

        let code_matches = self
            .crypto
            .verify_recovery_code(canonical_code, active_code.code_hash)
            .await?;

        if !code_matches {
            return Err(AuthError::InvalidRecoveryCode);
        }

        // Pré-calcula os novos hashes Argon2id fora da transação SQL para manter o lock
        // da linha no PostgreSQL mínimo e evitar contenção no pool sob concorrência.
        let new_password_hash = self.crypto.hash_password(new_password.to_string()).await?;
        let (new_display_code, new_canonical_code) = generate_recovery_code();
        let new_recovery_code_hash = self.crypto.hash_recovery_code(new_canonical_code).await?;

        let Some(sessions_revoked) = db::consume_recovery_code_and_rotate_atomically(
            &self.pool,
            active_code.user_id,
            active_code.id,
            &new_password_hash,
            &new_recovery_code_hash,
        )
        .await?
        else {
            return Err(AuthError::InvalidRecoveryCode);
        };

        // Limpa eventual bloqueio por tentativas antigas de login após redefinição bem-sucedida.
        self.rate_limiter.reset_login_email(&normalized_email);

        Ok(RecoverOutcome {
            new_recovery_code: new_display_code,
            sessions_revoked,
        })
    }

    pub async fn authenticate_session(
        &self,
        raw_session_token: &str,
    ) -> Result<Option<SessionUser>, AuthError> {
        if raw_session_token.len() != 64
            || !raw_session_token.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Ok(None);
        }
        let token_hash = hash_session_token(raw_session_token);
        let session = db::find_active_session_by_token_hash(&self.pool, &token_hash).await?;
        Ok(session)
    }

    pub async fn account_overview(&self, user_id: Uuid) -> Result<AccountOverview, AuthError> {
        Ok(db::account_overview(&self.pool, user_id).await?)
    }

    pub async fn logout(&self, raw_session_token: &str) -> Result<bool, AuthError> {
        if raw_session_token.is_empty() {
            return Ok(false);
        }
        let token_hash = hash_session_token(raw_session_token);
        Ok(db::revoke_session_by_token_hash(&self.pool, &token_hash).await?)
    }

    fn next_session_expiry(&self) -> Result<DateTime<Utc>, AuthError> {
        let delta = chrono::Duration::from_std(self.session_ttl).map_err(|err| {
            error!("duração de sessão inválida: {err}");
            AuthError::Internal
        })?;
        Ok(Utc::now() + delta)
    }
}

fn sanitize_user_agent(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_USER_AGENT_LEN)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}
