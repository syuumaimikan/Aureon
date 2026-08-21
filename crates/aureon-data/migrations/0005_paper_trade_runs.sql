CREATE TABLE IF NOT EXISTS paper_trade_runs (
    id UUID PRIMARY KEY,
    account_id TEXT NOT NULL,
    symbol TEXT NOT NULL,
    asset_class TEXT NOT NULL,
    exchange TEXT NULL,
    timeframe TEXT NOT NULL,
    horizon_minutes INTEGER NOT NULL,
    candle_count INTEGER NOT NULL,
    source TEXT NOT NULL,
    decision JSONB NOT NULL,
    account_snapshot JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_paper_trade_runs_account_created_at
    ON paper_trade_runs (account_id, created_at DESC);
