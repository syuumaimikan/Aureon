-- What someone actually owns, outside the demo book.
--
-- Separate from the paper account on purpose. A paper account is a simulation
-- the platform controls end to end; a real holding is a claim about the
-- outside world it is being told and cannot verify. Keeping them in different
-- tables means no query can accidentally mix practice money with real money.

CREATE TABLE IF NOT EXISTS account_holdings (
    account_id    UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    id            TEXT NOT NULL,
    symbol        TEXT NOT NULL,
    asset_class   TEXT NOT NULL,
    exchange      TEXT,
    quantity      DOUBLE PRECISION NOT NULL,
    average_price DOUBLE PRECISION NOT NULL,
    -- Per holding, not derived from the exchange: someone may have bought a
    -- US listing through a JPY-settled account and know their cost in yen.
    -- Deriving it would restate their cost basis.
    currency      TEXT NOT NULL,
    acquired_at   TIMESTAMPTZ NOT NULL,
    -- 'manual', 'exchange' or 'broker'. Recorded rather than inferred: a
    -- number the user typed should never be shown with the same authority as
    -- one a broker confirmed.
    source        TEXT NOT NULL DEFAULT 'manual',
    note          TEXT NOT NULL DEFAULT '',
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    PRIMARY KEY (account_id, id)
);

CREATE INDEX IF NOT EXISTS account_holdings_symbol
    ON account_holdings (account_id, symbol);

-- Dividends and distributions actually received.
--
-- The gross and the tax withheld are stored; the net is always derived. A
-- stored net and a stored gross can disagree, and then neither can be trusted.
CREATE TABLE IF NOT EXISTS account_dividends (
    account_id   UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    id           TEXT NOT NULL,
    symbol       TEXT NOT NULL,
    amount       DOUBLE PRECISION NOT NULL,
    tax_withheld DOUBLE PRECISION NOT NULL DEFAULT 0,
    currency     TEXT NOT NULL,
    paid_at      TIMESTAMPTZ NOT NULL,
    note         TEXT NOT NULL DEFAULT '',

    PRIMARY KEY (account_id, id)
);

CREATE INDEX IF NOT EXISTS account_dividends_symbol
    ON account_dividends (account_id, symbol, paid_at);
