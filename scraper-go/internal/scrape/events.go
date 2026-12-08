package scrape

import (
	"context"
	"errors"
	"fmt"
	"log"

	"go.opentelemetry.io/otel/attribute"
	"go.opentelemetry.io/otel/codes"

	"ufcscraper/internal/model"
	"ufcscraper/internal/parse"
	"ufcscraper/internal/progress"
	"ufcscraper/internal/store"
	"ufcscraper/internal/telemetry"
)

// eventOutcome is what happened to one event from the listing.
type eventOutcome int

const (
	eventSaved eventOutcome = iota
	eventFailed
	// eventRejected is an already-stored event this run may not replace.
	eventRejected
	// eventAlreadyStored ends an incremental run: everything older is stored.
	eventAlreadyStored
	// eventCancelled is an event the run was cancelled in the middle of.
	eventCancelled
)

// runEvents is stage 2. It reads the completed-events listing (newest
// first) and saves events one at a time, each with all its fights fetched
// concurrently, in one transaction. An incremental run stops at the first
// already-stored event, and a cancelled run saves nothing further; Limit caps
// how many are saved. It returns the names of everyone who fought in a saved
// event, for the refresh.
func (p *pipeline) runEvents(ctx context.Context) (*nameSet, error) {
	ctx, span := telemetry.Start(ctx, telemetry.SpanEvents)
	defer span.End()
	fought := newNameSet()

	stored := map[string]bool{}
	if !p.cfg.Full {
		var err error
		if stored, err = p.db.ExistingEventTitles(); err != nil {
			return fought, err
		}
	}
	urls, err := p.readEventListing(ctx)
	if err != nil {
		return fought, err
	}
	log.Printf("events: %d events in listing (newest first)", len(urls))

	total := p.expectedEvents(len(urls))
	p.report.Stage(progress.StageEvents, total)
	saved := 0
	for i, url := range urls {
		if ctx.Err() != nil {
			break
		}
		if p.cfg.Limit > 0 && saved >= p.cfg.Limit {
			log.Printf("events: hit --limit=%d, stopping", p.cfg.Limit)
			break
		}
		outcome := p.scrapeEvent(ctx, url, i+1, stored, fought)
		if outcome == eventAlreadyStored || outcome == eventCancelled {
			break
		}
		if outcome == eventSaved {
			saved++
		}
		p.events.finish(p.report, progress.StageEvents, outcome.result(), total)
	}

	log.Printf("events done: new=%d replaced=%d rejected=%d skipped=%d failed=%d",
		p.events.created.Load(), p.events.updated.Load(), p.events.rejected.Load(),
		p.events.skipped.Load(), p.events.failed.Load())
	return fought, ctx.Err()
}

// expectedEvents is how many events this run will process, when knowable:
// only a full run without a limit walks the whole listing. An incremental run
// stops at an unknown point, and Limit counts saved events (failures do not
// count toward it), so neither bounds the work. 0 means unknown.
func (p *pipeline) expectedEvents(listed int) int {
	if p.cfg.Full && p.cfg.Limit == 0 {
		return listed
	}
	return 0
}

// readEventListing fetches the completed-events listing on worker slot 0.
func (p *pipeline) readEventListing(ctx context.Context) ([]string, error) {
	var urls []string
	var err error
	p.work(0, progress.JobIndex, "events listing", func() {
		doc, fetchErr := p.client.GetDoc(ctx, p.cfg.eventsListingURL())
		if fetchErr != nil {
			err = fmt.Errorf("events listing fetch: %w", fetchErr)
			return
		}
		_, span := telemetry.StartTransform(ctx, "event_index")
		urls = parse.ScrapeEventURLs(doc)
		span.End()
	})
	return urls, err
}

// scrapeEvent fetches one event page (on worker slot 0), then its fights,
// and saves the lot. A card where no bout loaded counts as failed, stored or
// not. position is the event's 1-based place in the listing.
func (p *pipeline) scrapeEvent(ctx context.Context, url string, position int, stored map[string]bool, fought *nameSet) eventOutcome {
	ctx, span := telemetry.Start(ctx, telemetry.SpanEvent, attribute.String("url", url))
	defer span.End()

	var ep parse.EventPage
	var parsed bool
	p.work(0, progress.JobEvent, fmt.Sprintf("event #%d", position), func() {
		doc, err := p.client.GetDoc(ctx, url)
		if err != nil {
			log.Printf("event fetch failed %s: %v", url, err)
			telemetry.RecordError(span, err)
			return
		}
		ep, parsed = parseEvent(ctx, doc)
	})
	if !parsed {
		log.Printf("event fetch or parse failed %s", url)
		span.SetStatus(codes.Error, "event page failed")
		return eventFailed
	}
	span.SetAttributes(attribute.String("event.title", ep.Title))

	if !p.cfg.Full && stored[ep.Title] {
		log.Printf("events: reached already-stored %q, stopping (incremental)", ep.Title)
		p.events.skipped.Add(1)
		return eventAlreadyStored
	}

	fights := p.fetchFights(ctx, ep)
	if ctx.Err() != nil {
		log.Printf("events: cancelled, not saving %q", ep.Title)
		return eventCancelled
	}
	if len(fights) == 0 {
		log.Printf("events: no fights parsed for %q, skipping", ep.Title)
		span.SetStatus(codes.Error, "no fights")
		return eventFailed
	}
	policy, why := p.savePolicy(ep, len(fights))
	replaced, err := p.db.SaveEventCtx(ctx, parse.ToEvent(ep, fights), policy)
	if errors.Is(err, store.ErrAlreadyStored) {
		log.Printf("events: rejected %q, already stored (%s)", ep.Title, why)
		span.SetAttributes(attribute.String("event.rejected", why))
		return eventRejected
	}
	if err != nil {
		log.Printf("event save failed %q: %v", ep.Title, err)
		return eventFailed
	}
	verb := "saved"
	if replaced {
		verb = "replaced"
		p.events.updated.Add(1)
	} else {
		p.events.created.Add(1)
	}
	for _, f := range fights {
		for _, name := range []string{f.Competitor1.FighterName, f.Competitor2.FighterName} {
			if name != "" {
				fought.add(name)
			}
		}
	}
	log.Printf("events: %s %q (%d fights) [%d new, %d replaced]",
		verb, ep.Title, len(fights), p.events.created.Load(), p.events.updated.Load())
	return eventSaved
}

// savePolicy decides what saving ep does if its title is already stored,
// and why. Only a full ("scrape all") run replaces a stored event, and only
// with a complete card, so a replacement never degrades what is stored: a card
// where some bouts failed to load is rejected. An update-latest run never
// replaces one. A new event is saved either way, with whatever bouts loaded.
// A card where none loaded never gets here; it counts as failed.
func (p *pipeline) savePolicy(ep parse.EventPage, loaded int) (store.SavePolicy, string) {
	switch {
	case !p.cfg.Full:
		return store.KeepStored, "an update-latest run never replaces a stored event"
	case loaded < len(ep.FightURLs):
		return store.KeepStored, fmt.Sprintf("only %d of %d bouts loaded, keeping the stored card", loaded, len(ep.FightURLs))
	default:
		return store.ReplaceStored, ""
	}
}

// result is how the outcome counts in the stage's progress.
func (o eventOutcome) result() itemResult {
	switch o {
	case eventFailed:
		return itemFailed
	case eventRejected:
		return itemRejected
	default:
		return itemOK
	}
}

// boutURL is one fight page and its place on the card.
type boutURL struct {
	position int
	url      string
}

// fetchFights fetches and parses an event's fight pages over the worker
// pool, returning those that succeeded in card order. A failed fight is
// logged and skipped.
func (p *pipeline) fetchFights(ctx context.Context, ep parse.EventPage) []model.Fight {
	bouts := make([]boutURL, len(ep.FightURLs))
	for i, url := range ep.FightURLs {
		bouts[i] = boutURL{position: i, url: url}
	}
	results := make([]*model.Fight, len(bouts))
	forEach(ctx, p.workers(), bouts, func(ctx context.Context, worker int, b boutURL) {
		label := fmt.Sprintf("%s · bout %d/%d", ep.Title, b.position+1, len(bouts))
		p.work(worker, progress.JobFight, label, func() {
			results[b.position] = p.fetchFight(ctx, b.url, ep.Date)
		})
	})
	fights := make([]model.Fight, 0, len(results))
	for _, f := range results {
		if f != nil {
			fights = append(fights, *f)
		}
	}
	return fights
}

// fetchFight fetches and parses one fight page, or returns nil.
func (p *pipeline) fetchFight(ctx context.Context, url, eventDate string) *model.Fight {
	ctx, span := telemetry.Start(ctx, telemetry.SpanFight, attribute.String("url", url))
	defer span.End()
	doc, err := p.client.GetDoc(ctx, url)
	if err != nil {
		log.Printf("fight fetch failed %s: %v", url, err)
		telemetry.RecordError(span, err)
		return nil
	}
	fight, ok := parseFight(ctx, doc, eventDate)
	if !ok {
		log.Printf("fight parse failed %s", url)
		span.SetStatus(codes.Error, "parse failed")
		return nil
	}
	return &fight
}
