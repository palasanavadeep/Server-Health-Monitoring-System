-- Control Plane Schema (PostgreSQL 15+)
-- Manages: clients, users, api_keys, and per-tenant configuration (Option 2B).
-- Analytics & raw hit event logs live in ClickHouse.

CREATE EXTENSION IF NOT EXISTS pgcrypto;

-- ── clients ──────────────────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS clients (
    id          UUID         PRIMARY KEY DEFAULT gen_random_uuid(),
    name        VARCHAR(255) NOT NULL,
    slug        VARCHAR(255) NOT NULL UNIQUE,
    email       VARCHAR(255) NOT NULL,
    description TEXT,
    website     VARCHAR(512),
    is_active   BOOLEAN      NOT NULL DEFAULT TRUE,
    created_by  UUID,
    created_at  TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ  NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_clients_slug ON clients (slug);

-- ── users ────────────────────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS users (
    id            UUID         PRIMARY KEY DEFAULT gen_random_uuid(),
    username      VARCHAR(128) NOT NULL,
    email         VARCHAR(255) NOT NULL UNIQUE,
    password_hash TEXT         NOT NULL,
    role          VARCHAR(32)  NOT NULL CHECK (role IN ('super_admin', 'client_admin', 'client_viewer')),
    client_id     UUID         REFERENCES clients (id) ON DELETE CASCADE,
    permissions   JSONB,
    is_active     BOOLEAN      NOT NULL DEFAULT TRUE,
    last_login    TIMESTAMPTZ,
    created_at    TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ  NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_users_email ON users (email);
CREATE INDEX IF NOT EXISTS idx_users_client_id ON users (client_id);
CREATE UNIQUE INDEX IF NOT EXISTS uniq_single_super_admin ON users ((1)) WHERE role = 'super_admin';

-- ── api_keys ─────────────────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS api_keys (
    id          UUID         PRIMARY KEY DEFAULT gen_random_uuid(),
    key_id      VARCHAR(64)  NOT NULL UNIQUE,
    key_hash    VARCHAR(64)  NOT NULL UNIQUE,
    key_value   VARCHAR(128) NOT NULL,
    client_id   UUID         NOT NULL REFERENCES clients (id) ON DELETE CASCADE,
    name        VARCHAR(255) NOT NULL,
    description TEXT,
    environment VARCHAR(64)  NOT NULL DEFAULT 'production',
    permissions JSONB        NOT NULL,
    security    JSONB        NOT NULL,
    is_active   BOOLEAN      NOT NULL DEFAULT TRUE,
    created_by  UUID         REFERENCES users (id) ON DELETE SET NULL,
    expires_at  TIMESTAMPTZ,
    created_at  TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ  NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_api_keys_key_hash ON api_keys (key_hash) WHERE is_active = TRUE;
CREATE INDEX IF NOT EXISTS idx_api_keys_client_id ON api_keys (client_id);

-- ── client_metric_config ─────────────────────────────────────────────────────

CREATE TABLE IF NOT EXISTS client_metric_config (
    client_id           UUID             PRIMARY KEY REFERENCES clients (id) ON DELETE CASCADE,
    apdex_threshold_ms  DOUBLE PRECISION NOT NULL DEFAULT 500.0 CHECK (apdex_threshold_ms > 0),
    data_retention_days INTEGER          NOT NULL DEFAULT 90    CHECK (data_retention_days > 0),
    daily_ingest_quota  BIGINT           CHECK (daily_ingest_quota IS NULL OR daily_ingest_quota >= 0),
    created_at          TIMESTAMPTZ      NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ      NOT NULL DEFAULT NOW()
);
