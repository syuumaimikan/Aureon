-- Accounts and sessions.
--
-- Favourites, the AI watchlist, and settings live as JSONB on the account
-- rather than as separate tables: they are always read together with the
-- account, are never queried across users, and change shape as the product
-- does. Normalising them would buy nothing and cost a migration per field.

CREATE TABLE IF NOT EXISTS accounts (
    id              UUID PRIMARY KEY,
    email           TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    -- Argon2id digest. Never a plaintext password.
    password_hash   TEXT NOT NULL,
    settings        JSONB NOT NULL DEFAULT '{}'::jsonb,
    favorites       JSONB NOT NULL DEFAULT '[]'::jsonb,
    ai_watchlist    JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Emails are stored already lowercased, so a plain unique index is enough and
-- the lookup can use it.
CREATE UNIQUE INDEX IF NOT EXISTS accounts_email_key ON accounts (email);

CREATE TABLE IF NOT EXISTS account_sessions (
    id            UUID PRIMARY KEY,
    account_id    UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- SHA-256 of the bearer token. A database leak yields digests, not
    -- usable sessions.
    token_digest  TEXT NOT NULL,
    device_label  TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at    TIMESTAMPTZ NOT NULL
);

-- Every authenticated request looks a session up by digest, so this index is
-- on the hot path.
CREATE UNIQUE INDEX IF NOT EXISTS account_sessions_token_key
    ON account_sessions (token_digest);
CREATE INDEX IF NOT EXISTS account_sessions_account_idx
    ON account_sessions (account_id, last_seen_at DESC);
