use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::postgres::{PgDatabaseError, PgPoolOptions};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::crypto::constant_time_eq;

#[derive(Debug)]
pub enum DbError {
    EmailAlreadyExists,
    Sqlx(sqlx::Error),
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmailAlreadyExists => f.write_str("e-mail já cadastrado"),
            Self::Sqlx(err) => write!(f, "erro no banco de dados: {err}"),
        }
    }
}

impl std::error::Error for DbError {}

impl From<sqlx::Error> for DbError {
    fn from(err: sqlx::Error) -> Self {
        Self::Sqlx(err)
    }
}

#[derive(Debug, Clone, FromRow)]
pub struct UserRecord {
    pub id: Uuid,
    pub email: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct ActiveRecoveryCode {
    pub id: Uuid,
    pub user_id: Uuid,
    pub code_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow)]
pub struct SessionUser {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub user_created_at: DateTime<Utc>,
    pub session_created_at: DateTime<Utc>,
    pub session_expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct AccountOverview {
    pub active_sessions: i64,
    pub active_devices: i64,
    pub recovery_code_created_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct DeviceLinkRequestRecord {
    pub id: Uuid,
    pub state: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub redirect_uri: String,
    pub device_name: String,
    pub platform: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub approved_by_user_id: Option<Uuid>,
    pub approved_at: Option<DateTime<Utc>>,
    pub auth_code_hash: Option<String>,
    pub code_expires_at: Option<DateTime<Utc>>,
    pub consumed_at: Option<DateTime<Utc>>,
    pub denied_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct ApprovedDeviceLinkRow {
    pub id: Uuid,
    pub redirect_uri: String,
    pub state: String,
    pub device_name: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct LinkedDeviceRecord {
    pub id: Uuid,
    pub user_id: Uuid,
    pub link_request_id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct DeviceAuthRecord {
    pub device_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub user_created_at: DateTime<Utc>,
    pub device_name: String,
    pub platform: String,
    pub device_created_at: DateTime<Utc>,
    pub device_last_seen_at: DateTime<Utc>,
    pub device_revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub enum ExchangeDeviceLinkDbOutcome {
    Issued {
        device: Box<LinkedDeviceRecord>,
        user: Box<UserRecord>,
    },
    AlreadyUsed,
    Expired,
    Denied,
    Invalid,
}

pub async fn create_pool(database_url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(database_url)
        .await
}

pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

pub async fn check_health(pool: &PgPool) -> Result<(), String> {
    tokio::time::timeout(
        Duration::from_secs(2),
        sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(pool),
    )
    .await
    .map_err(|_| "tempo limite excedido ao consultar o PostgreSQL".to_string())?
    .map(|_| ())
    .map_err(|err| format!("falha ao consultar o PostgreSQL: {err}"))
}

pub async fn create_user_with_recovery_and_session(
    pool: &PgPool,
    normalized_email: &str,
    password_hash: &str,
    recovery_code_hash: &str,
    session_token_hash: &str,
    user_agent: Option<&str>,
    session_expires_at: DateTime<Utc>,
) -> Result<UserRecord, DbError> {
    let mut tx = pool.begin().await?;
    let user_id = Uuid::new_v4();
    let recovery_code_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();

    let user = sqlx::query_as::<_, UserRecord>(
        r#"
        INSERT INTO users (id, email, password_hash)
        VALUES ($1, $2, $3)
        RETURNING id, email, password_hash, created_at, updated_at
        "#,
    )
    .bind(user_id)
    .bind(normalized_email)
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_unique_email_error)?;

    sqlx::query(
        r#"
        INSERT INTO recovery_codes (id, user_id, code_hash)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(recovery_code_id)
    .bind(user.id)
    .bind(recovery_code_hash)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        r#"
        INSERT INTO web_sessions (id, user_id, token_hash, user_agent, expires_at)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
    .bind(session_id)
    .bind(user.id)
    .bind(session_token_hash)
    .bind(user_agent)
    .bind(session_expires_at)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(user)
}

pub async fn find_user_by_email(
    pool: &PgPool,
    normalized_email: &str,
) -> Result<Option<UserRecord>, DbError> {
    let user = sqlx::query_as::<_, UserRecord>(
        r#"
        SELECT id, email, password_hash, created_at, updated_at
        FROM users
        WHERE email = $1
        "#,
    )
    .bind(normalized_email)
    .fetch_optional(pool)
    .await?;
    Ok(user)
}

pub async fn create_session(
    pool: &PgPool,
    user_id: Uuid,
    session_token_hash: &str,
    user_agent: Option<&str>,
    session_expires_at: DateTime<Utc>,
) -> Result<Uuid, DbError> {
    let session_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO web_sessions (id, user_id, token_hash, user_agent, expires_at)
        VALUES ($1, $2, $3, $4, $5)
        "#,
    )
    .bind(session_id)
    .bind(user_id)
    .bind(session_token_hash)
    .bind(user_agent)
    .bind(session_expires_at)
    .execute(pool)
    .await?;
    Ok(session_id)
}

pub async fn find_active_session_by_token_hash(
    pool: &PgPool,
    session_token_hash: &str,
) -> Result<Option<SessionUser>, DbError> {
    let session = sqlx::query_as::<_, SessionUser>(
        r#"
        SELECT
            ws.id AS session_id,
            u.id AS user_id,
            u.email AS email,
            u.created_at AS user_created_at,
            ws.created_at AS session_created_at,
            ws.expires_at AS session_expires_at
        FROM web_sessions ws
        INNER JOIN users u ON u.id = ws.user_id
        WHERE ws.token_hash = $1
          AND ws.revoked_at IS NULL
          AND ws.expires_at > NOW()
        "#,
    )
    .bind(session_token_hash)
    .fetch_optional(pool)
    .await?;

    if let Some(ref active) = session {
        let _ = sqlx::query(
            r#"
            UPDATE web_sessions
            SET last_seen_at = NOW()
            WHERE id = $1
              AND last_seen_at < NOW() - INTERVAL '60 seconds'
            "#,
        )
        .bind(active.session_id)
        .execute(pool)
        .await;
    }

    Ok(session)
}

pub async fn revoke_session_by_token_hash(
    pool: &PgPool,
    session_token_hash: &str,
) -> Result<bool, DbError> {
    let result = sqlx::query(
        r#"
        UPDATE web_sessions
        SET revoked_at = NOW()
        WHERE token_hash = $1
          AND revoked_at IS NULL
        "#,
    )
    .bind(session_token_hash)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn account_overview(pool: &PgPool, user_id: Uuid) -> Result<AccountOverview, DbError> {
    let active_sessions: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)::BIGINT
        FROM web_sessions
        WHERE user_id = $1
          AND revoked_at IS NULL
          AND expires_at > NOW()
        "#,
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;

    let active_devices: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)::BIGINT
        FROM linked_devices
        WHERE user_id = $1
          AND revoked_at IS NULL
        "#,
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;

    let recovery_code_created_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        r#"
        SELECT created_at
        FROM recovery_codes
        WHERE user_id = $1
          AND used_at IS NULL
          AND revoked_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    Ok(AccountOverview {
        active_sessions,
        active_devices,
        recovery_code_created_at,
    })
}

pub async fn find_active_recovery_code_by_email(
    pool: &PgPool,
    normalized_email: &str,
) -> Result<Option<ActiveRecoveryCode>, DbError> {
    let code = sqlx::query_as::<_, ActiveRecoveryCode>(
        r#"
        SELECT rc.id, rc.user_id, rc.code_hash, rc.created_at
        FROM recovery_codes rc
        INNER JOIN users u ON u.id = rc.user_id
        WHERE u.email = $1
          AND rc.used_at IS NULL
          AND rc.revoked_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(normalized_email)
    .fetch_optional(pool)
    .await?;
    Ok(code)
}

/// Consome atomicamente o código de recuperação `recovery_code_id`, atualiza a senha,
/// revoga todas as sessões web anteriores e grava o novo código de recuperação substituto.
///
/// Retorna `Ok(None)` caso o código já tenha sido consumido (inclusive por uma requisição
/// concorrente) ou revogado.
pub async fn consume_recovery_code_and_rotate_atomically(
    pool: &PgPool,
    user_id: Uuid,
    recovery_code_id: Uuid,
    new_password_hash: &str,
    new_recovery_code_hash: &str,
) -> Result<Option<u64>, DbError> {
    let mut tx = pool.begin().await?;

    let consumed_id: Option<Uuid> = sqlx::query_scalar(
        r#"
        UPDATE recovery_codes
        SET used_at = NOW()
        WHERE id = $1
          AND user_id = $2
          AND used_at IS NULL
          AND revoked_at IS NULL
        RETURNING id
        "#,
    )
    .bind(recovery_code_id)
    .bind(user_id)
    .fetch_optional(&mut *tx)
    .await?;

    if consumed_id.is_none() {
        tx.rollback().await?;
        return Ok(None);
    }

    sqlx::query(
        r#"
        UPDATE users
        SET password_hash = $1, updated_at = NOW()
        WHERE id = $2
        "#,
    )
    .bind(new_password_hash)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;

    let revoked = sqlx::query(
        r#"
        UPDATE web_sessions
        SET revoked_at = NOW()
        WHERE user_id = $1
          AND revoked_at IS NULL
        "#,
    )
    .bind(user_id)
    .execute(&mut *tx)
    .await?;

    let new_code_id = Uuid::new_v4();
    sqlx::query(
        r#"
        INSERT INTO recovery_codes (id, user_id, code_hash)
        VALUES ($1, $2, $3)
        "#,
    )
    .bind(new_code_id)
    .bind(user_id)
    .bind(new_recovery_code_hash)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(Some(revoked.rows_affected()))
}

pub async fn create_device_link_request(
    pool: &PgPool,
    state: &str,
    code_challenge: &str,
    redirect_uri: &str,
    device_name: &str,
    expires_at: DateTime<Utc>,
) -> Result<DeviceLinkRequestRecord, DbError> {
    let request_id = Uuid::new_v4();
    let rec = sqlx::query_as::<_, DeviceLinkRequestRecord>(
        r#"
        INSERT INTO device_link_requests (
            id, state, code_challenge, code_challenge_method,
            redirect_uri, device_name, platform, expires_at
        )
        VALUES ($1, $2, $3, 'S256', $4, $5, 'macos', $6)
        RETURNING
            id, state, code_challenge, code_challenge_method,
            redirect_uri, device_name, platform, created_at, expires_at,
            approved_by_user_id, approved_at, auth_code_hash,
            code_expires_at, consumed_at, denied_at
        "#,
    )
    .bind(request_id)
    .bind(state)
    .bind(code_challenge)
    .bind(redirect_uri)
    .bind(device_name)
    .bind(expires_at)
    .fetch_one(pool)
    .await?;
    Ok(rec)
}

pub async fn find_device_link_request(
    pool: &PgPool,
    request_id: Uuid,
) -> Result<Option<DeviceLinkRequestRecord>, DbError> {
    let rec = sqlx::query_as::<_, DeviceLinkRequestRecord>(
        r#"
        SELECT
            id, state, code_challenge, code_challenge_method,
            redirect_uri, device_name, platform, created_at, expires_at,
            approved_by_user_id, approved_at, auth_code_hash,
            code_expires_at, consumed_at, denied_at
        FROM device_link_requests
        WHERE id = $1
        "#,
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?;
    Ok(rec)
}

pub async fn approve_device_link_request_atomically(
    pool: &PgPool,
    request_id: Uuid,
    user_id: Uuid,
    expected_state: &str,
    auth_code_hash: &str,
    code_expires_at: DateTime<Utc>,
    device_name: &str,
) -> Result<Option<ApprovedDeviceLinkRow>, DbError> {
    let row = sqlx::query_as::<_, ApprovedDeviceLinkRow>(
        r#"
        UPDATE device_link_requests
        SET approved_by_user_id = $1,
            approved_at = NOW(),
            auth_code_hash = $2,
            code_expires_at = $3,
            device_name = $4
        WHERE id = $5
          AND state = $6
          AND approved_at IS NULL
          AND consumed_at IS NULL
          AND denied_at IS NULL
          AND expires_at > NOW()
        RETURNING id, redirect_uri, state, device_name
        "#,
    )
    .bind(user_id)
    .bind(auth_code_hash)
    .bind(code_expires_at)
    .bind(device_name)
    .bind(request_id)
    .bind(expected_state)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn deny_device_link_request_atomically(
    pool: &PgPool,
    request_id: Uuid,
    expected_state: &str,
) -> Result<Option<ApprovedDeviceLinkRow>, DbError> {
    let row = sqlx::query_as::<_, ApprovedDeviceLinkRow>(
        r#"
        UPDATE device_link_requests
        SET denied_at = NOW()
        WHERE id = $1
          AND state = $2
          AND approved_at IS NULL
          AND consumed_at IS NULL
          AND denied_at IS NULL
          AND expires_at > NOW()
        RETURNING id, redirect_uri, state, device_name
        "#,
    )
    .bind(request_id)
    .bind(expected_state)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Consome atomicamente uma autorização de vínculo aprovada e emite exatamente um
/// dispositivo vinculado (`linked_devices`), garantindo uso único sob concorrência.
#[allow(clippy::too_many_arguments)]
pub async fn consume_device_link_and_issue_device_atomically(
    pool: &PgPool,
    request_id: Uuid,
    auth_code_hash: &str,
    expected_state: &str,
    expected_code_challenge: &str,
    override_device_name: Option<&str>,
    device_token_hash: &str,
) -> Result<ExchangeDeviceLinkDbOutcome, DbError> {
    let mut tx = pool.begin().await?;

    let consumed: Option<(Uuid, String, String)> = sqlx::query_as(
        r#"
        UPDATE device_link_requests
        SET consumed_at = NOW()
        WHERE id = $1
          AND auth_code_hash = $2
          AND state = $3
          AND code_challenge = $4
          AND approved_by_user_id IS NOT NULL
          AND approved_at IS NOT NULL
          AND denied_at IS NULL
          AND consumed_at IS NULL
          AND expires_at > NOW()
          AND code_expires_at > NOW()
        RETURNING approved_by_user_id, device_name, platform
        "#,
    )
    .bind(request_id)
    .bind(auth_code_hash)
    .bind(expected_state)
    .bind(expected_code_challenge)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((user_id, stored_device_name, platform)) = consumed else {
        tx.rollback().await?;
        let Some(existing) = find_device_link_request(pool, request_id).await? else {
            return Ok(ExchangeDeviceLinkDbOutcome::Invalid);
        };
        let state_ok = constant_time_eq(&existing.state, expected_state);
        let challenge_ok = constant_time_eq(&existing.code_challenge, expected_code_challenge);
        if state_ok && challenge_ok {
            if existing.denied_at.is_some() {
                return Ok(ExchangeDeviceLinkDbOutcome::Denied);
            }
            let code_ok = existing
                .auth_code_hash
                .as_deref()
                .is_some_and(|h| constant_time_eq(h, auth_code_hash));
            if code_ok {
                if existing.consumed_at.is_some() {
                    return Ok(ExchangeDeviceLinkDbOutcome::AlreadyUsed);
                }
                let now = Utc::now();
                if existing.expires_at <= now
                    || existing.code_expires_at.is_some_and(|exp| exp <= now)
                {
                    return Ok(ExchangeDeviceLinkDbOutcome::Expired);
                }
            }
        }
        return Ok(ExchangeDeviceLinkDbOutcome::Invalid);
    };

    let user = sqlx::query_as::<_, UserRecord>(
        r#"
        SELECT id, email, password_hash, created_at, updated_at
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await?;

    let device_id = Uuid::new_v4();
    let final_device_name = override_device_name.unwrap_or(&stored_device_name);

    let device = sqlx::query_as::<_, LinkedDeviceRecord>(
        r#"
        INSERT INTO linked_devices (
            id, user_id, link_request_id, device_name, platform, token_hash
        )
        VALUES ($1, $2, $3, $4, $5, $6)
        RETURNING
            id, user_id, link_request_id, device_name, platform,
            created_at, last_seen_at, revoked_at
        "#,
    )
    .bind(device_id)
    .bind(user.id)
    .bind(request_id)
    .bind(final_device_name)
    .bind(&platform)
    .bind(device_token_hash)
    .fetch_one(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(ExchangeDeviceLinkDbOutcome::Issued {
        device: Box::new(device),
        user: Box::new(user),
    })
}

/// Localiza dispositivo por hash do token, retornando inclusive dispositivos revogados
/// para que a API distinga explicitamente vínculo ativo de vínculo revogado.
pub async fn find_device_by_token_hash(
    pool: &PgPool,
    device_token_hash: &str,
) -> Result<Option<DeviceAuthRecord>, DbError> {
    let record = sqlx::query_as::<_, DeviceAuthRecord>(
        r#"
        SELECT
            d.id AS device_id,
            u.id AS user_id,
            u.email AS email,
            u.created_at AS user_created_at,
            d.device_name AS device_name,
            d.platform AS platform,
            d.created_at AS device_created_at,
            d.last_seen_at AS device_last_seen_at,
            d.revoked_at AS device_revoked_at
        FROM linked_devices d
        INNER JOIN users u ON u.id = d.user_id
        WHERE d.token_hash = $1
        "#,
    )
    .bind(device_token_hash)
    .fetch_optional(pool)
    .await?;

    if let Some(ref rec) = record {
        if rec.device_revoked_at.is_none() {
            let _ = sqlx::query(
                r#"
                UPDATE linked_devices
                SET last_seen_at = NOW()
                WHERE id = $1
                  AND revoked_at IS NULL
                  AND last_seen_at < NOW() - INTERVAL '60 seconds'
                "#,
            )
            .bind(rec.device_id)
            .execute(pool)
            .await;
        }
    }

    Ok(record)
}

pub async fn list_user_devices(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<LinkedDeviceRecord>, DbError> {
    let devices = sqlx::query_as::<_, LinkedDeviceRecord>(
        r#"
        SELECT
            id, user_id, link_request_id, device_name, platform,
            created_at, last_seen_at, revoked_at
        FROM linked_devices
        WHERE user_id = $1
        ORDER BY (revoked_at IS NOT NULL) ASC, created_at DESC
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(devices)
}

pub async fn revoke_user_device(
    pool: &PgPool,
    user_id: Uuid,
    device_id: Uuid,
) -> Result<Option<LinkedDeviceRecord>, DbError> {
    let updated = sqlx::query_as::<_, LinkedDeviceRecord>(
        r#"
        UPDATE linked_devices
        SET revoked_at = COALESCE(revoked_at, NOW())
        WHERE id = $1
          AND user_id = $2
        RETURNING
            id, user_id, link_request_id, device_name, platform,
            created_at, last_seen_at, revoked_at
        "#,
    )
    .bind(device_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(updated)
}

pub async fn revoke_device_by_token_hash(
    pool: &PgPool,
    device_token_hash: &str,
) -> Result<Option<LinkedDeviceRecord>, DbError> {
    let updated = sqlx::query_as::<_, LinkedDeviceRecord>(
        r#"
        UPDATE linked_devices
        SET revoked_at = COALESCE(revoked_at, NOW())
        WHERE token_hash = $1
        RETURNING
            id, user_id, link_request_id, device_name, platform,
            created_at, last_seen_at, revoked_at
        "#,
    )
    .bind(device_token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(updated)
}

fn map_unique_email_error(err: sqlx::Error) -> DbError {
    if let sqlx::Error::Database(ref db_err) = err {
        if let Some(pg_err) = db_err.try_downcast_ref::<PgDatabaseError>() {
            if pg_err.code() == "23505" {
                return DbError::EmailAlreadyExists;
            }
        }
    }
    DbError::Sqlx(err)
}
