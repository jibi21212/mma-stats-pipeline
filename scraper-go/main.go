// Command ufcscraper is a fast, concurrent ufcstats.com scraper and the sole
// writer of the local SQLite database (data/ufc.db) that the Rust tools read.
//
// Speed model: a token-bucket rate limiter caps the aggregate request rate
// (--rate req/s) while a pool of --concurrency workers keeps many requests in
// flight, and a single writer goroutine owns the DB. Throughput therefore
// approaches --rate instead of one request at a time. The pipeline itself
// lives in internal/scrape; this file only wires flags, signals, telemetry and
// progress reporting.
package main

import (
	"context"
	"flag"
	"fmt"
	"log"
	"os"
	"os/signal"
	"syscall"
	"time"

	"ufcscraper/internal/progress"
	"ufcscraper/internal/scrape"
	"ufcscraper/internal/telemetry"
)

func main() {
	cfg, progressFormat := parseFlags()
	report, err := newReporter(progressFormat)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(2)
	}

	// Cancel cleanly on Ctrl-C / SIGTERM so an interrupted run still flushes
	// the writer and closes the DB.
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	if err := run(ctx, cfg, report); err != nil {
		log.Fatalf("fatal: %v", err)
	}
}

func parseFlags() (scrape.Config, string) {
	var cfg scrape.Config
	var progressFormat string
	flag.StringVar(&cfg.Letter, "letter", "", "scrape only this single letter's fighters (default: all 26)")
	flag.BoolVar(&cfg.Full, "full", false, "full re-scrape: ignore incremental skip sets and re-fetch everything")
	flag.IntVar(&cfg.Limit, "limit", 0, "max events to save (0 = no limit)")
	flag.BoolVar(&cfg.FightersOnly, "fighters-only", false, "run only the fighters stage")
	flag.BoolVar(&cfg.EventsOnly, "events-only", false, "run only the events stage")
	flag.BoolVar(&cfg.NoRefresh, "no-refresh", false, "skip re-fetching fighters who appear in newly scraped events")
	flag.IntVar(&cfg.Concurrency, "concurrency", 16, "number of concurrent fetch/parse workers")
	flag.Float64Var(&cfg.Rate, "rate", 10, "aggregate request rate limit (requests/second)")
	flag.StringVar(&cfg.DBPath, "db", "../data/ufc.db", "path to the SQLite database file")
	flag.StringVar(&progressFormat, "progress", "", `machine-readable progress on stdout: "json" (default: none)`)
	flag.Parse()
	return cfg, progressFormat
}

// newReporter maps --progress to a progress.Reporter.
func newReporter(format string) (progress.Reporter, error) {
	switch format {
	case "":
		return progress.Nop(), nil
	case "json":
		return progress.NewJSON(os.Stdout), nil
	default:
		return nil, fmt.Errorf(`unknown --progress format %q (want "json")`, format)
	}
}

// run sets up telemetry around one pipeline run.
func run(ctx context.Context, cfg scrape.Config, report progress.Reporter) error {
	shutdown, err := telemetry.Setup(ctx)
	if err != nil {
		return fmt.Errorf("telemetry setup: %w", err)
	}
	if shutdown != nil {
		defer func() {
			flushCtx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
			defer cancel()
			if err := shutdown(flushCtx); err != nil {
				log.Printf("telemetry: shutdown: %v", err)
			}
		}()
	}
	return scrape.Run(ctx, cfg, report)
}
