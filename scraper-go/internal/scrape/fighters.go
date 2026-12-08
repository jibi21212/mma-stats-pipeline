package scrape

import (
	"context"
	"log"

	"go.opentelemetry.io/otel/attribute"
	"go.opentelemetry.io/otel/codes"

	"ufcscraper/internal/parse"
	"ufcscraper/internal/progress"
	"ufcscraper/internal/telemetry"
)

// fighterIndex is what the fighters stage learned: every fighter's detail
// URL by name, and the names fetched fresh this run.
type fighterIndex struct {
	urls       map[string]string
	fetchedNew *nameSet
}

// runFighters is stage 1. It reads every letter index (26 cheap pages), then
// fetches the detail pages of fighters not yet stored (all of them under
// Full) over the worker pool.
func (p *pipeline) runFighters(ctx context.Context) (fighterIndex, error) {
	ctx, span := telemetry.Start(ctx, telemetry.SpanFighters)
	defer span.End()
	index := fighterIndex{urls: map[string]string{}, fetchedNew: newNameSet()}

	existing := map[string]bool{}
	if !p.cfg.Full {
		var err error
		if existing, err = p.db.ExistingFighterNames(); err != nil {
			return index, err
		}
	}

	links, err := p.readFighterIndex(ctx, index.urls)
	if err != nil {
		return index, err
	}
	toFetch := make([]parse.FighterLink, 0, len(links))
	for _, l := range links {
		if p.cfg.Full || !existing[l.Name] {
			toFetch = append(toFetch, l)
		} else {
			p.fighters.skipped.Add(1)
		}
	}
	log.Printf("fighters: %d to fetch, %d skipped as already-stored", len(toFetch), len(links)-len(toFetch))

	total := len(toFetch)
	p.report.Stage(progress.StageFighters, total)
	forEach(ctx, p.workers(), toFetch, func(ctx context.Context, worker int, l parse.FighterLink) {
		p.work(worker, progress.JobFighter, l.Name, func() {
			isNew, ok := p.scrapeFighter(ctx, l, existing[l.Name])
			if ok && isNew {
				index.fetchedNew.add(l.Name)
			}
			p.fighters.finish(p.report, progress.StageFighters, okOrFailed(ok), total)
		})
	})

	log.Printf("fighters done: new=%d updated=%d skipped=%d failed=%d",
		p.fighters.created.Load(), p.fighters.updated.Load(), p.fighters.skipped.Load(), p.fighters.failed.Load())
	return index, ctx.Err()
}

// readFighterIndex fetches each letter's index page (on worker slot 0) and
// returns every fighter link, recording name -> URL in urls. A letter whose
// page fails is logged and skipped.
func (p *pipeline) readFighterIndex(ctx context.Context, urls map[string]string) ([]parse.FighterLink, error) {
	var links []parse.FighterLink
	for _, letter := range p.cfg.letters() {
		if ctx.Err() != nil {
			return links, ctx.Err()
		}
		p.work(0, progress.JobIndex, "letter "+letter, func() {
			doc, err := p.client.GetDoc(ctx, p.cfg.fighterIndexURL(letter))
			if err != nil {
				log.Printf("fighters: letter %q index fetch failed: %v", letter, err)
				return
			}
			_, span := telemetry.StartTransform(ctx, "fighter_index", attribute.String("index.letter", letter))
			found := parse.ScrapeFighterIndex(doc)
			span.End()
			log.Printf("fighters: letter %q -> %d fighters", letter, len(found))
			for _, l := range found {
				urls[l.Name] = l.URL
			}
			links = append(links, found...)
		})
	}
	return links, nil
}

// scrapeFighter fetches, parses and stores one fighter. stored says whether
// the fighter was already in the DB (an update rather than a new row). It
// returns whether the fighter is new and whether the whole unit succeeded.
func (p *pipeline) scrapeFighter(ctx context.Context, l parse.FighterLink, stored bool) (isNew, ok bool) {
	ctx, span := telemetry.Start(ctx, telemetry.SpanFighter,
		attribute.String("fighter.name", l.Name),
		attribute.String("url", l.URL),
	)
	defer span.End()

	doc, err := p.client.GetDoc(ctx, l.URL)
	if err != nil {
		log.Printf("fighter fetch failed %s: %v", l.URL, err)
		telemetry.RecordError(span, err)
		return false, false
	}
	f, parsed := parseFighter(ctx, doc)
	if !parsed {
		log.Printf("fighter parse failed %s", l.URL)
		span.SetStatus(codes.Error, "parse failed")
		return false, false
	}
	if err := p.db.UpsertFighterCtx(ctx, f); err != nil {
		log.Printf("fighter upsert failed %s: %v", f.Name, err)
		return false, false
	}
	if stored {
		p.fighters.updated.Add(1)
		return false, true
	}
	p.fighters.created.Add(1)
	return true, true
}
