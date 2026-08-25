-- Trading bots and the plugins that carry them, scoped to an account.
--
-- Strategies used to live in a process-local map, which meant a bot vanished
-- on restart and a phone never saw one written on a desktop. Both are now
-- rows keyed by account.
--
-- The strategy document itself is JSONB. It is the same structure the API
-- returns, the builder edits, and a plugin file carries; splitting rules into
-- their own tables would create a second representation that could disagree
-- with the one the user was shown.

CREATE TABLE IF NOT EXISTS account_strategies (
    account_id  UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    -- The strategy's own id. Plugin-installed ones are namespaced as
    -- `<plugin>::<strategy>`, so they cannot collide with a hand-written bot.
    id          TEXT NOT NULL,
    -- Denormalised out of the document so the list can be sorted and filtered
    -- without parsing every row.
    name        TEXT NOT NULL,
    enabled     BOOLEAN NOT NULL DEFAULT FALSE,
    -- Which plugin installed it, NULL when the user wrote it themselves.
    plugin_id   TEXT,
    document    JSONB NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_id, id)
);

-- Uninstalling a plugin removes exactly its strategies.
CREATE INDEX IF NOT EXISTS account_strategies_plugin_idx
    ON account_strategies (account_id, plugin_id);

CREATE TABLE IF NOT EXISTS account_plugins (
    account_id   UUID NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    id           TEXT NOT NULL,
    name         TEXT NOT NULL,
    version      TEXT NOT NULL,
    -- The manifest metadata plus the computed capabilities, so the installed
    -- list can show what a bot is allowed to do without re-deriving it.
    manifest     JSONB NOT NULL,
    installed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (account_id, id)
);
