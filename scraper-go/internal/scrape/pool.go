package scrape

import (
	"context"
	"sync"
)

// forEach runs work over items with `workers` goroutines and waits for them.
// Each call receives the id (0..workers-1) of the worker running it, which
// the progress reporter uses as a stable slot number. Items not yet started
// when ctx is cancelled are skipped.
func forEach[T any](ctx context.Context, workers int, items []T, work func(ctx context.Context, worker int, item T)) {
	if workers < 1 {
		workers = 1
	}
	queue := make(chan T)
	var wg sync.WaitGroup
	for id := 0; id < workers; id++ {
		wg.Add(1)
		go func(id int) {
			defer wg.Done()
			for item := range queue {
				work(ctx, id, item)
			}
		}(id)
	}
	for _, item := range items {
		if ctx.Err() != nil {
			break
		}
		queue <- item
	}
	close(queue)
	wg.Wait()
}
