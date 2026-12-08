package parse

import (
	"bufio"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/PuerkitoBio/goquery"
)

// The testdata/*_live.html fixtures are pages captured from ufcstats.com on
// 2026-12-08, after the site's late-2026 markup change. Each file's first
// line is the URL the page was served from (the fetcher records it on the
// document so relative links resolve); the rest is the page. Expected values
// are read off the pages themselves.

func loadLive(t *testing.T, name string) *goquery.Document {
	t.Helper()
	f, err := os.Open(filepath.Join("testdata", name))
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	r := bufio.NewReader(f)
	first, err := r.ReadString('\n')
	if err != nil {
		t.Fatal(err)
	}
	doc, err := goquery.NewDocumentFromReader(r)
	if err != nil {
		t.Fatal(err)
	}
	if doc.Url, err = url.Parse(strings.TrimSpace(first)); err != nil {
		t.Fatal(err)
	}
	return doc
}

func TestLiveEventPageListsEveryBoutInCardOrder(t *testing.T) {
	ev, ok := ParseEventPage(loadLive(t, "event_live.html"))
	if !ok {
		t.Fatal("live event page did not parse")
	}
	if ev.Title != "UFC Fight Night: Prochazka vs. Stirling" || ev.Date != "2026-11-21" || ev.Location != "Doha, Qatar" {
		t.Errorf("event = %q / %q / %q", ev.Title, ev.Date, ev.Location)
	}
	if len(ev.FightURLs) != 12 {
		t.Fatalf("got %d fight URLs, want the card's 12", len(ev.FightURLs))
	}
	// The main event is listed first, as an absolute URL.
	if ev.FightURLs[0] != "https://www.ufcstats.com/fight-details/7de3df8199eafe71" {
		t.Errorf("first fight URL = %q", ev.FightURLs[0])
	}
}

func TestLiveFightPage(t *testing.T) {
	f, ok := ParseFightPage(loadLive(t, "fight_live.html"), "2026-11-21")
	if !ok {
		t.Fatal("live fight page did not parse")
	}
	if f.Competitor1.FighterName != "Navajo Stirling" || f.Competitor2.FighterName != "Jiri Prochazka" {
		t.Errorf("fighters = %q vs %q", f.Competitor1.FighterName, f.Competitor2.FighterName)
	}
	if f.Method != "KO/TKO" || f.WeightClass != "Light Heavyweight Bout" || f.Referee != "Marc Goddard" {
		t.Errorf("method/class/referee = %q / %q / %q", f.Method, f.WeightClass, f.Referee)
	}
	// Round 2 at 4:58 -> 298 seconds.
	if f.RoundEnded != 2 || f.TimeEnded != 298 {
		t.Errorf("ended round %d at %ds, want round 2 at 298s", f.RoundEnded, f.TimeEnded)
	}
	if len(f.Competitor1.Rounds) == 0 {
		t.Error("expected per-round stats")
	}
}

func TestLiveFighterPage(t *testing.T) {
	f, ok := ParseFighterPage(loadLive(t, "fighter_live.html"))
	if !ok {
		t.Fatal("live fighter page did not parse")
	}
	if f.Name != "Yves Jabouin" || f.Nickname.String != "Tiger" || f.Wins != 20 || f.Losses != 11 {
		t.Errorf("fighter = %q %q %d-%d", f.Name, f.Nickname.String, f.Wins, f.Losses)
	}
	if f.HeightIn.Int64 != 67 || f.ReachIn.Int64 != 68 || f.DOB.String != "1979-05-30" {
		t.Errorf("height/reach/dob = %d / %d / %q", f.HeightIn.Int64, f.ReachIn.Int64, f.DOB.String)
	}
	if f.StrAcc.Float64 != 0.41 || f.TDDef.Float64 != 0.82 {
		t.Errorf("str acc / td def = %v / %v, want fractions 0.41 / 0.82", f.StrAcc.Float64, f.TDDef.Float64)
	}
}
