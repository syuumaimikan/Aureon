CREATE TABLE IF NOT EXISTS evaluation_runs (
    id UUID PRIMARY KEY,
    evaluation_type TEXT NOT NULL,
    scope TEXT NOT NULL,
    request JSONB NOT NULL,
    result JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_evaluation_runs_created_at
    ON evaluation_runs (created_at DESC);

CREATE INDEX IF NOT EXISTS idx_evaluation_runs_type_scope
    ON evaluation_runs (evaluation_type, scope, created_at DESC);
