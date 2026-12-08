package scrape

import (
	"context"
	"fmt"
	"log"
	"time"

	"go.opentelemetry.io/otel/attribute"

	"ufcscraper/internal/fetch"
	"ufcscraper/internal/progress"
	"ufcscraper/internal/store"
	"ufcscraper/internal/telemetry"
)

// pipeline holds what every stage shares.
type pipeline struct {
	cfg      Config
	client   *fetch.Client
	db       *store.Store
	report   progress.Reporter
	fighters stageStats
	events   stageStats
}

// Run scrapes into cfg.DBPath, reporting progress to report.
func Run(ctx context.Context, cfg Config, report progress.Reporter) error {
	start := time.Now()
	ctx, runSpan := telemetry.Start(ctx, telemetry.SpanRun,
		attribute.Bool("scraper.full", cfg.Full),
		attribute.Int("scraper.concurrency", cfg.Concurrency),
		attribute.Float64("scraper.rate", cfg.Rate),
		attribute.String("scraper.db", cfg.DBPath),
	)
	defer runSpan.End()

	db, err := store.Open(cfg.DBPath)
	if err != nil {
		return fmt.Errorf("open store: %w", err)
	}
	defer db.Close()

	p := &pipeline{cfg: cfg, client: fetch.New(cfg.Rate), db: db, report: report}
	log.Printf("ufcscraper starting: db=%s concurrency=%d rate=%.1f/s mode=%s",
		cfg.DBPath, cfg.Concurrency, cfg.Rate, cfg.Mode())
	report.Start(p.workers(), cfg.Mode())

	err = p.runStages(ctx)
	summary := p.summary(time.Since(start))
	report.Finish(summary)
	log.Printf("SUMMARY fighters[new=%d refreshed=%d skipped=%d failed=%d] events[new=%d refreshed=%d rejected=%d skipped=%d failed=%d] elapsed=%s",
		summary.FightersNew, summary.FightersRefreshed, summary.FightersSkipped, summary.FightersFailed,
		summary.EventsNew, summary.EventsRefreshed, summary.EventsRejected, summary.EventsSkipped, summary.EventsFailed,
		time.Since(start).Round(time.Millisecond))
	return err
}

// runStages runs fighters, events, then the refresh, as configured.
func (p *pipeline) runStages(ctx context.Context) error {
	var index fighterIndex
	if p.cfg.runsFighters() {
		var err error
		if index, err = p.runFighters(ctx); err != nil {
			return fmt.Errorf("fighters stage: %w", err)
		}
	}
	var fought *nameSet
	if p.cfg.runsEvents() {
		var err error
		if fought, err = p.runEvents(ctx); err != nil {
			return fmt.Errorf("events stage: %w", err)
		}
	}
	if p.cfg.runsRefresh() && fought != nil {
		if err := p.refreshFighters(ctx, index, fought); err != nil {
			return fmt.Errorf("refresh stage: %w", err)
		}
	}
	return nil
}

// workers is the number of worker slots (at least one).
func (p *pipeline) workers() int {
	return max(p.cfg.Concurrency, 1)
}

// work reports worker as busy on (job, label) while do runs.
func (p *pipeline) work(worker int, job progress.Job, label string, do func()) {
	p.report.Busy(worker, job, label)
	defer p.report.Idle(worker)
	do()
}

func (p *pipeline) summary(elapsed time.Duration) progress.Summary {
	return progress.Summary{
		FightersNew:       p.fighters.created.Load(),
		FightersRefreshed: p.fighters.updated.Load(),
		FightersSkipped:   p.fighters.skipped.Load(),
		FightersFailed:    p.fighters.failed.Load(),
		EventsNew:         p.events.created.Load(),
		EventsRefreshed:   p.events.updated.Load(),
		EventsRejected:    p.events.rejected.Load(),
		EventsSkipped:     p.events.skipped.Load(),
		EventsFailed:      p.events.failed.Load(),
		ElapsedMS:         elapsed.Milliseconds(),
	}
}
