-- A demo run: the target the user set, and whether a bot is trading it.
--
-- One per account, because a demo book is one book. Starting a new run
-- replaces the old row rather than adding a second, which is what makes
-- "your current target" a question with one answer.
--
-- `starting_equity` is stored rather than recomputed. Progress has to be
-- measured from where the run actually began; deriving it from the account's
-- present balance would make the progress bar reset every time it was read.

CREATE TABLE IF NOT EXISTS account_demo_sessions (
    account_id      UUID PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    target_amount   DOUBLE PRECISION NOT NULL,
    target_date     TIMESTAMPTZ NOT NULL,
    -- 'manual' or 'auto'. Text rather than an enum type so adding a mode
    -- later does not need a migration that locks the table.
    mode            TEXT NOT NULL DEFAULT 'manual',
    starting_equity DOUBLE PRECISION NOT NULL,
    -- Bots the auto mode may run, as a JSON array of strategy ids.
    bot_ids         JSONB NOT NULL DEFAULT '[]'::jsonb,
    started_at      TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
