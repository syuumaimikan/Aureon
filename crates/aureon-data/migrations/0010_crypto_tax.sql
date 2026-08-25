-- Crypto transaction history, per account.
--
-- The whole tax and portfolio surface is derived from these rows. Nothing
-- computed is stored: a realised gain depends on the cost-basis method, which
-- a user can change, and a cached figure computed under the other method is
-- worse than no figure at all.

CREATE TABLE IF NOT EXISTS account_crypto_transactions (
    account_id  UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- Derived from the transaction's content, so re-importing a file replaces
    -- rather than duplicates. A random id here would double the year's gain
    -- every time someone uploaded the same export twice.
    id          TEXT NOT NULL,

    -- Lifted out of the document because the transaction list filters and
    -- sorts on them, and the year partition scans by timestamp.
    occurred_at TIMESTAMPTZ NOT NULL,
    kind        TEXT NOT NULL,
    base_asset  TEXT NOT NULL,
    venue_id    TEXT NOT NULL,

    -- The whole normalised transaction, exactly as the engine reads it.
    document    JSONB NOT NULL,

    -- True when the user typed or corrected this row. An import must not
    -- overwrite a hand-made correction, which is the one case where content
    -- addressing is not enough.
    edited      BOOLEAN NOT NULL DEFAULT FALSE,

    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_id, id)
);

-- The list view and the year partition both read in time order.
CREATE INDEX IF NOT EXISTS account_crypto_tx_time_idx
    ON account_crypto_transactions (account_id, occurred_at DESC);

-- Filtering the list by venue or asset.
CREATE INDEX IF NOT EXISTS account_crypto_tx_venue_idx
    ON account_crypto_transactions (account_id, venue_id);
CREATE INDEX IF NOT EXISTS account_crypto_tx_asset_idx
    ON account_crypto_transactions (account_id, base_asset);

-- How an account's books are kept.
--
-- One row per account. The method is the important field: it is a filed
-- election rather than a preference, and changing it changes every figure.
CREATE TABLE IF NOT EXISTS account_tax_settings (
    account_id    UUID PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    method        TEXT NOT NULL DEFAULT 'total_average',
    base_currency TEXT NOT NULL DEFAULT 'JPY',
    timezone      TEXT NOT NULL DEFAULT 'Asia/Tokyo',
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Prices a user supplied for assets no feed covers.
--
-- Without these, a custom token or an NFT is excluded from the report
-- entirely, which is worse than a figure the user chose themselves.
CREATE TABLE IF NOT EXISTS account_manual_prices (
    account_id  UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    asset       TEXT NOT NULL,
    quote       TEXT NOT NULL,
    price       TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_id, asset, quote)
);

-- Wallet addresses being watched for on-chain activity.
CREATE TABLE IF NOT EXISTS account_wallets (
    account_id   UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- `ethereum`, `solana`, `bsc`, `base`.
    chain        TEXT NOT NULL,
    -- Stored lowercased, because the same address arrives in mixed case from
    -- different explorers and would otherwise become two wallets.
    address      TEXT NOT NULL,
    label        TEXT NOT NULL DEFAULT '',
    -- Where the last scan reached, so a rescan does not start from genesis.
    last_scanned_at TIMESTAMPTZ,
    last_block   BIGINT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_id, chain, address)
);
