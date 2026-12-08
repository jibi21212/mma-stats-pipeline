package scrape

import (
	"bufio"
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"

	_ "modernc.org/sqlite"

	"ufcscraper/internal/progress"
)

// site serves the testdata pages with {{BASE}} pointing back at itself:
// a two-fighter index, one event with two bouts. A fight path listed in
// broken answers 404.
func site(t *testing.T, broken string) *httptest.Server {
	t.Helper()
	var requests atomic.Int64
	page := func(name string) string {
		raw, err := os.ReadFile(filepath.Join("testdata", name))
		if err != nil {
			t.Fatal(err)
		}
		return string(raw)
	}
	names := map[string]string{"/fighter/1": "Jon Jones", "/fighter/2": "Ciryl Gane"}
	var srv *httptest.Server
	srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		requests.Add(1)
		var body string
		switch path := r.URL.Path; {
		case path == "/statistics/fighters":
			body = page("fighter_index.html")
		case names[path] != "":
			body = strings.ReplaceAll(page("fighter.html"), "{{NAME}}", names[path])
		case path == "/statistics/events/completed":
			body = page("event_listing.html")
		case path == "/event/1":
			body = page("event.html")
		case strings.HasPrefix(path, "/fight/") && path != broken:
			body = page("fight.html")
		default:
			http.NotFound(w, r)
			return
		}
		_, _ = w.Write([]byte(strings.ReplaceAll(body, "{{BASE}}", srv.URL)))
	}))
	t.Cleanup(srv.Close)
	return srv
}

// event is one decoded progress line (the union of every event's fields).
type event struct {
	Type     string `json:"type"`
	Workers  int    `json:"workers"`
	Mode     string `json:"mode"`
	Stage    string `json:"stage"`
	Total    int    `json:"total"`
	Worker   *int   `json:"worker"`
	State    string `json:"state"`
	Job      string `json:"job"`
	Label    string `json:"label"`
	Done     int64  `json:"done"`
	Failed   int64  `json:"failed"`
	Rejected int64  `json:"rejected"`
	progress.Summary
}

func scrapeOnce(t *testing.T, srv *httptest.Server, dbPath string) []event {
	t.Helper()
	return scrape(t, srv, dbPath, false)
}

// scrape runs the pipeline once (a full run when full is set) and returns
// its decoded progress lines.
func scrape(t *testing.T, srv *httptest.Server, dbPath string, full bool) []event {
	t.Helper()
	var out bytes.Buffer
	cfg := Config{Letter: "j", Concurrency: 3, Rate: 1000, DBPath: dbPath, SiteURL: srv.URL, Full: full}
	if err := Run(context.Background(), cfg, progress.NewJSON(&out)); err != nil {
		t.Fatalf("run: %v", err)
	}
	var events []event
	scanner := bufio.NewScanner(&out)
	for scanner.Scan() {
		var e event
		if err := json.Unmarshal(scanner.Bytes(), &e); err != nil {
			t.Fatalf("bad progress line %q: %v", scanner.Text(), err)
		}
		events = append(events, e)
	}
	return events
}

func count(t *testing.T, dbPath, table string) int {
	t.Helper()
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var n int
	if err := db.QueryRow("SELECT COUNT(*) FROM " + table).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n
}

// lastCount is the final count event of a stage.
func lastCount(events []event, stage string) (event, bool) {
	var found event
	ok := false
	for _, e := range events {
		if e.Type == "count" && e.Stage == stage {
			found, ok = e, true
		}
	}
	return found, ok
}

// checkWorkers asserts every busy event is matched by an idle event on the
// same worker before that worker goes busy again, and ids stay in range.
func checkWorkers(t *testing.T, events []event, workers int) {
	t.Helper()
	busy := map[int]bool{}
	for _, e := range events {
		if e.Type != "worker" {
			continue
		}
		id := *e.Worker
		if id < 0 || id >= workers {
			t.Errorf("worker id %d outside 0..%d", id, workers-1)
		}
		switch e.State {
		case "busy":
			if busy[id] {
				t.Errorf("worker %d went busy twice without going idle", id)
			}
			if e.Job == "" || e.Label == "" {
				t.Errorf("busy event without job/label: %+v", e)
			}
			busy[id] = true
		case "idle":
			if !busy[id] {
				t.Errorf("worker %d went idle without being busy", id)
			}
			busy[id] = false
		}
	}
	for id, b := range busy {
		if b {
			t.Errorf("worker %d still busy at the end", id)
		}
	}
}

func TestRunScrapesEverythingAndReportsProgress(t *testing.T) {
	srv := site(t, "")
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	events := scrapeOnce(t, srv, dbPath)

	if got := [3]int{count(t, dbPath, "fighters"), count(t, dbPath, "events"), count(t, dbPath, "fights")}; got != [3]int{2, 1, 2} {
		t.Fatalf("fighters/events/fights = %v, want [2 1 2]", got)
	}
	if events[0].Type != "start" || events[0].Workers != 3 || events[0].Mode != "incremental" {
		t.Fatalf("first event %+v, want start with 3 workers, incremental", events[0])
	}
	checkWorkers(t, events, 3)

	fighters, ok := lastCount(events, progress.StageFighters)
	if !ok || fighters.Done != 2 || fighters.Total != 2 || fighters.Failed != 0 {
		t.Errorf("fighters progress %+v, want 2/2 done", fighters)
	}
	eventsDone, ok := lastCount(events, progress.StageEvents)
	if !ok || eventsDone.Done != 1 || eventsDone.Total != 0 {
		t.Errorf("events progress %+v, want 1 done of an unknown total", eventsDone)
	}
	if _, refreshed := lastCount(events, progress.StageRefresh); refreshed {
		t.Error("both fighters were fetched fresh, so nobody needs a refresh")
	}

	last := events[len(events)-1]
	if last.Type != "finish" || last.FightersNew != 2 || last.EventsNew != 1 || last.FightersFailed != 0 {
		t.Errorf("finish %+v, want 2 new fighters and 1 new event", last)
	}
}

func TestIncrementalRerunSkipsWhatIsStored(t *testing.T) {
	srv := site(t, "")
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	scrapeOnce(t, srv, dbPath)
	events := scrapeOnce(t, srv, dbPath)

	last := events[len(events)-1]
	if last.FightersNew != 0 || last.FightersSkipped != 2 || last.EventsNew != 0 || last.EventsSkipped != 1 {
		t.Errorf("rerun finish %+v, want everything skipped", last)
	}
	if n := count(t, dbPath, "fights"); n != 2 {
		t.Errorf("fights = %d after a rerun, want still 2", n)
	}
}

// A full run re-fetches every stored event and must replace it in place: the
// event is counted as refreshed (not new, not failed), the row counts stay put,
// and the title-bout credit is not counted twice. The fixture card has two
// title bouts, both won by Jon Jones, so he has exactly two championship wins.
func TestFullRerunReplacesStoredEvents(t *testing.T) {
	srv := site(t, "")
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	rows := func() [3]int {
		return [3]int{count(t, dbPath, "events"), count(t, dbPath, "fights"), count(t, dbPath, "round_stats")}
	}
	scrapeOnce(t, srv, dbPath)
	before := rows()
	events := scrape(t, srv, dbPath, true)

	last := events[len(events)-1]
	if last.EventsNew != 0 || last.EventsRefreshed != 1 || last.EventsFailed != 0 {
		t.Errorf("full rerun finish %+v, want the stored event refreshed", last)
	}
	if done, ok := lastCount(events, progress.StageEvents); !ok || done.Done != 1 || done.Failed != 0 {
		t.Errorf("events progress %+v, want 1 done, 0 failed", done)
	}
	if after := rows(); after != before || after[0] != 1 || after[1] != 2 {
		t.Errorf("events/fights/round_stats = %v after a full rerun, want %v (1 event, 2 fights)", after, before)
	}
	if won := championshipWins(t, dbPath, "Jon Jones"); won != 2 {
		t.Errorf("Jon Jones championship_bouts_won = %d after a full rerun, want 2", won)
	}
}

func championshipWins(t *testing.T, dbPath, name string) int {
	t.Helper()
	db, err := sql.Open("sqlite", dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var n int
	if err := db.QueryRow(`SELECT championship_bouts_won FROM fighters WHERE name = ?`, name).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n
}

func TestFullRerunKeepsAStoredCardWhenABoutFails(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	scrapeOnce(t, site(t, ""), dbPath)
	rounds := count(t, dbPath, "round_stats")
	events := scrape(t, site(t, "/fight/2"), dbPath, true)

	last := events[len(events)-1]
	if last.EventsNew != 0 || last.EventsRefreshed != 0 || last.EventsRejected != 1 || last.EventsFailed != 0 {
		t.Errorf("finish %+v, want the stored event rejected (not failed)", last)
	}
	if done, ok := lastCount(events, progress.StageEvents); !ok || done.Rejected != 1 || done.Failed != 0 {
		t.Errorf("events progress %+v, want 1 rejected, 0 failed", done)
	}
	if fights, got := count(t, dbPath, "fights"), count(t, dbPath, "round_stats"); fights != 2 || got != rounds {
		t.Errorf("fights/round_stats = %d/%d, want 2/%d untouched", fights, got, rounds)
	}
	if won := championshipWins(t, dbPath, "Jon Jones"); won != 2 {
		t.Errorf("Jon Jones championship_bouts_won = %d, want 2", won)
	}
}

// When no bout loads nothing was re-scraped, so the event counts as failed
// rather than rejected, and the stored card stays.
func TestFullRerunFailsAStoredCardWhenEveryBoutFails(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	scrapeOnce(t, site(t, ""), dbPath)
	rounds := count(t, dbPath, "round_stats")
	srv := site(t, "")
	pages := srv.Config.Handler
	srv.Config.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasPrefix(r.URL.Path, "/fight/") {
			http.NotFound(w, r)
			return
		}
		pages.ServeHTTP(w, r)
	})
	events := scrape(t, srv, dbPath, true)

	last := events[len(events)-1]
	if last.EventsRefreshed != 0 || last.EventsRejected != 0 || last.EventsFailed != 1 {
		t.Errorf("finish %+v, want the stored event failed (not rejected)", last)
	}
	if fights, got := count(t, dbPath, "fights"), count(t, dbPath, "round_stats"); fights != 2 || got != rounds {
		t.Errorf("fights/round_stats = %d/%d, want 2/%d untouched", fights, got, rounds)
	}
}

// An update-latest run never replaces a stored event. Here the listing names
// the same card twice (as /event/1 and /event/2), so the second copy reaches
// the save after the first was stored: it is rejected, recorded as rejected
// rather than failed, and the stored card is untouched.
func TestUpdateLatestRejectsAnEventStoredDuringTheRun(t *testing.T) {
	srv := site(t, "")
	pages := srv.Config.Handler
	srv.Config.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/statistics/events/completed":
			_, _ = fmt.Fprintf(w, `<html><body><div class="b-statistics__inner">
<table class="b-statistics__table-events"><tbody>
<tr class="b-statistics__table-row"><th>header</th></tr>
<tr class="b-statistics__table-row"><td><a href="%[1]s/event/1">UFC 285</a></td></tr>
<tr class="b-statistics__table-row"><td><a href="%[1]s/event/2">UFC 285</a></td></tr>
</tbody></table></div></body></html>`, srv.URL)
		case "/event/2":
			r.URL.Path = "/event/1"
			pages.ServeHTTP(w, r)
		default:
			pages.ServeHTTP(w, r)
		}
	})
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	events := scrapeOnce(t, srv, dbPath)

	last := events[len(events)-1]
	if last.EventsNew != 1 || last.EventsRefreshed != 0 || last.EventsRejected != 1 || last.EventsFailed != 0 {
		t.Errorf("finish %+v, want 1 new and 1 rejected event, none failed", last)
	}
	if done, ok := lastCount(events, progress.StageEvents); !ok || done.Done != 2 || done.Rejected != 1 || done.Failed != 0 {
		t.Errorf("events progress %+v, want 2 done, 1 rejected, 0 failed", done)
	}
	if got := [2]int{count(t, dbPath, "events"), count(t, dbPath, "fights")}; got != [2]int{1, 2} {
		t.Errorf("events/fights = %v, want the one card stored once", got)
	}
	if won := championshipWins(t, dbPath, "Jon Jones"); won != 2 {
		t.Errorf("Jon Jones championship_bouts_won = %d, want 2", won)
	}
}

func TestACancelledRunSavesNothing(t *testing.T) {
	srv := site(t, "")
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	pages := srv.Config.Handler
	srv.Config.Handler = http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path == "/fight/2" {
			cancel()
		}
		pages.ServeHTTP(w, r)
	})
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	var out bytes.Buffer
	cfg := Config{Letter: "j", Concurrency: 1, Rate: 1000, DBPath: dbPath, SiteURL: srv.URL}

	if err := Run(ctx, cfg, progress.NewJSON(&out)); !errors.Is(err, context.Canceled) {
		t.Fatalf("run: %v, want context.Canceled", err)
	}
	if events, fights := count(t, dbPath, "events"), count(t, dbPath, "fights"); events != 0 || fights != 0 {
		t.Errorf("events/fights = %d/%d after a cancelled run, want 0/0", events, fights)
	}
}

func TestAFailedBoutDoesNotLoseTheEvent(t *testing.T) {
	srv := site(t, "/fight/2")
	dbPath := filepath.Join(t.TempDir(), "ufc.db")
	events := scrapeOnce(t, srv, dbPath)

	if n := count(t, dbPath, "fights"); n != 1 {
		t.Fatalf("fights = %d, want the one bout that loaded", n)
	}
	last := events[len(events)-1]
	if last.EventsNew != 1 || last.EventsFailed != 0 {
		t.Errorf("finish %+v, want the event saved", last)
	}
	checkWorkers(t, events, 3)
}
