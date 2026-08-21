CREATE TABLE IF NOT EXISTS analysis_runs (
    id UUID PRIMARY KEY,
    symbol TEXT NOT NULL,
    asset_class TEXT NOT NULL,
    exchange TEXT NULL,
    timeframe TEXT NOT NULL,
    horizon_minutes INTEGER NOT NULL,
    candle_count INTEGER NOT NULL,
    source TEXT NOT NULL,
    decision JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_analysis_runs_created_at
    ON analysis_runs (created_at DESC);

CREATE TABLE IF NOT EXISTS backtest_runs (
    id UUID PRIMARY KEY,
    symbol TEXT NOT NULL,
    asset_class TEXT NOT NULL,
    exchange TEXT NULL,
    timeframe TEXT NOT NULL,
    horizon_minutes INTEGER NOT NULL,
    candle_count INTEGER NOT NULL,
    source TEXT NOT NULL,
    result JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_backtest_runs_created_at
    ON backtest_runs (created_at DESC);
