use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use sqlx::postgres::{PgDatabaseError, PgPoolOptions};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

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
    pub recovery_code_created_at: Option<DateTime<Utc>>,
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
