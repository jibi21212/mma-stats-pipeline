package scrape

import (
	"sync"
	"sync/atomic"

	"ufcscraper/internal/progress"
)

// stageStats are a stage's counters, shared by its workers.
type stageStats struct {
	created  atomic.Int64 // new fighters / new events
	updated  atomic.Int64 // fighters refreshed, or stored items re-fetched under --full
	skipped  atomic.Int64 // already stored (fighters) / the early stop (events)
	failed   atomic.Int64
	rejected atomic.Int64 // deliberately not saved (an event this run may not replace)
	done     atomic.Int64 // items finished this stage, however they ended

	publishing sync.Mutex // keeps published counts in order
}

// itemResult is how one stage item ended.
type itemResult int

const (
	itemOK itemResult = iota
	itemFailed
	// itemRejected is an item deliberately not saved, which is not a failure.
	itemRejected
)

// okOrFailed is itemOK when ok, else itemFailed.
func okOrFailed(ok bool) itemResult {
	if ok {
		return itemOK
	}
	return itemFailed
}

// finish records one finished item and reports the stage's progress.
func (s *stageStats) finish(report progress.Reporter, stage string, result itemResult, total int) {
	s.publishing.Lock()
	defer s.publishing.Unlock()
	switch result {
	case itemFailed:
		s.failed.Add(1)
	case itemRejected:
		s.rejected.Add(1)
	}
	report.Count(stage, progress.Counts{
		Done:     s.done.Add(1),
		Failed:   s.failed.Load(),
		Rejected: s.rejected.Load(),
		Total:    total,
	})
}

// nameSet is a set of names safe for concurrent use.
type nameSet struct {
	mu    sync.Mutex
	names map[string]bool
}

func newNameSet() *nameSet { return &nameSet{names: map[string]bool{}} }

func (s *nameSet) add(name string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.names[name] = true
}

func (s *nameSet) has(name string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.names[name]
}
