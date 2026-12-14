-- Esquema inicial de autenticação, sessões web e códigos de recuperação de uso único.
-- Senhas, códigos de recuperação e tokens de sessão nunca são armazenados em texto puro.

CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT users_email_normalized CHECK (
        email = LOWER(BTRIM(email))
        AND CHAR_LENGTH(email) BETWEEN 3 AND 254
    )
);

CREATE TABLE IF NOT EXISTS recovery_codes (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    used_at TIMESTAMPTZ NULL,
    revoked_at TIMESTAMPTZ NULL,
    CONSTRAINT recovery_codes_mutually_exclusive_terminal_state CHECK (
        NOT (used_at IS NOT NULL AND revoked_at IS NOT NULL)
    )
);

-- Garante no banco de dados que cada usuário tenha no máximo um código de recuperação ativo.
CREATE UNIQUE INDEX IF NOT EXISTS idx_recovery_codes_active_user
    ON recovery_codes (user_id)
    WHERE used_at IS NULL AND revoked_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_recovery_codes_user_created
    ON recovery_codes (user_id, created_at DESC);

CREATE TABLE IF NOT EXISTS web_sessions (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    user_agent TEXT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_web_sessions_user_active
    ON web_sessions (user_id)
    WHERE revoked_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_web_sessions_expires_at
    ON web_sessions (expires_at);
