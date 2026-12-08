// Package store owns the SQLite database (data/ufc.db). It is the sole writer.
//
// Design: a SINGLE writer goroutine owns the *sql.DB. All mutating calls
// (UpsertFighter, SaveEvent) are submitted as closures over a channel and run
// on that one goroutine, so even though many fetch/parse workers run
// concurrently, writes are fully serialized — no SQLITE_BUSY contention between
// writers, and each SaveEvent runs its whole event (event + fights +
// round_stats) in one transaction. Read helpers (ExistingFighterNames,
// ExistingEventTitles) run on the caller's goroutine; SQLite in WAL
// mode allows reads concurrent with the single writer.
package store

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"os"
	"path/filepath"

	"go.opentelemetry.io/otel/attribute"
	_ "modernc.org/sqlite" // pure-Go SQLite driver, registered as "sqlite"

	"ufcscraper/internal/model"
	"ufcscraper/internal/telemetry"
)

// Store wraps the database and the single-writer machinery.
type Store struct {
	db     *sql.DB
	cmds   chan func()
	closed chan struct{}
}

// Open creates the parent directory if missing, opens the DB via the pure-Go
// "sqlite" driver, sets WAL + busy_timeout + foreign_keys pragmas, applies the
// contract DDL, and starts the single writer goroutine. Callers must Close the
// returned Store to stop that goroutine and flush.
func Open(path string) (*Store, error) {
	if dir := filepath.Dir(path); dir != "" && dir != "." {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return nil, fmt.Errorf("create db dir %s: %w", dir, err)
		}
	}

	// busy_timeout via DSN so even the initial pragma/DDL statements wait
	// rather than failing fast if the file is briefly locked.
	dsn := path + "?_pragma=busy_timeout(5000)"
	db, err := sql.Open("sqlite", dsn)
	if err != nil {
		return nil, fmt.Errorf("open sqlite %s: %w", path, err)
	}

	// Single writer: serialize at the application layer, and also pin the
	// pool to one connection so WAL/pragma state is consistent for writes.
	db.SetMaxOpenConns(1)

	for _, pragma := range []string{
		"PRAGMA journal_mode = WAL;",
		"PRAGMA busy_timeout = 5000;",
		"PRAGMA foreign_keys = ON;",
	} {
		if _, err := db.Exec(pragma); err != nil {
			db.Close()
			return nil, fmt.Errorf("apply %q: %w", pragma, err)
		}
	}

	if _, err := db.Exec(schemaDDL); err != nil {
		db.Close()
		return nil, fmt.Errorf("apply schema: %w", err)
	}

	s := &Store{
		db:     db,
		cmds:   make(chan func()),
		closed: make(chan struct{}),
	}
	go s.writerLoop()
	return s, nil
}

// writerLoop is the single goroutine that owns all writes. It runs submitted
// closures one at a time until the cmds channel is closed.
func (s *Store) writerLoop() {
	defer close(s.closed)
	for fn := range s.cmds {
		fn()
	}
}

// submit runs fn on the writer goroutine and blocks until it completes,
// returning fn's error. This is how UpsertFighter / SaveEvent stay synchronous
// for callers while keeping all DB mutation on one goroutine.
func (s *Store) submit(fn func() error) error {
	resultCh := make(chan error, 1)
	s.cmds <- func() { resultCh <- fn() }
	return <-resultCh
}

// Close stops the writer goroutine (waiting for in-flight work to finish) and
// closes the database.
func (s *Store) Close() error {
	close(s.cmds)
	<-s.closed
	return s.db.Close()
}

// ExistingFighterNames returns the set of fighter names already stored, for the
// incremental fighter pass (existing -> update, new -> insert).
func (s *Store) ExistingFighterNames() (map[string]bool, error) {
	return s.querySet("SELECT name FROM fighters")
}

// ExistingEventTitles returns the set of event titles already stored, for the
// newest-first early-stop in the incremental event pass.
func (s *Store) ExistingEventTitles() (map[string]bool, error) {
	return s.querySet("SELECT title FROM events")
}

// querySet runs a single-column query and collects the values into a set.
func (s *Store) querySet(query string) (map[string]bool, error) {
	rows, err := s.db.Query(query)
	if err != nil {
		return nil, fmt.Errorf("query %q: %w", query, err)
	}
	defer rows.Close()

	set := make(map[string]bool)
	for rows.Next() {
		var v string
		if err := rows.Scan(&v); err != nil {
			return nil, fmt.Errorf("scan %q: %w", query, err)
		}
		set[v] = true
	}
	return set, rows.Err()
}

// fighterUpsertSQL upserts a fighter by unique name. On conflict it refreshes
// the record, physical attributes, and career averages — but deliberately does
// NOT touch was_champion / championship_bouts_won, which SaveEvent derives from
// the stored title bouts and which must survive a re-scrape.
const fighterUpsertSQL = `
INSERT INTO fighters (
    name, nickname, nationality, height_in, weight_lbs, reach_in, stance,
    date_of_birth, wins, losses, draws, no_contests,
    slpm, str_acc, sapm, str_def, td_avg, td_acc, td_def, sub_avg
) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
ON CONFLICT(name) DO UPDATE SET
    nickname      = excluded.nickname,
    nationality   = excluded.nationality,
    height_in     = excluded.height_in,
    weight_lbs    = excluded.weight_lbs,
    reach_in      = excluded.reach_in,
    stance        = excluded.stance,
    date_of_birth = excluded.date_of_birth,
    wins          = excluded.wins,
    losses        = excluded.losses,
    draws         = excluded.draws,
    no_contests   = excluded.no_contests,
    slpm    = excluded.slpm,
    str_acc = excluded.str_acc,
    sapm    = excluded.sapm,
    str_def = excluded.str_def,
    td_avg  = excluded.td_avg,
    td_acc  = excluded.td_acc,
    td_def  = excluded.td_def,
    sub_avg = excluded.sub_avg
`

// UpsertFighter inserts or updates one fighter by name, on the writer goroutine.
func (s *Store) UpsertFighter(f model.Fighter) error {
	return s.UpsertFighterCtx(context.Background(), f)
}

// UpsertFighterCtx is UpsertFighter with a parent trace context so the load
// span nests under the caller's extract/transform unit of work.
func (s *Store) UpsertFighterCtx(ctx context.Context, f model.Fighter) error {
	ctx, span := telemetry.StartLoad(ctx, "fighter",
		attribute.String("fighter.name", f.Name),
	)
	defer span.End()

	err := s.submit(func() error {
		_, err := s.db.Exec(fighterUpsertSQL,
			f.Name, f.Nickname, f.Nationality, f.HeightIn, f.WeightLbs, f.ReachIn, f.Stance,
			f.DOB, f.Wins, f.Losses, f.Draws, f.NoContests,
			f.SLpM, f.StrAcc, f.SApM, f.StrDef, f.TDAvg, f.TDAcc, f.TDDef, f.SubAvg,
		)
		if err != nil {
			return fmt.Errorf("upsert fighter %q: %w", f.Name, err)
		}
		return nil
	})
	if err != nil {
		telemetry.RecordError(span, err)
		return err
	}
	telemetry.AddRecords(ctx, "fighter", 1)
	return nil
}

// SavePolicy says what SaveEvent does with a title that is already stored.
type SavePolicy int

const (
	// KeepStored rejects an already-stored title with ErrAlreadyStored and
	// leaves the stored card untouched. Update-latest runs use it, and so does
	// a full run whose card did not fully load.
	KeepStored SavePolicy = iota
	// ReplaceStored replaces an already-stored title in place (a full run).
	ReplaceStored
)

// ErrAlreadyStored is SaveEvent's rejection of an already-stored title under
// KeepStored. It is a deliberate refusal, not a failure.
var ErrAlreadyStored = errors.New("event already stored")

// SaveEvent persists an entire event (the events row, every fights row, and
// every round_stats row) in ONE transaction, on the writer goroutine. What
// happens to a title that is already stored is decided inside that
// transaction by policy: KeepStored rejects it with ErrAlreadyStored, and
// ReplaceStored replaces it in place (the row keeps its event_id, takes the
// new date and location, and its old fights and rounds are swapped for the
// new ones). replaced reports whether a stored event was replaced.
//
// Championship status is derived from the stored fights, never accumulated:
// after the write, every winner of a title bout on the old or new card gets
// championship_bouts_won = their stored title-bout wins and was_champion = 1
// when that is above zero. Saving the same card twice therefore cannot count a
// title twice. Only existing fighters rows are touched; per the contract no
// placeholder rows are created for card-only names.
func (s *Store) SaveEvent(ev model.Event, policy SavePolicy) (replaced bool, err error) {
	return s.SaveEventCtx(context.Background(), ev, policy)
}

// SaveEventCtx is SaveEvent with a parent trace context so the load span
// nests under the caller's event unit of work. The write still runs on the
// single writer goroutine.
func (s *Store) SaveEventCtx(ctx context.Context, ev model.Event, policy SavePolicy) (replaced bool, err error) {
	nRounds := 0
	for _, fight := range ev.Fights {
		nRounds += len(fight.Competitor1.Rounds) + len(fight.Competitor2.Rounds)
	}
	ctx, span := telemetry.StartLoad(ctx, "event",
		attribute.String("event.title", ev.Title),
		attribute.Int("etl.fight_count", len(ev.Fights)),
		attribute.Int("etl.round_count", nRounds),
	)
	defer span.End()

	err = s.submit(func() (err error) {
		tx, err := s.db.Begin()
		if err != nil {
			return fmt.Errorf("begin tx for event %q: %w", ev.Title, err)
		}
		// Roll back on any error; commit only on the happy path.
		defer func() {
			if err != nil {
				_ = tx.Rollback()
			}
		}()
		replaced, err = writeEvent(tx, ev, policy)
		if err != nil {
			return err
		}
		return tx.Commit()
	})
	if errors.Is(err, ErrAlreadyStored) {
		span.SetAttributes(attribute.Bool("etl.rejected", true))
		return false, err
	}
	if err != nil {
		telemetry.RecordError(span, err)
		return false, err
	}
	span.SetAttributes(attribute.Bool("etl.replaced", replaced))
	telemetry.AddRecords(ctx, "event", 1)
	telemetry.AddRecords(ctx, "fight", int64(len(ev.Fights)))
	telemetry.AddRecords(ctx, "round_stat", int64(nRounds))
	return replaced, nil
}

// writeEvent is SaveEvent's body inside the transaction.
func writeEvent(tx *sql.Tx, ev model.Event, policy SavePolicy) (replaced bool, err error) {
	eventID, replaced, err := upsertEventRow(tx, ev, policy)
	if err != nil {
		return false, err
	}
	champions := titleWinners(ev.Fights)
	if replaced {
		previous, err := storedTitleWinners(tx, eventID)
		if err != nil {
			return false, err
		}
		champions = append(champions, previous...)
		if err := deleteEventFights(tx, eventID); err != nil {
			return false, err
		}
	}
	for _, fight := range ev.Fights {
		if err := insertFight(tx, eventID, fight); err != nil {
			return false, err
		}
	}
	for _, name := range champions {
		if err := syncChampionship(tx, name); err != nil {
			return false, err
		}
	}
	return replaced, nil
}

// upsertEventRow inserts the events row and returns its id. For a title that
// is already stored it updates that row's date and location under
// ReplaceStored, and returns ErrAlreadyStored under KeepStored.
func upsertEventRow(tx *sql.Tx, ev model.Event, policy SavePolicy) (eventID int64, replaced bool, err error) {
	err = tx.QueryRow(`SELECT event_id FROM events WHERE title = ?`, ev.Title).Scan(&eventID)
	switch {
	case err == nil && policy == KeepStored:
		return 0, false, fmt.Errorf("%w: %q", ErrAlreadyStored, ev.Title)
	case err == nil:
		if _, err := tx.Exec(`UPDATE events SET date = ?, location = ? WHERE event_id = ?`,
			ev.Date, ev.Location, eventID); err != nil {
			return 0, false, fmt.Errorf("update event %q: %w", ev.Title, err)
		}
		return eventID, true, nil
	case !errors.Is(err, sql.ErrNoRows):
		return 0, false, fmt.Errorf("look up event %q: %w", ev.Title, err)
	}
	res, err := tx.Exec(`INSERT INTO events (title, date, location) VALUES (?,?,?)`,
		ev.Title, ev.Date, ev.Location)
	if err != nil {
		return 0, false, fmt.Errorf("insert event %q: %w", ev.Title, err)
	}
	if eventID, err = res.LastInsertId(); err != nil {
		return 0, false, fmt.Errorf("event id for %q: %w", ev.Title, err)
	}
	return eventID, false, nil
}

// deleteEventFights removes an event's fights and their round_stats. It
// deletes the rounds explicitly rather than relying on ON DELETE CASCADE, so
// the replacement is correct even on a connection without foreign_keys.
func deleteEventFights(tx *sql.Tx, eventID int64) error {
	if _, err := tx.Exec(
		`DELETE FROM round_stats WHERE fight_id IN (SELECT fight_id FROM fights WHERE event_id = ?)`,
		eventID); err != nil {
		return fmt.Errorf("delete rounds of event %d: %w", eventID, err)
	}
	if _, err := tx.Exec(`DELETE FROM fights WHERE event_id = ?`, eventID); err != nil {
		return fmt.Errorf("delete fights of event %d: %w", eventID, err)
	}
	return nil
}

// titleWinners is the winner of every title bout with a winner on the card.
func titleWinners(fights []model.Fight) []string {
	var names []string
	for _, f := range fights {
		if f.TitleBout == 1 && f.WinnerName != "" {
			names = append(names, f.WinnerName)
		}
	}
	return names
}

// storedTitleWinners is titleWinners for the fights stored under eventID.
func storedTitleWinners(tx *sql.Tx, eventID int64) ([]string, error) {
	rows, err := tx.Query(
		`SELECT winner_name FROM fights
		  WHERE event_id = ? AND title_bout = 1 AND winner_name IS NOT NULL AND winner_name != ''`,
		eventID)
	if err != nil {
		return nil, fmt.Errorf("title winners of event %d: %w", eventID, err)
	}
	defer rows.Close()
	var names []string
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			return nil, fmt.Errorf("scan title winner: %w", err)
		}
		names = append(names, name)
	}
	return names, rows.Err()
}

// syncChampionship sets a fighter's championship columns from the stored
// fights: championship_bouts_won is their title-bout wins, was_champion is 1
// when there is at least one. UPDATE-only: a winner without a fighters row is
// left alone (0 rows affected), as the contract intends.
func syncChampionship(tx *sql.Tx, name string) error {
	_, err := tx.Exec(`
UPDATE fighters
   SET championship_bouts_won = (
           SELECT COUNT(*) FROM fights WHERE title_bout = 1 AND winner_name = fighters.name),
       was_champion = EXISTS (
           SELECT 1 FROM fights WHERE title_bout = 1 AND winner_name = fighters.name)
 WHERE name = ?`, name)
	if err != nil {
		return fmt.Errorf("championship update for %q: %w", name, err)
	}
	return nil
}

// insertFight writes one fight row and its two competitors' round_stats rows.
func insertFight(tx *sql.Tx, eventID int64, fight model.Fight) error {
	res, err := tx.Exec(`
INSERT INTO fights (
    event_id, event_name, date, winner_name, loser_name, weight_class,
    title_bout, method, round_ended, time_ended, referee
) VALUES (?,?,?,?,?,?,?,?,?,?,?)`,
		eventID, fight.EventName, fight.Date, fight.WinnerName, fight.LoserName,
		fight.WeightClass, fight.TitleBout, fight.Method, fight.RoundEnded,
		fight.TimeEnded, fight.Referee,
	)
	if err != nil {
		return fmt.Errorf("insert fight (%s) in event %d: %w", fight.WeightClass, eventID, err)
	}
	fightID, err := res.LastInsertId()
	if err != nil {
		return fmt.Errorf("fight id in event %d: %w", eventID, err)
	}

	for _, rs := range fight.Competitor1.Rounds {
		if err := insertRoundStat(tx, fightID, rs); err != nil {
			return err
		}
	}
	for _, rs := range fight.Competitor2.Rounds {
		if err := insertRoundStat(tx, fightID, rs); err != nil {
			return err
		}
	}
	return nil
}

// insertRoundStat writes one round_stats row.
func insertRoundStat(tx *sql.Tx, fightID int64, rs model.RoundStat) error {
	_, err := tx.Exec(`
INSERT INTO round_stats (
    fight_id, fighter_name, result, round_number,
    knockdowns, sub_attempts, reversals, control_time,
    td_landed, td_attempted, td_pct,
    sig_str_landed, sig_str_attempted, sig_str_pct,
    total_str_landed, total_str_attempted, total_str_pct,
    head_landed, head_attempted, head_pct,
    body_landed, body_attempted, body_pct,
    leg_landed, leg_attempted, leg_pct,
    distance_landed, distance_attempted, distance_pct,
    clinch_landed, clinch_attempted, clinch_pct,
    ground_landed, ground_attempted, ground_pct
) VALUES (
    ?,?,?,?,
    ?,?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?,
    ?,?,?
)`,
		fightID, rs.FighterName, rs.Result, rs.RoundNumber,
		rs.Knockdowns, rs.SubAttempts, rs.Reversals, rs.ControlTime,
		rs.TDLanded, rs.TDAttempted, rs.TDPct,
		rs.SigStrLanded, rs.SigStrAttempted, rs.SigStrPct,
		rs.TotalStrLanded, rs.TotalStrAttempted, rs.TotalStrPct,
		rs.HeadLanded, rs.HeadAttempted, rs.HeadPct,
		rs.BodyLanded, rs.BodyAttempted, rs.BodyPct,
		rs.LegLanded, rs.LegAttempted, rs.LegPct,
		rs.DistanceLanded, rs.DistanceAttempted, rs.DistancePct,
		rs.ClinchLanded, rs.ClinchAttempted, rs.ClinchPct,
		rs.GroundLanded, rs.GroundAttempted, rs.GroundPct,
	)
	if err != nil {
		return fmt.Errorf("insert round_stat (%s r%d): %w", rs.FighterName, rs.RoundNumber, err)
	}
	return nil
}
