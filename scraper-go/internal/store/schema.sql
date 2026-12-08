-- The only DDL for data/ufc.db. The Go store embeds it and applies it on every open
-- (so it must stay idempotent), and mma-data compiles it in for its test fixtures.
-- Value conventions: docs/SCHEMA_CONTRACT.md. Columns without NOT NULL are nullable.

-- One row per fighter is the feature matrix for archetype clustering.
-- (Old CareerStats is merged in here as the slpm..sub_avg columns.)
CREATE TABLE IF NOT EXISTS fighters (
    fighter_id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name                    TEXT NOT NULL UNIQUE,
    nickname                TEXT,
    nationality             TEXT DEFAULT 'Unlisted',
    height_in               INTEGER,
    weight_lbs              INTEGER,
    reach_in                INTEGER,
    stance                  TEXT,
    date_of_birth           TEXT,            -- ISO YYYY-MM-DD
    wins                    INTEGER NOT NULL DEFAULT 0,
    losses                  INTEGER NOT NULL DEFAULT 0,
    draws                   INTEGER NOT NULL DEFAULT 0,
    no_contests             INTEGER NOT NULL DEFAULT 0,
    was_champion            INTEGER NOT NULL DEFAULT 0,   -- 0/1
    championship_bouts_won  INTEGER NOT NULL DEFAULT 0,
    -- career averages (0..1 fractions for the *_acc / *_def fields)
    slpm                    REAL,   -- strikes landed per minute
    str_acc                 REAL,   -- striking accuracy        (0..1)
    sapm                    REAL,   -- strikes absorbed per minute
    str_def                 REAL,   -- striking defense          (0..1)
    td_avg                  REAL,   -- takedowns avg / 15 min
    td_acc                  REAL,   -- takedown accuracy         (0..1)
    td_def                  REAL,   -- takedown defense          (0..1)
    sub_avg                 REAL    -- submission attempts avg / 15 min
);

CREATE TABLE IF NOT EXISTS events (
    event_id   INTEGER PRIMARY KEY AUTOINCREMENT,
    title      TEXT NOT NULL UNIQUE,
    date       TEXT,        -- ISO YYYY-MM-DD
    location   TEXT
);

CREATE TABLE IF NOT EXISTS fights (
    fight_id      INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id      INTEGER REFERENCES events(event_id) ON DELETE CASCADE,
    event_name    TEXT,
    date          TEXT,        -- ISO YYYY-MM-DD
    winner_name   TEXT,        -- may be '' / NULL for draw/NC
    loser_name    TEXT,
    weight_class  TEXT,
    title_bout    INTEGER NOT NULL DEFAULT 0,  -- 0/1
    method        TEXT,
    round_ended   INTEGER NOT NULL DEFAULT 0,
    time_ended    INTEGER NOT NULL DEFAULT 0,  -- seconds
    referee       TEXT
);

-- One WIDE row per (fight x fighter x round).
-- Replaces the old RoundStats + StrikeBreakdown + 9xStrikeStats normalization.
CREATE TABLE IF NOT EXISTS round_stats (
    round_stat_id   INTEGER PRIMARY KEY AUTOINCREMENT,
    fight_id        INTEGER REFERENCES fights(fight_id) ON DELETE CASCADE,
    fighter_name    TEXT,
    result          TEXT,        -- 'w' / 'l' / 'd'
    round_number    INTEGER,
    knockdowns      INTEGER NOT NULL DEFAULT 0,
    sub_attempts    INTEGER NOT NULL DEFAULT 0,
    reversals       INTEGER NOT NULL DEFAULT 0,
    control_time    INTEGER NOT NULL DEFAULT 0,   -- seconds
    -- takedowns (the old RoundStats.strike_stats FK)
    td_landed       INTEGER NOT NULL DEFAULT 0,
    td_attempted    INTEGER NOT NULL DEFAULT 0,
    td_pct          REAL    NOT NULL DEFAULT 0.0,
    -- significant strikes
    sig_str_landed      INTEGER NOT NULL DEFAULT 0,
    sig_str_attempted   INTEGER NOT NULL DEFAULT 0,
    sig_str_pct         REAL    NOT NULL DEFAULT 0.0,
    -- total strikes
    total_str_landed    INTEGER NOT NULL DEFAULT 0,
    total_str_attempted INTEGER NOT NULL DEFAULT 0,
    total_str_pct       REAL    NOT NULL DEFAULT 0.0,
    -- by target
    head_landed     INTEGER NOT NULL DEFAULT 0, head_attempted     INTEGER NOT NULL DEFAULT 0, head_pct     REAL NOT NULL DEFAULT 0.0,
    body_landed     INTEGER NOT NULL DEFAULT 0, body_attempted     INTEGER NOT NULL DEFAULT 0, body_pct     REAL NOT NULL DEFAULT 0.0,
    leg_landed      INTEGER NOT NULL DEFAULT 0, leg_attempted      INTEGER NOT NULL DEFAULT 0, leg_pct      REAL NOT NULL DEFAULT 0.0,
    -- by position
    distance_landed INTEGER NOT NULL DEFAULT 0, distance_attempted INTEGER NOT NULL DEFAULT 0, distance_pct REAL NOT NULL DEFAULT 0.0,
    clinch_landed   INTEGER NOT NULL DEFAULT 0, clinch_attempted   INTEGER NOT NULL DEFAULT 0, clinch_pct   REAL NOT NULL DEFAULT 0.0,
    ground_landed   INTEGER NOT NULL DEFAULT 0, ground_attempted   INTEGER NOT NULL DEFAULT 0, ground_pct   REAL NOT NULL DEFAULT 0.0
);

CREATE INDEX IF NOT EXISTS idx_fights_event       ON fights(event_id);
CREATE INDEX IF NOT EXISTS idx_round_stats_fight  ON round_stats(fight_id);
CREATE INDEX IF NOT EXISTS idx_round_stats_name   ON round_stats(fighter_name);
