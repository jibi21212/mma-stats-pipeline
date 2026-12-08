// Package scrape is the scraper pipeline: fighters, then events, then a
// refresh of the fighters who just fought, each stage fanned out over a
// bounded worker pool behind one aggregate rate limiter, with a single DB
// writer (internal/store).
//
// Incremental by default ("only scrape what we need"):
//   - Fighters: the letter index gives (url, name); fighters already in the DB
//     are skipped, so only new fighters are fetched.
//   - Events: the completed-events listing is newest-first, so the scrape stops
//     at the first already-stored event.
//   - Refresh: the fighters who fought in newly saved events have changed
//     records and career averages, so just those are re-fetched.
//
// Config.Full ignores every skip set and re-fetches everything.
package scrape

import "fmt"

// DefaultSiteURL is where the statistics live.
const DefaultSiteURL = "http://www.ufcstats.com"

// Config controls one run.
type Config struct {
	// Letter limits the fighters stage to one index letter ("" = all 26).
	Letter string
	// Full ignores the incremental skip sets and re-fetches everything.
	Full bool
	// Limit caps the number of events saved (0 = no limit).
	Limit int
	// FightersOnly runs only the fighters stage.
	FightersOnly bool
	// EventsOnly runs only the events stage.
	EventsOnly bool
	// NoRefresh skips re-fetching fighters from newly saved events.
	NoRefresh bool
	// Concurrency is the number of worker slots.
	Concurrency int
	// Rate is the aggregate request limit, in requests per second.
	Rate float64
	// DBPath is the SQLite database the store writes.
	DBPath string
	// SiteURL is the statistics site root (tests point it at a local server).
	SiteURL string
}

// Mode names the run's mode for logs and progress.
func (c Config) Mode() string {
	if c.Full {
		return "full"
	}
	return "incremental"
}

func (c Config) site() string {
	if c.SiteURL == "" {
		return DefaultSiteURL
	}
	return c.SiteURL
}

// fighterIndexURL is one letter's fighter index page.
func (c Config) fighterIndexURL(letter string) string {
	return fmt.Sprintf("%s/statistics/fighters?char=%s&page=all", c.site(), letter)
}

// eventsListingURL is the completed-events listing, newest first.
func (c Config) eventsListingURL() string {
	return c.site() + "/statistics/events/completed?page=all"
}

// letters is the index letters to scrape: the configured one, or a to z.
func (c Config) letters() []string {
	if c.Letter != "" {
		return []string{c.Letter}
	}
	out := make([]string, 0, 26)
	for ch := 'a'; ch <= 'z'; ch++ {
		out = append(out, string(ch))
	}
	return out
}

// runsFighters, runsEvents and runsRefresh say which stages this run does.
func (c Config) runsFighters() bool { return !c.EventsOnly }
func (c Config) runsEvents() bool   { return !c.FightersOnly }

// runsRefresh needs both stages (the index map comes from the fighters
// stage), is pointless after a full pass, and can be switched off.
func (c Config) runsRefresh() bool {
	return c.runsFighters() && c.runsEvents() && !c.Full && !c.NoRefresh
}
