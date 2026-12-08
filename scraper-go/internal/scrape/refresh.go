package scrape

import (
	"context"
	"log"

	"ufcscraper/internal/parse"
	"ufcscraper/internal/progress"
	"ufcscraper/internal/telemetry"
)

// refreshFighters is stage 3: re-fetch every fighter who fought in a newly
// saved event and was not fetched fresh this run, since their record and
// career averages just changed. Names missing from the index (rare
// card-only spellings) cannot be mapped to a detail URL and are skipped.
// Refreshes count as fighters[refreshed] in the summary.
func (p *pipeline) refreshFighters(ctx context.Context, index fighterIndex, fought *nameSet) error {
	ctx, span := telemetry.Start(ctx, telemetry.SpanRefresh)
	defer span.End()

	targets := refreshTargets(index, fought)
	if len(targets) == 0 {
		return ctx.Err()
	}
	log.Printf("refresh: %d fighters from new events to re-fetch", len(targets))

	var stats stageStats
	total := len(targets)
	p.report.Stage(progress.StageRefresh, total)
	forEach(ctx, p.workers(), targets, func(ctx context.Context, worker int, l parse.FighterLink) {
		p.work(worker, progress.JobFighter, l.Name, func() {
			_, ok := p.scrapeFighter(ctx, l, true)
			if !ok {
				p.fighters.failed.Add(1)
			}
			stats.finish(p.report, progress.StageRefresh, okOrFailed(ok), total)
		})
	})
	log.Printf("refresh done: %d fighters refreshed", p.fighters.updated.Load())
	return ctx.Err()
}

// refreshTargets are the fought fighters with a known URL who were not
// already fetched fresh this run.
func refreshTargets(index fighterIndex, fought *nameSet) []parse.FighterLink {
	fought.mu.Lock()
	defer fought.mu.Unlock()
	var targets []parse.FighterLink
	for name := range fought.names {
		url, known := index.urls[name]
		if known && !index.fetchedNew.has(name) {
			targets = append(targets, parse.FighterLink{Name: name, URL: url})
		}
	}
	return targets
}
