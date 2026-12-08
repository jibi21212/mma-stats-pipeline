# Shared Schema Contract: `data/ufc.db`

This is the contract for the SQLite database produced by the Go scraper (`scraper-go/`) and read by
the Rust workspace (`crates/`: `mma-data` maps the rows, `mma-ml` and the TUI consume them). Both
sides must agree on the schema, column names, and value conventions.

The DDL lives in one file, [`schema.sql`](../scraper-go/internal/store/schema.sql): the Go store
embeds it to create the database and `mma-data` compiles in the same file for its test fixtures. A
column change starts there. The value conventions are owned by this document. The column lists the
Rust side reads by name are in `crates/mma-data/src/rows.rs` and `crates/mma-data/src/schema.rs`.

The Go scraper is the **sole writer**; everything in `crates/` opens the database **read-only**.

---

## Value conventions (carried over verbatim from the original Python scraper)

These are verified against `mma_stats_tracker_website/scraper/tests/test_parsers.py` — preserve them
exactly so the Go port produces identical numbers:

| Concept | Convention | Example |
|---|---|---|
| Percentages | stored as **0..1 fractions**, never 0–100 | `'57%'` → `0.57` |
| Strike/takedown pct | `landed / attempted` (0.0 if attempted == 0) | `30 of 50` → `0.6` |
| Height | total **inches** | `6' 4"` → `76` |
| Reach | **inches** (strip `"`) | `84"` → `84` |
| Weight | **lbs** (strip ` lbs.`) | `205 lbs.` → `205` |
| Times (control, finish) | total **seconds** | `1:30` → `90` |
| Dates (event/fight) | ISO text `YYYY-MM-DD` | `March 04, 2023` → `2023-03-04` |
| DOB | ISO text `YYYY-MM-DD` (parsed from `%b %d, %Y`) | `Jul 19, 1987` → `1987-07-19` |
| `title_bout` | integer `0` / `1` (1 when weight-class text contains `"Title"`) | |
| Missing numeric | `NULL` (placeholders `--` / `---` → `NULL`) | |
| Missing strike triple | `0 / 0 / 0.0` (NOT null) — matches `parse_strike_data` | |
| Result | `'w'` / `'l'` / `'d'` (`'d'` for both sides when no winner = draw/NC) | |
| `nationality` | defaults to literal `'Unlisted'` | |

---

## Tables

[`schema.sql`](../scraper-go/internal/store/schema.sql) defines four tables, with per-column notes:
`fighters` (one row per fighter), `events`, `fights`, and `round_stats` (one wide row per fight,
fighter and round). The Go store also opens the database with `journal_mode = WAL` and
`foreign_keys = ON`.

---

## Mapping: original Python parser dicts → these columns

History: the Go scraper began as a port of an earlier Python scraper (archived outside this
project) and reproduces its parse logic from `mma_stats_tracker_website/scraper/parsers.py`. The
original output dicts map to columns as follows.

**`parse_fighter_page` dict → `fighters` row**

| Python dict key | Column |
|---|---|
| `name` | `name` |
| `nickname` | `nickname` |
| `nationality` (always `'Unlisted'`) | `nationality` |
| `height` (inches) | `height_in` |
| `weight` (lbs) | `weight_lbs` |
| `reach` (inches) | `reach_in` |
| `stance` | `stance` |
| `date_of_birth` | `date_of_birth` |
| `wins/losses/draws/no_contests` | same |
| `career_stats.strikes_per_minute` | `slpm` |
| `career_stats.strike_accuracy` | `str_acc` |
| `career_stats.strikes_absorbed_per_minute` | `sapm` |
| `career_stats.strike_defense` | `str_def` |
| `career_stats.takedown_average` | `td_avg` |
| `career_stats.takedown_accuracy` | `td_acc` |
| `career_stats.takedown_defense` | `td_def` |
| `career_stats.submission_average` | `sub_avg` |

`was_champion`/`championship_bouts_won` start at `0` and are **derived from the stored fights**: when
an event is saved, each winner of a title bout on that card (and on the card it replaces) gets
`championship_bouts_won` = their stored title-bout wins and `was_champion` = 1 when that is above
zero. The old `save_event` incremented instead; deriving the value means saving a card twice (a
`--full` rescrape) cannot count a title twice. On re-scrape, **upsert by `name`**: update record +
career averages (and physical attrs) for an existing fighter; insert otherwise.

**`scrape_event_with_fights` dict → `events` + `fights` + `round_stats`**

- event: `title`→`title`, `date`→`date` (ISO), `location`→`location`.
- per fight: `event_name`, `date` (ISO), `winner`→`winner_name`, `loser`→`loser_name`,
  `weight_class`, `title_bout` (bool→0/1), `method`, `round_ended`, `time_ended` (sec), `referee`.
- per fight, **two** competitors (`fighter_1` = winner corner, `fighter_2` = loser corner); for each,
  one `round_stats` row **per round** with `fighter_name`, `result` (`'w'`/`'l'`/`'d'`),
  `round_number`, and the flattened stats. The old nested round dict maps as:
  - scalars: `knockdowns`, `submission_attempts`→`sub_attempts`, `reversals`, `control_time`.
  - `takedowns.{landed,attempted,percentage}` → `td_landed/td_attempted/td_pct`.
  - `strike_breakdown.significant_strikes.*` → `sig_str_*`; `.total_strikes.*` → `total_str_*`;
    `.head_strikes.*`→`head_*`; `.body_strikes.*`→`body_*`; `.leg_strikes.*`→`leg_*`;
    `.distance_strikes.*`→`distance_*`; `.clinch_strikes.*`→`clinch_*`; `.ground_strikes.*`→`ground_*`.

**Result assignment** (same as old `save_event`): `f1_result = 'w' if fighter_1.name == winner else 'l'`;
likewise f2; if `winner_name` is empty (draw/NC) → both `'d'`.

**Difference from old behavior (intentional):** do **not** create empty placeholder `fighters` rows for
names that only appear on a fight card. Fighter name is stored denormalized on `fights`/`round_stats`,
so nothing is lost; the `fighters` table stays a clean feature matrix.

---

## Incremental scraping (same semantics as the old commands)

- **Fighters:** read the letter index for `(url, name)` pairs; **skip** names already in
  `SELECT name FROM fighters` (only *new* fighters are fetched + inserted). `--full` ignores the set
  and re-fetches every fighter (upsert by name).
- **Events:** load `SELECT title FROM events` into a set; iterate the events listing **newest-first**
  and **stop at the first already-stored title** (unless `--full`). Honor `--limit` (max events saved).
  Under `--full`, an already-stored title is **replaced in place** in one transaction: the `events`
  row keeps its `event_id` and takes the new date and location, and its `fights` and `round_stats`
  are swapped for the fresh ones. A stored event is replaced only when every bout on its card loaded.
  A card where some bouts failed to load is kept and counted as **rejected**, not failed; a card where
  none loaded is kept and counted as failed. A cancelled run does not save the event in flight.
  Without `--full` a stored title is never replaced: if one reaches the save, the store refuses it
  inside the transaction and it is counted as rejected.
- **Refresh:** after new events are saved, the fighters who fought in them are re-fetched + upserted
  (their record / career averages changed). Skipped under `--full` (already refetched) or `--no-refresh`.
