package scrape

import (
	"context"

	"github.com/PuerkitoBio/goquery"

	"ufcscraper/internal/model"
	"ufcscraper/internal/parse"
	"ufcscraper/internal/telemetry"
)

// The parse step of each unit, wrapped in an etl.transform span.

func parseFighter(ctx context.Context, doc *goquery.Document) (model.Fighter, bool) {
	_, span := telemetry.StartTransform(ctx, "fighter")
	defer span.End()
	return parse.ParseFighterPage(doc)
}

func parseFight(ctx context.Context, doc *goquery.Document, eventDate string) (model.Fight, bool) {
	_, span := telemetry.StartTransform(ctx, "fight")
	defer span.End()
	return parse.ParseFightPage(doc, eventDate)
}

func parseEvent(ctx context.Context, doc *goquery.Document) (parse.EventPage, bool) {
	_, span := telemetry.StartTransform(ctx, "event")
	defer span.End()
	return parse.ParseEventPage(doc)
}
