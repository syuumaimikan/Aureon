-- Every forecast served, recorded before its outcome is known.
--
-- Written at the moment of the forecast, never afterwards. A record created
-- after the fact could be created selectively, and then the accuracy figures
-- it produces would be a claim about the record-keeping rather than about the
-- model.
--
-- Not scoped to an account. A model's calibration is a property of the model,
-- not of who happened to ask -- and splitting it per user would leave every
-- scorecard permanently below the sample size needed to say anything.

CREATE TABLE IF NOT EXISTS prediction_ledger (
    id               TEXT PRIMARY KEY,
    symbol           TEXT NOT NULL,
    asset_class      TEXT NOT NULL,
    exchange         TEXT,
    timeframe        TEXT NOT NULL,
    model            TEXT NOT NULL,
    made_at          TIMESTAMPTZ NOT NULL,
    -- `made_at` truncated to the minute, computed by the writer rather than
    -- by an index expression. `date_trunc` on a timestamptz is STABLE, not
    -- IMMUTABLE -- it depends on the session timezone -- so Postgres refuses
    -- to index it. A plain column is deterministic and needs no function.
    made_minute      TIMESTAMPTZ NOT NULL,
    -- When the horizon closes and this becomes checkable.
    resolve_at       TIMESTAMPTZ NOT NULL,
    -- The price when the forecast was made. Without it there is nothing to
    -- measure the realised return against.
    reference_price  DOUBLE PRECISION NOT NULL,
    probability_up   DOUBLE PRECISION NOT NULL,
    probability_down DOUBLE PRECISION NOT NULL,
    expected_return  DOUBLE PRECISION NOT NULL,
    confidence       DOUBLE PRECISION NOT NULL,
    interval_low     DOUBLE PRECISION NOT NULL,
    interval_high    DOUBLE PRECISION NOT NULL,

    -- Null until the horizon closes.
    resolved_at      TIMESTAMPTZ,
    actual_price     DOUBLE PRECISION,
    actual_return    DOUBLE PRECISION,
    actual_direction TEXT,
    direction_correct BOOLEAN,
    within_interval  BOOLEAN
);

-- The resolver's query: everything due and not yet scored.
CREATE INDEX IF NOT EXISTS prediction_ledger_due
    ON prediction_ledger (resolve_at)
    WHERE resolved_at IS NULL;

-- The scorecard's query.
CREATE INDEX IF NOT EXISTS prediction_ledger_model
    ON prediction_ledger (model, made_at DESC);

-- One forecast per model, per instrument, per timeframe, per minute.
--
-- Every chart load asks for a forecast, so without this a symbol left open in
-- a browser tab would fill the ledger with thousands of identical rows and
-- drown the calibration curve in whichever instrument someone was staring at.
CREATE UNIQUE INDEX IF NOT EXISTS prediction_ledger_dedupe
    ON prediction_ledger (model, symbol, timeframe, made_minute);
