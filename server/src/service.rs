use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use tracing::error;
use uuid::Uuid;

use crate::crypto::{
    canonicalize_recovery_code, compute_pkce_s256_challenge, constant_time_eq,
    generate_device_auth_code, generate_device_token, generate_opaque_token,
    generate_recovery_code, hash_device_auth_code, hash_device_token, hash_session_token,
    is_valid_device_token_format, CryptoError, CryptoService,
};
use crate::db::{
    self, AccountOverview, DbError, ExchangeDeviceLinkDbOutcome, LinkedDeviceRecord, SessionUser,
    UserRecord,
};
use crate::rate_limit::{RateLimitExceeded, RateLimiter};
use crate::validation::{
    normalize_and_validate_email, sanitize_device_name, validate_device_auth_code,
    validate_link_state, validate_loopback_redirect_uri, validate_password_confirmation,
    validate_password_nist, validate_pkce_challenge, validate_pkce_method, validate_pkce_verifier,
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

#[derive(Debug, Clone, Serialize)]
pub struct PublicDevice {
    pub id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub status: &'static str,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

impl From<LinkedDeviceRecord> for PublicDevice {
    fn from(device: LinkedDeviceRecord) -> Self {
        Self {
            id: device.id,
            device_name: device.device_name,
            platform: device.platform,
            status: if device.revoked_at.is_some() {
                "revoked"
            } else {
                "active"
            },
            created_at: device.created_at,
            last_seen_at: device.last_seen_at,
            revoked_at: device.revoked_at,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartDeviceLinkOutcome {
    pub request_id: Uuid,
    pub state: String,
    pub device_name: String,
    pub authorization_url: String,
    pub expires_at: DateTime<Utc>,
    pub expires_in_seconds: u64,
}

#[derive(Debug, Clone)]
pub struct PendingDeviceLinkView {
    pub request_id: Uuid,
    pub state: String,
    pub device_name: String,
    pub redirect_uri: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct DeviceLinkDecisionOutcome {
    pub redirect_url: String,
}

#[derive(Debug, Clone)]
pub struct ExchangeDeviceLinkOutcome {
    pub device: PublicDevice,
    pub user: PublicUser,
    pub device_token: String,
}

#[derive(Debug, Clone)]
pub enum DeviceTokenAuth {
    Active {
        device: PublicDevice,
        user: PublicUser,
    },
    Revoked {
        device_id: Uuid,
        revoked_at: DateTime<Utc>,
    },
    Invalid,
}

#[derive(Debug)]
pub enum AuthError {
    Validation(ValidationError),
    EmailAlreadyExists,
    InvalidCredentials,
    InvalidRecoveryCode,
    DeviceLinkNotFoundOrInvalid,
    DeviceLinkExpired,
    DeviceLinkAlreadyUsed,
    DeviceLinkDenied,
    DeviceNotFound,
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
            Self::DeviceLinkNotFoundOrInvalid => "invalid_device_link",
            Self::DeviceLinkExpired => "device_link_expired",
            Self::DeviceLinkAlreadyUsed => "device_link_already_used",
            Self::DeviceLinkDenied => "device_link_denied",
            Self::DeviceNotFound => "device_not_found",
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
            Self::DeviceLinkNotFoundOrInvalid => {
                "Solicitação ou código de vínculo inválido para esta tentativa do app."
                    .to_string()
            }
            Self::DeviceLinkExpired => {
                "Esta solicitação de vínculo expirou. Inicie um novo vínculo pelo Idle Hub no Mac."
                    .to_string()
            }
            Self::DeviceLinkAlreadyUsed => {
                "Este código de vínculo já foi utilizado. Inicie uma nova tentativa pelo Idle Hub no Mac."
                    .to_string()
            }
            Self::DeviceLinkDenied => {
                "A solicitação de vínculo foi recusada no navegador.".to_string()
            }
            Self::DeviceNotFound => "Dispositivo não encontrado nesta conta.".to_string(),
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
    device_link_request_ttl: Duration,
    device_link_code_ttl: Duration,
    public_base_url: Arc<str>,
}

impl AuthService {
    pub fn new(
        pool: PgPool,
        crypto: Arc<CryptoService>,
        rate_limiter: Arc<RateLimiter>,
        session_ttl: Duration,
        device_link_request_ttl: Duration,
        device_link_code_ttl: Duration,
        public_base_url: String,
    ) -> Self {
        Self {
            pool,
            crypto,
            rate_limiter,
            session_ttl,
            device_link_request_ttl,
            device_link_code_ttl,
            public_base_url: Arc::from(public_base_url),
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

    pub async fn start_device_link(
        &self,
        client_ip: IpAddr,
        code_challenge: &str,
        code_challenge_method: &str,
        state: &str,
        redirect_uri: &str,
        device_name: Option<&str>,
    ) -> Result<StartDeviceLinkOutcome, AuthError> {
        self.rate_limiter
            .check_and_record_device_link_start(client_ip)?;

        validate_pkce_method(code_challenge_method)?;
        let validated_challenge = validate_pkce_challenge(code_challenge)?;
        let validated_state = validate_link_state(state)?;
        let validated_redirect_uri = validate_loopback_redirect_uri(redirect_uri)?;
        let sanitized_device_name = sanitize_device_name(device_name);
        let expires_at = self.next_expiry(self.device_link_request_ttl)?;

        let rec = db::create_device_link_request(
            &self.pool,
            &validated_state,
            &validated_challenge,
            &validated_redirect_uri,
            &sanitized_device_name,
            expires_at,
        )
        .await?;

        let authorization_url = format!(
            "{}/vincular?request_id={}&state={}",
            self.public_base_url, rec.id, rec.state
        );

        Ok(StartDeviceLinkOutcome {
            request_id: rec.id,
            state: rec.state,
            device_name: rec.device_name,
            authorization_url,
            expires_at: rec.expires_at,
            expires_in_seconds: self.device_link_request_ttl.as_secs(),
        })
    }

    pub async fn inspect_pending_device_link(
        &self,
        request_id: Uuid,
        expected_state: &str,
    ) -> Result<PendingDeviceLinkView, AuthError> {
        let validated_state = validate_link_state(expected_state)
            .map_err(|_| AuthError::DeviceLinkNotFoundOrInvalid)?;
        let Some(rec) = db::find_device_link_request(&self.pool, request_id).await? else {
            return Err(AuthError::DeviceLinkNotFoundOrInvalid);
        };
        if !constant_time_eq(&rec.state, &validated_state) {
            return Err(AuthError::DeviceLinkNotFoundOrInvalid);
        }
        if rec.denied_at.is_some() {
            return Err(AuthError::DeviceLinkDenied);
        }
        if rec.consumed_at.is_some() || rec.approved_at.is_some() {
            return Err(AuthError::DeviceLinkAlreadyUsed);
        }
        if rec.expires_at <= Utc::now() {
            return Err(AuthError::DeviceLinkExpired);
        }

        Ok(PendingDeviceLinkView {
            request_id: rec.id,
            state: rec.state,
            device_name: rec.device_name,
            redirect_uri: rec.redirect_uri,
            created_at: rec.created_at,
            expires_at: rec.expires_at,
        })
    }

    pub async fn approve_device_link(
        &self,
        user_id: Uuid,
        request_id: Uuid,
        expected_state: &str,
        device_name_override: Option<&str>,
    ) -> Result<DeviceLinkDecisionOutcome, AuthError> {
        let pending = self
            .inspect_pending_device_link(request_id, expected_state)
            .await?;
        let final_name = match device_name_override {
            Some(raw) if !raw.trim().is_empty() => sanitize_device_name(Some(raw)),
            _ => pending.device_name,
        };

        let raw_auth_code = generate_device_auth_code();
        let auth_code_hash = hash_device_auth_code(&raw_auth_code);
        let code_deadline = self.next_expiry(self.device_link_code_ttl)?;
        let code_expires_at = code_deadline.min(pending.expires_at);

        let Some(approved) = db::approve_device_link_request_atomically(
            &self.pool,
            request_id,
            user_id,
            &pending.state,
            &auth_code_hash,
            code_expires_at,
            &final_name,
        )
        .await?
        else {
            return Err(self
                .classify_inactive_link_request(request_id, &pending.state)
                .await?);
        };

        let redirect_url = format!(
            "{}?code={}&state={}&request_id={}",
            approved.redirect_uri, raw_auth_code, approved.state, approved.id
        );
        Ok(DeviceLinkDecisionOutcome { redirect_url })
    }

    pub async fn deny_device_link(
        &self,
        request_id: Uuid,
        expected_state: &str,
    ) -> Result<DeviceLinkDecisionOutcome, AuthError> {
        let pending = self
            .inspect_pending_device_link(request_id, expected_state)
            .await?;

        let Some(denied) =
            db::deny_device_link_request_atomically(&self.pool, request_id, &pending.state).await?
        else {
            return Err(self
                .classify_inactive_link_request(request_id, &pending.state)
                .await?);
        };

        let redirect_url = format!(
            "{}?error=access_denied&state={}&request_id={}",
            denied.redirect_uri, denied.state, denied.id
        );
        Ok(DeviceLinkDecisionOutcome { redirect_url })
    }

    pub async fn exchange_device_link(
        &self,
        client_ip: IpAddr,
        request_id: Uuid,
        raw_code: &str,
        state: &str,
        code_verifier: &str,
        device_name_override: Option<&str>,
    ) -> Result<ExchangeDeviceLinkOutcome, AuthError> {
        self.rate_limiter
            .check_and_record_device_link_exchange(client_ip, request_id)?;

        let validated_code = validate_device_auth_code(raw_code)?;
        let validated_state = validate_link_state(state)?;
        let validated_verifier = validate_pkce_verifier(code_verifier)?;
        let expected_challenge = compute_pkce_s256_challenge(&validated_verifier);
        let auth_code_hash = hash_device_auth_code(&validated_code);

        let override_name = device_name_override
            .filter(|s| !s.trim().is_empty())
            .map(|s| sanitize_device_name(Some(s)));

        let raw_device_token = generate_device_token();
        let device_token_hash = hash_device_token(&raw_device_token);

        match db::consume_device_link_and_issue_device_atomically(
            &self.pool,
            request_id,
            &auth_code_hash,
            &validated_state,
            &expected_challenge,
            override_name.as_deref(),
            &device_token_hash,
        )
        .await?
        {
            ExchangeDeviceLinkDbOutcome::Issued { device, user } => Ok(ExchangeDeviceLinkOutcome {
                device: PublicDevice::from(*device),
                user: PublicUser::from(*user),
                device_token: raw_device_token,
            }),
            ExchangeDeviceLinkDbOutcome::AlreadyUsed => Err(AuthError::DeviceLinkAlreadyUsed),
            ExchangeDeviceLinkDbOutcome::Expired => Err(AuthError::DeviceLinkExpired),
            ExchangeDeviceLinkDbOutcome::Denied => Err(AuthError::DeviceLinkDenied),
            ExchangeDeviceLinkDbOutcome::Invalid => Err(AuthError::DeviceLinkNotFoundOrInvalid),
        }
    }

    pub async fn authenticate_device_token(
        &self,
        raw_device_token: &str,
    ) -> Result<DeviceTokenAuth, AuthError> {
        if !is_valid_device_token_format(raw_device_token) {
            return Ok(DeviceTokenAuth::Invalid);
        }
        let token_hash = hash_device_token(raw_device_token);
        let Some(rec) = db::find_device_by_token_hash(&self.pool, &token_hash).await? else {
            return Ok(DeviceTokenAuth::Invalid);
        };
        if let Some(revoked_at) = rec.device_revoked_at {
            return Ok(DeviceTokenAuth::Revoked {
                device_id: rec.device_id,
                revoked_at,
            });
        }
        Ok(DeviceTokenAuth::Active {
            device: PublicDevice {
                id: rec.device_id,
                device_name: rec.device_name,
                platform: rec.platform,
                status: "active",
                created_at: rec.device_created_at,
                last_seen_at: rec.device_last_seen_at,
                revoked_at: None,
            },
            user: PublicUser {
                id: rec.user_id,
                email: rec.email,
                created_at: rec.user_created_at,
            },
        })
    }

    pub async fn list_user_devices(&self, user_id: Uuid) -> Result<Vec<PublicDevice>, AuthError> {
        let records = db::list_user_devices(&self.pool, user_id).await?;
        Ok(records.into_iter().map(PublicDevice::from).collect())
    }

    pub async fn revoke_user_device(
        &self,
        user_id: Uuid,
        device_id: Uuid,
    ) -> Result<PublicDevice, AuthError> {
        let Some(record) = db::revoke_user_device(&self.pool, user_id, device_id).await? else {
            return Err(AuthError::DeviceNotFound);
        };
        Ok(PublicDevice::from(record))
    }

    pub async fn revoke_self_device_token(
        &self,
        raw_device_token: &str,
    ) -> Result<Option<PublicDevice>, AuthError> {
        if !is_valid_device_token_format(raw_device_token) {
            return Ok(None);
        }
        let token_hash = hash_device_token(raw_device_token);
        let updated = db::revoke_device_by_token_hash(&self.pool, &token_hash).await?;
        Ok(updated.map(PublicDevice::from))
    }

    async fn classify_inactive_link_request(
        &self,
        request_id: Uuid,
        expected_state: &str,
    ) -> Result<AuthError, AuthError> {
        let Some(rec) = db::find_device_link_request(&self.pool, request_id).await? else {
            return Ok(AuthError::DeviceLinkNotFoundOrInvalid);
        };
        if !constant_time_eq(&rec.state, expected_state) {
            return Ok(AuthError::DeviceLinkNotFoundOrInvalid);
        }
        if rec.denied_at.is_some() {
            return Ok(AuthError::DeviceLinkDenied);
        }
        if rec.approved_at.is_some() || rec.consumed_at.is_some() {
            return Ok(AuthError::DeviceLinkAlreadyUsed);
        }
        if rec.expires_at <= Utc::now() {
            return Ok(AuthError::DeviceLinkExpired);
        }
        Ok(AuthError::DeviceLinkNotFoundOrInvalid)
    }

    fn next_session_expiry(&self) -> Result<DateTime<Utc>, AuthError> {
        self.next_expiry(self.session_ttl)
    }

    fn next_expiry(&self, ttl: Duration) -> Result<DateTime<Utc>, AuthError> {
        let delta = chrono::Duration::from_std(ttl).map_err(|err| {
            error!("duração inválida: {err}");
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
