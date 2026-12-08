// Package progress reports what the scraper is doing, for front ends such as
// the TUI's live worker view.
//
// With --progress=json the scraper writes one JSON object per line to stdout
// (human-readable logs stay on stderr). Every object has a "type":
//
//	{"type":"start","workers":16,"mode":"incremental"}
//	{"type":"stage","stage":"fighters","total":340}
//	{"type":"worker","worker":3,"state":"busy","job":"fighter","label":"Jon Jones"}
//	{"type":"worker","worker":3,"state":"idle"}
//	{"type":"count","stage":"events","done":12,"failed":1,"rejected":0,"total":340}
//	{"type":"finish","fighters_new":2,...,"elapsed_ms":5120}
//
// Worker ids run from 0 to workers-1; a busy event is always followed by an
// idle event for the same worker. A total of 0 means "not known up front"
// (an incremental events stage stops at the first already-stored event).
// "rejected" counts items deliberately not saved: an event that is already
// stored and that this run may not replace. It is never a failure.
package progress

import (
	"encoding/json"
	"io"
	"sync"
)

// Stage names, as reported in stage and count events.
const (
	StageFighters = "fighters"
	StageEvents   = "events"
	StageRefresh  = "refresh"
)

// Job says what a busy worker is fetching.
type Job string

// The kinds of work a worker does.
const (
	JobIndex   Job = "index"
	JobFighter Job = "fighter"
	JobEvent   Job = "event"
	JobFight   Job = "fight"
)

// Counts is a stage's progress so far.
type Counts struct {
	Done     int64 `json:"done"`
	Failed   int64 `json:"failed"`
	Rejected int64 `json:"rejected"`
	Total    int   `json:"total"`
}

// Summary is the run's final tally.
type Summary struct {
	FightersNew       int64 `json:"fighters_new"`
	FightersRefreshed int64 `json:"fighters_refreshed"`
	FightersSkipped   int64 `json:"fighters_skipped"`
	FightersFailed    int64 `json:"fighters_failed"`
	EventsNew         int64 `json:"events_new"`
	EventsRefreshed   int64 `json:"events_refreshed"`
	EventsRejected    int64 `json:"events_rejected"`
	EventsSkipped     int64 `json:"events_skipped"`
	EventsFailed      int64 `json:"events_failed"`
	ElapsedMS         int64 `json:"elapsed_ms"`
}

// Reporter receives progress as the pipeline runs. Implementations must be
// safe for concurrent use: workers report from their own goroutines.
type Reporter interface {
	// Start announces the run: how many worker slots exist and the mode
	// ("incremental" or "full").
	Start(workers int, mode string)
	// Stage announces a stage and its total work items (0 = unknown).
	Stage(stage string, total int)
	// Busy marks a worker as working on one item.
	Busy(worker int, job Job, label string)
	// Idle marks a worker as free again.
	Idle(worker int)
	// Count reports a stage's progress.
	Count(stage string, counts Counts)
	// Finish reports the final tally.
	Finish(summary Summary)
}

// Nop returns a Reporter that discards everything.
func Nop() Reporter { return nop{} }

type nop struct{}

func (nop) Start(int, string)     {}
func (nop) Stage(string, int)     {}
func (nop) Busy(int, Job, string) {}
func (nop) Idle(int)              {}
func (nop) Count(string, Counts)  {}
func (nop) Finish(Summary)        {}

// NewJSON returns a Reporter that writes one JSON event per line to w.
// Write errors are ignored: progress is advisory and must never stop a run.
func NewJSON(w io.Writer) Reporter {
	return &jsonReporter{enc: json.NewEncoder(w)}
}

type jsonReporter struct {
	mu  sync.Mutex
	enc *json.Encoder
}

func (r *jsonReporter) emit(event any) {
	r.mu.Lock()
	defer r.mu.Unlock()
	_ = r.enc.Encode(event)
}

func (r *jsonReporter) Start(workers int, mode string) {
	r.emit(struct {
		Type    string `json:"type"`
		Workers int    `json:"workers"`
		Mode    string `json:"mode"`
	}{"start", workers, mode})
}

func (r *jsonReporter) Stage(stage string, total int) {
	r.emit(struct {
		Type  string `json:"type"`
		Stage string `json:"stage"`
		Total int    `json:"total"`
	}{"stage", stage, total})
}

func (r *jsonReporter) Busy(worker int, job Job, label string) {
	r.emit(struct {
		Type   string `json:"type"`
		Worker int    `json:"worker"`
		State  string `json:"state"`
		Job    Job    `json:"job"`
		Label  string `json:"label"`
	}{"worker", worker, "busy", job, label})
}

func (r *jsonReporter) Idle(worker int) {
	r.emit(struct {
		Type   string `json:"type"`
		Worker int    `json:"worker"`
		State  string `json:"state"`
	}{"worker", worker, "idle"})
}

func (r *jsonReporter) Count(stage string, counts Counts) {
	r.emit(struct {
		Type  string `json:"type"`
		Stage string `json:"stage"`
		Counts
	}{"count", stage, counts})
}

func (r *jsonReporter) Finish(summary Summary) {
	r.emit(struct {
		Type string `json:"type"`
		Summary
	}{"finish", summary})
}
