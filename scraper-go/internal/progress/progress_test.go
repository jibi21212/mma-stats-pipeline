package progress

import (
	"bytes"
	"strings"
	"testing"
)

// The wire format is a contract with the TUI (crates/mma-tui/src/scrape_monitor.rs),
// so each event is checked against its exact documented line.
func TestJSONReporterWritesTheDocumentedLines(t *testing.T) {
	var buf bytes.Buffer
	r := NewJSON(&buf)
	r.Start(16, "incremental")
	r.Stage(StageFighters, 340)
	r.Busy(0, JobFighter, "Jon Jones")
	r.Idle(0)
	r.Count(StageEvents, Counts{Done: 12, Failed: 1, Rejected: 2, Total: 340})
	r.Finish(Summary{FightersNew: 2, EventsNew: 1, EventsRejected: 2, ElapsedMS: 5120})

	want := []string{
		`{"type":"start","workers":16,"mode":"incremental"}`,
		`{"type":"stage","stage":"fighters","total":340}`,
		`{"type":"worker","worker":0,"state":"busy","job":"fighter","label":"Jon Jones"}`,
		`{"type":"worker","worker":0,"state":"idle"}`,
		`{"type":"count","stage":"events","done":12,"failed":1,"rejected":2,"total":340}`,
		`{"type":"finish","fighters_new":2,"fighters_refreshed":0,"fighters_skipped":0,"fighters_failed":0,"events_new":1,"events_refreshed":0,"events_rejected":2,"events_skipped":0,"events_failed":0,"elapsed_ms":5120}`,
	}
	got := strings.Split(strings.TrimRight(buf.String(), "\n"), "\n")
	if len(got) != len(want) {
		t.Fatalf("got %d lines, want %d:\n%s", len(got), len(want), buf.String())
	}
	for i := range want {
		if got[i] != want[i] {
			t.Errorf("line %d:\n got  %s\n want %s", i, got[i], want[i])
		}
	}
}

func TestNopReporterIsSilent(t *testing.T) {
	r := Nop()
	r.Start(1, "full")
	r.Busy(0, JobIndex, "letter a")
	r.Idle(0)
	r.Finish(Summary{})
}
