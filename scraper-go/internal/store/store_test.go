package store

import (
	"database/sql"
	"errors"
	"path/filepath"
	"testing"

	"ufcscraper/internal/model"
)

// openTemp opens a store backed by a temp-file DB (a real file, not :memory:,
// so the single-connection WAL setup is exercised as in production). The store
// is closed automatically when the test ends.
func openTemp(t *testing.T) *Store {
	t.Helper()
	path := filepath.Join(t.TempDir(), "test.db")
	s, err := Open(path)
	if err != nil {
		t.Fatalf("Open: %v", err)
	}
	t.Cleanup(func() { s.Close() })
	return s
}

func TestUpsertFighter_InsertAndReadBack(t *testing.T) {
	s := openTemp(t)

	f := model.Fighter{
		Name:        "Jon Jones",
		Nickname:    sql.NullString{String: "Bones", Valid: true},
		Nationality: "Unlisted",
		HeightIn:    sql.NullInt64{Int64: 76, Valid: true},
		WeightLbs:   sql.NullInt64{Int64: 205, Valid: true},
		ReachIn:     sql.NullInt64{Int64: 84, Valid: true},
		Stance:      sql.NullString{String: "Orthodox", Valid: true},
		DOB:         sql.NullString{String: "1987-07-19", Valid: true},
		Wins:        27, Losses: 1, Draws: 0, NoContests: 1,
		SLpM:   sql.NullFloat64{Float64: 4.30, Valid: true},
		StrAcc: sql.NullFloat64{Float64: 0.57, Valid: true},
		// Leave SApM NULL on purpose to verify NULL round-trips distinct from 0.
	}
	if err := s.UpsertFighter(f); err != nil {
		t.Fatalf("UpsertFighter: %v", err)
	}

	names, err := s.ExistingFighterNames()
	if err != nil {
		t.Fatalf("ExistingFighterNames: %v", err)
	}
	if !names["Jon Jones"] {
		t.Fatalf("expected Jon Jones in name set, got %v", names)
	}

	var (
		name     string
		height   sql.NullInt64
		strAcc   sql.NullFloat64
		sapm     sql.NullFloat64
		wins     int
		champ    int
		boutsWon int
	)
	row := s.db.QueryRow(
		`SELECT name, height_in, str_acc, sapm, wins, was_champion, championship_bouts_won
		   FROM fighters WHERE name = ?`, "Jon Jones")
	if err := row.Scan(&name, &height, &strAcc, &sapm, &wins, &champ, &boutsWon); err != nil {
		t.Fatalf("scan fighter: %v", err)
	}
	if name != "Jon Jones" || !height.Valid || height.Int64 != 76 {
		t.Errorf("name/height = %q/%+v", name, height)
	}
	if !strAcc.Valid || strAcc.Float64 != 0.57 {
		t.Errorf("str_acc = %+v, want 0.57", strAcc)
	}
	if sapm.Valid {
		t.Errorf("sapm = %+v, want NULL (distinct from 0)", sapm)
	}
	if wins != 27 {
		t.Errorf("wins = %d, want 27", wins)
	}
	if champ != 0 || boutsWon != 0 {
		t.Errorf("champ/boutsWon = %d/%d, want 0/0 before any title bout", champ, boutsWon)
	}

	// Upsert again with updated record; verify it updates in place (no dup).
	f.Wins = 28
	if err := s.UpsertFighter(f); err != nil {
		t.Fatalf("second UpsertFighter: %v", err)
	}
	var count, winsAfter int
	if err := s.db.QueryRow(`SELECT COUNT(*), MAX(wins) FROM fighters WHERE name=?`, "Jon Jones").
		Scan(&count, &winsAfter); err != nil {
		t.Fatalf("scan count: %v", err)
	}
	if count != 1 {
		t.Errorf("row count = %d, want 1 (upsert, not insert)", count)
	}
	if winsAfter != 28 {
		t.Errorf("wins after upsert = %d, want 28", winsAfter)
	}
}

func TestSaveEvent_InsertAndReadBack(t *testing.T) {
	s := openTemp(t)

	// Seed the winner so the champion-status update has a row to touch.
	if err := s.UpsertFighter(model.Fighter{Name: "Jon Jones", Nationality: "Unlisted"}); err != nil {
		t.Fatalf("seed fighter: %v", err)
	}

	ev := model.Event{
		Title:    "UFC 285: Jones vs Gane",
		Date:     "2023-03-04",
		Location: "Las Vegas, Nevada, USA",
		Fights: []model.Fight{
			{
				EventName:   "UFC 285",
				Date:        "2023-03-04",
				WinnerName:  "Jon Jones",
				LoserName:   "Ciryl Gane",
				WeightClass: "UFC Heavyweight Title Bout",
				TitleBout:   1,
				Method:      "Submission",
				RoundEnded:  1,
				TimeEnded:   124,
				Referee:     "Marc Goddard",
				Competitor1: model.Competitor{
					FighterName: "Jon Jones",
					Rounds: []model.RoundStat{
						{FighterName: "Jon Jones", Result: "w", RoundNumber: 1,
							Knockdowns: 1, SubAttempts: 1, ControlTime: 84,
							TDLanded: 1, TDAttempted: 2, TDPct: 0.5,
							SigStrLanded: 10, SigStrAttempted: 20, SigStrPct: 0.5,
							HeadLanded: 6, HeadAttempted: 10, HeadPct: 0.6},
					},
				},
				Competitor2: model.Competitor{
					FighterName: "Ciryl Gane",
					Rounds: []model.RoundStat{
						{FighterName: "Ciryl Gane", Result: "l", RoundNumber: 1},
					},
				},
			},
		},
	}
	if _, err := s.SaveEvent(ev, KeepStored); err != nil {
		t.Fatalf("SaveEvent: %v", err)
	}

	// Event row round-trips.
	titles, err := s.ExistingEventTitles()
	if err != nil {
		t.Fatalf("ExistingEventTitles: %v", err)
	}
	if !titles["UFC 285: Jones vs Gane"] {
		t.Fatalf("expected event title in set, got %v", titles)
	}

	var loc, date string
	if err := s.db.QueryRow(`SELECT date, location FROM events WHERE title=?`,
		"UFC 285: Jones vs Gane").Scan(&date, &loc); err != nil {
		t.Fatalf("scan event: %v", err)
	}
	if date != "2023-03-04" || loc != "Las Vegas, Nevada, USA" {
		t.Errorf("event date/loc = %q/%q", date, loc)
	}

	// One fight, title bout flagged.
	var fightCount, titleBout int
	var winner string
	if err := s.db.QueryRow(
		`SELECT COUNT(*), MAX(title_bout), MAX(winner_name) FROM fights`).
		Scan(&fightCount, &titleBout, &winner); err != nil {
		t.Fatalf("scan fights: %v", err)
	}
	if fightCount != 1 || titleBout != 1 || winner != "Jon Jones" {
		t.Errorf("fights: count=%d title=%d winner=%q", fightCount, titleBout, winner)
	}

	// Two round_stats rows (one per competitor), with the head-strike values.
	var rsCount int
	if err := s.db.QueryRow(`SELECT COUNT(*) FROM round_stats`).Scan(&rsCount); err != nil {
		t.Fatalf("scan round_stats count: %v", err)
	}
	if rsCount != 2 {
		t.Errorf("round_stats count = %d, want 2", rsCount)
	}

	var head, headAtt int
	var headPct float64
	var result string
	if err := s.db.QueryRow(
		`SELECT result, head_landed, head_attempted, head_pct
		   FROM round_stats WHERE fighter_name=?`, "Jon Jones").
		Scan(&result, &head, &headAtt, &headPct); err != nil {
		t.Fatalf("scan round_stat: %v", err)
	}
	if result != "w" || head != 6 || headAtt != 10 || headPct != 0.6 {
		t.Errorf("round_stat = result %q head %d/%d/%v, want w 6/10/0.6", result, head, headAtt, headPct)
	}

	// Champion status: title bout with a winner bumped the winner's fields.
	var champ, boutsWon int
	if err := s.db.QueryRow(
		`SELECT was_champion, championship_bouts_won FROM fighters WHERE name=?`,
		"Jon Jones").Scan(&champ, &boutsWon); err != nil {
		t.Fatalf("scan champion: %v", err)
	}
	if champ != 1 || boutsWon != 1 {
		t.Errorf("champion status = %d/%d, want 1/1", champ, boutsWon)
	}

	// Per the contract, no placeholder fighter row is created for the loser.
	loserNames, _ := s.ExistingFighterNames()
	if loserNames["Ciryl Gane"] {
		t.Errorf("loser should NOT have a fighters row (no placeholder rows)")
	}
}

// titleFight is a one-round title bout between winner and loser.
func titleFight(winner, loser string) model.Fight {
	return model.Fight{
		EventName: "UFC 285", Date: "2023-03-04",
		WinnerName: winner, LoserName: loser,
		WeightClass: "UFC Heavyweight Title Bout", TitleBout: 1,
		Method: "Submission", RoundEnded: 1, TimeEnded: 124,
		Competitor1: model.Competitor{FighterName: winner, Rounds: []model.RoundStat{
			{FighterName: winner, Result: "w", RoundNumber: 1},
		}},
		Competitor2: model.Competitor{FighterName: loser, Rounds: []model.RoundStat{
			{FighterName: loser, Result: "l", RoundNumber: 1},
		}},
	}
}

// championship reads a fighter's (was_champion, championship_bouts_won).
func championship(t *testing.T, s *Store, name string) [2]int {
	t.Helper()
	var c [2]int
	if err := s.db.QueryRow(
		`SELECT was_champion, championship_bouts_won FROM fighters WHERE name = ?`, name,
	).Scan(&c[0], &c[1]); err != nil {
		t.Fatalf("scan champion %s: %v", name, err)
	}
	return c
}

// Saving an event that is already stored (a --full rescrape) replaces it in
// place: same event row (id kept, details updated), the old fights and rounds
// swapped for the new ones, and the championship credit following the stored
// fights rather than being counted again.
func TestSaveEvent_ReplacesAStoredEvent(t *testing.T) {
	s := openTemp(t)
	for _, name := range []string{"Jon Jones", "Ciryl Gane"} {
		if err := s.UpsertFighter(model.Fighter{Name: name, Nationality: "Unlisted"}); err != nil {
			t.Fatalf("seed %s: %v", name, err)
		}
	}
	const title = "UFC 285: Jones vs Gane"
	first := model.Event{Title: title, Date: "2023-03-04", Location: "Las Vegas",
		Fights: []model.Fight{titleFight("Jon Jones", "Ciryl Gane")}}
	replaced, err := s.SaveEvent(first, ReplaceStored)
	if err != nil || replaced {
		t.Fatalf("first SaveEvent = (replaced %v, %v), want a fresh insert", replaced, err)
	}
	var firstID int64
	if err := s.db.QueryRow(`SELECT event_id FROM events WHERE title = ?`, title).Scan(&firstID); err != nil {
		t.Fatal(err)
	}

	// The re-scraped card: a new location, the title result reversed, and an
	// extra non-title bout.
	undercard := titleFight("Alex Pereira", "Jiri Prochazka")
	undercard.TitleBout = 0
	second := model.Event{Title: title, Date: "2023-03-04", Location: "Paradise, Nevada",
		Fights: []model.Fight{titleFight("Ciryl Gane", "Jon Jones"), undercard}}
	replaced, err = s.SaveEvent(second, ReplaceStored)
	if err != nil || !replaced {
		t.Fatalf("second SaveEvent = (replaced %v, %v), want a replacement", replaced, err)
	}

	var events, id int64
	var location string
	if err := s.db.QueryRow(`SELECT COUNT(*), MAX(event_id), MAX(location) FROM events`).
		Scan(&events, &id, &location); err != nil {
		t.Fatal(err)
	}
	if events != 1 || id != firstID || location != "Paradise, Nevada" {
		t.Errorf("events: count %d, id %d (was %d), location %q; want 1 row, same id, new location",
			events, id, firstID, location)
	}
	var fights, rounds, orphans int
	if err := s.db.QueryRow(`SELECT
		(SELECT COUNT(*) FROM fights),
		(SELECT COUNT(*) FROM round_stats),
		(SELECT COUNT(*) FROM round_stats WHERE fight_id NOT IN (SELECT fight_id FROM fights))`).
		Scan(&fights, &rounds, &orphans); err != nil {
		t.Fatal(err)
	}
	if fights != 2 || rounds != 4 || orphans != 0 {
		t.Errorf("fights %d, round_stats %d, orphaned rounds %d; want 2, 4, 0", fights, rounds, orphans)
	}
	if got := championship(t, s, "Ciryl Gane"); got != [2]int{1, 1} {
		t.Errorf("Gane champion = %v, want [1 1] (won the stored title bout)", got)
	}
	if got := championship(t, s, "Jon Jones"); got != [2]int{0, 0} {
		t.Errorf("Jones champion = %v, want [0 0] (no stored title win left)", got)
	}
}

// Saving the same card twice leaves the championship count where one save
// put it.
func TestSaveEvent_ResavingDoesNotDoubleCountTitles(t *testing.T) {
	s := openTemp(t)
	if err := s.UpsertFighter(model.Fighter{Name: "Jon Jones", Nationality: "Unlisted"}); err != nil {
		t.Fatal(err)
	}
	ev := model.Event{Title: "UFC 285", Date: "2023-03-04",
		Fights: []model.Fight{titleFight("Jon Jones", "Ciryl Gane")}}
	for i := 0; i < 3; i++ {
		if _, err := s.SaveEvent(ev, ReplaceStored); err != nil {
			t.Fatalf("save %d: %v", i+1, err)
		}
	}
	if got := championship(t, s, "Jon Jones"); got != [2]int{1, 1} {
		t.Errorf("Jones champion = %v after three saves of one title win, want [1 1]", got)
	}
}

// Under KeepStored (an update-latest run, or a full run whose card did not
// fully load) an already-stored title is rejected with ErrAlreadyStored and
// the stored card is left exactly as it was.
func TestSaveEvent_KeepStoredRejectsAStoredTitle(t *testing.T) {
	s := openTemp(t)
	if err := s.UpsertFighter(model.Fighter{Name: "Jon Jones", Nationality: "Unlisted"}); err != nil {
		t.Fatal(err)
	}
	const title = "UFC 285: Jones vs Gane"
	stored := model.Event{Title: title, Date: "2023-03-04", Location: "Las Vegas",
		Fights: []model.Fight{titleFight("Jon Jones", "Ciryl Gane")}}
	if replaced, err := s.SaveEvent(stored, KeepStored); err != nil || replaced {
		t.Fatalf("first save = (replaced %v, %v), want a fresh insert", replaced, err)
	}

	rescraped := model.Event{Title: title, Date: "2023-03-04", Location: "Elsewhere",
		Fights: []model.Fight{titleFight("Ciryl Gane", "Jon Jones"), titleFight("A", "B")}}
	replaced, err := s.SaveEvent(rescraped, KeepStored)
	if !errors.Is(err, ErrAlreadyStored) || replaced {
		t.Fatalf("second save = (replaced %v, %v), want ErrAlreadyStored", replaced, err)
	}

	var location string
	var fights, rounds int
	if err := s.db.QueryRow(`SELECT
		(SELECT location FROM events WHERE title = ?),
		(SELECT COUNT(*) FROM fights),
		(SELECT COUNT(*) FROM round_stats)`, title).Scan(&location, &fights, &rounds); err != nil {
		t.Fatal(err)
	}
	if location != "Las Vegas" || fights != 1 || rounds != 2 {
		t.Errorf("stored card = location %q, %d fights, %d rounds; want Las Vegas, 1, 2 untouched",
			location, fights, rounds)
	}
	if got := championship(t, s, "Jon Jones"); got != [2]int{1, 1} {
		t.Errorf("Jones champion = %v, want [1 1] untouched", got)
	}
}
