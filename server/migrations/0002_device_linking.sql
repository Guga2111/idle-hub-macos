-- Fluxo de vínculo de dispositivos macOS via navegador padrão (PKCE + código de uso único)
-- e tabela de dispositivos vinculados com revogação explícita.
-- Códigos de autorização e tokens de dispositivo nunca são armazenados em texto puro.

CREATE TABLE IF NOT EXISTS device_link_requests (
    id UUID PRIMARY KEY,
    state TEXT NOT NULL,
    code_challenge TEXT NOT NULL,
    code_challenge_method TEXT NOT NULL DEFAULT 'S256',
    redirect_uri TEXT NOT NULL,
    device_name TEXT NOT NULL,
    platform TEXT NOT NULL DEFAULT 'macos',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    approved_by_user_id UUID NULL REFERENCES users(id) ON DELETE CASCADE,
    approved_at TIMESTAMPTZ NULL,
    auth_code_hash TEXT NULL UNIQUE,
    code_expires_at TIMESTAMPTZ NULL,
    consumed_at TIMESTAMPTZ NULL,
    denied_at TIMESTAMPTZ NULL,
    CONSTRAINT device_link_requests_pkce_method CHECK (code_challenge_method = 'S256'),
    CONSTRAINT device_link_requests_platform CHECK (platform = 'macos'),
    CONSTRAINT device_link_requests_name_nonempty CHECK (
        CHAR_LENGTH(BTRIM(device_name)) BETWEEN 1 AND 80
    ),
    CONSTRAINT device_link_requests_mutually_exclusive_decision CHECK (
        NOT (approved_at IS NOT NULL AND denied_at IS NOT NULL)
    ),
    CONSTRAINT device_link_requests_consumed_requires_approved CHECK (
        consumed_at IS NULL OR (approved_at IS NOT NULL AND approved_by_user_id IS NOT NULL)
    )
);

CREATE INDEX IF NOT EXISTS idx_device_link_requests_expires_at
    ON device_link_requests (expires_at);

CREATE INDEX IF NOT EXISTS idx_device_link_requests_user
    ON device_link_requests (approved_by_user_id)
    WHERE approved_by_user_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS linked_devices (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    link_request_id UUID NOT NULL UNIQUE REFERENCES device_link_requests(id) ON DELETE RESTRICT,
    device_name TEXT NOT NULL,
    platform TEXT NOT NULL DEFAULT 'macos',
    token_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked_at TIMESTAMPTZ NULL,
    CONSTRAINT linked_devices_platform CHECK (platform = 'macos'),
    CONSTRAINT linked_devices_name_nonempty CHECK (
        CHAR_LENGTH(BTRIM(device_name)) BETWEEN 1 AND 80
    )
);

CREATE INDEX IF NOT EXISTS idx_linked_devices_user_created
    ON linked_devices (user_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_linked_devices_user_active
    ON linked_devices (user_id)
    WHERE revoked_at IS NULL;
