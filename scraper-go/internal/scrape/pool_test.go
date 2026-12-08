package scrape

import (
	"context"
	"sync"
	"sync/atomic"
	"testing"
)

func TestForEachRunsEveryItemOnceWithinTheWorkerIDs(t *testing.T) {
	items := make([]int, 100)
	for i := range items {
		items[i] = i
	}
	var mu sync.Mutex
	seen := map[int]int{}
	var maxWorker atomic.Int64
	forEach(context.Background(), 4, items, func(_ context.Context, worker, item int) {
		if worker < 0 || worker >= 4 {
			t.Errorf("worker id %d out of range", worker)
		}
		if int64(worker) > maxWorker.Load() {
			maxWorker.Store(int64(worker))
		}
		mu.Lock()
		seen[item]++
		mu.Unlock()
	})
	if len(seen) != len(items) {
		t.Fatalf("ran %d distinct items, want %d", len(seen), len(items))
	}
	for item, n := range seen {
		if n != 1 {
			t.Errorf("item %d ran %d times", item, n)
		}
	}
}

func TestForEachStopsStartingItemsOnceCancelled(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	var ran atomic.Int64
	forEach(ctx, 1, []int{1, 2, 3, 4, 5}, func(_ context.Context, _, item int) {
		ran.Add(1)
		if item == 2 {
			cancel()
		}
	})
	// One worker: items 1 and 2 run; at most one more was already queued.
	if n := ran.Load(); n < 2 || n > 3 {
		t.Fatalf("ran %d items after cancelling at the second, want 2 or 3", n)
	}
}

func TestForEachTreatsZeroWorkersAsOne(t *testing.T) {
	var ran atomic.Int64
	forEach(context.Background(), 0, []int{1, 2}, func(_ context.Context, worker, _ int) {
		if worker != 0 {
			t.Errorf("worker %d, want 0", worker)
		}
		ran.Add(1)
	})
	if ran.Load() != 2 {
		t.Fatalf("ran %d items, want 2", ran.Load())
	}
}
