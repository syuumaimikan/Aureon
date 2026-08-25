-- Exchange API credentials, encrypted at rest.
--
-- The most dangerous data the platform holds: a read-only key still exposes
-- an entire trading history and every balance. The secret is stored sealed —
-- AES-256-GCM under a key from configuration — so a database dump on its own
-- yields nothing.
--
-- The API key is stored sealed too, not just the secret. It identifies the
-- account at the exchange, and there is no reason to leave it readable.

CREATE TABLE IF NOT EXISTS account_exchange_keys (
    account_id     UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- Matches the CSV format id, so a synced row and an imported one land
    -- under the same exchange in a per-venue breakdown.
    exchange       TEXT NOT NULL,
    -- The user's own name for it, e.g. 'Binance (main)'. Also what lets two
    -- accounts on one exchange stay distinguishable.
    label          TEXT NOT NULL,

    -- `nonce:ciphertext`, base64. Never a plaintext key.
    sealed_key     TEXT NOT NULL,
    sealed_secret  TEXT NOT NULL,
    sealed_passphrase TEXT,

    -- First characters of the API key, so a user can tell which credential a
    -- row is without the row holding anything usable.
    key_preview    TEXT NOT NULL,
    -- SHA-256 prefix of the key. Answers "you already added this" without a
    -- second copy of anything sensitive.
    fingerprint    TEXT NOT NULL,

    -- What the exchange said the key can do, at the time it was added.
    permissions    TEXT,

    -- Where the last sync reached, so the next resumes rather than re-reading
    -- years of history every run.
    last_synced_at TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    PRIMARY KEY (account_id, exchange, label)
);

-- One key per account per exchange: adding the same credential twice would
-- sync it twice, and the second copy is pure risk.
CREATE UNIQUE INDEX IF NOT EXISTS account_exchange_fingerprint_key
    ON account_exchange_keys (account_id, fingerprint);
