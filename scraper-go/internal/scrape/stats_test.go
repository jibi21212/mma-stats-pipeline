package scrape

import (
	"runtime"
	"sync"
	"testing"

	"ufcscraper/internal/progress"
)

// countRecorder keeps counts in the order they were published.
type countRecorder struct {
	progress.Reporter
	mu   sync.Mutex
	seen []progress.Counts
}

func (r *countRecorder) Count(_ string, c progress.Counts) {
	runtime.Gosched() // invite another worker to overtake
	r.mu.Lock()
	defer r.mu.Unlock()
	r.seen = append(r.seen, c)
}

func TestConcurrentFinishesPublishCountsInOrder(t *testing.T) {
	const total = 2000
	report := &countRecorder{Reporter: progress.Nop()}
	var stats stageStats
	var wg sync.WaitGroup
	for i := range total {
		wg.Add(1)
		go func() {
			defer wg.Done()
			stats.finish(report, progress.StageFighters, okOrFailed(i%2 != 0), total)
		}()
	}
	wg.Wait()

	var last progress.Counts
	for _, c := range report.seen {
		if c.Done <= last.Done || c.Failed < last.Failed {
			t.Fatalf("counts went backwards: %+v after %+v", c, last)
		}
		last = c
	}
	if last.Done != total || last.Failed != total/2 {
		t.Fatalf("last counts = %+v, want done %d failed %d", last, total, total/2)
	}
}
