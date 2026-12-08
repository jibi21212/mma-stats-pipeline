package fetch

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

// testChallengeHTML mirrors the original ufcstats.com interstitial: a nonce, a
// difficulty of new Array(2+1).join('0') (= two hex zeros), and a POST to /__c.
const testChallengeHTML = `<!doctype html><html><head><title>Loading…</title></head><body>
<p>Checking your browser…</p>
<noscript>This site requires JavaScript.</noscript>
<script>
var nonce="deadbeef0123abcd",
    target=new Array(2+1).join('0');
var n=0;
while(sha256(nonce+':'+n).slice(0,target.length)!==target){n++;}
var xhr=new XMLHttpRequest();xhr.open('POST',"/__c",true);
xhr.send('nonce='+encodeURIComponent(nonce)+'&n='+n);
</script></body></html>`

// literalTargetChallengeHTML is the interstitial as served from late 2026
// (captured 2026-12-08, inline SHA-256 implementation elided): the difficulty
// is a literal string of hex zeros, target="00".
const literalTargetChallengeHTML = `<!doctype html><html><head><meta charset="utf-8">
<title>Loading…</title><meta name="robots" content="noindex">
</head><body>
<p>Checking your browser…</p>
<noscript>This site requires JavaScript.</noscript>
<script>
(function(){
function sha256(msg){ /* elided */ }
var nonce="deadbeef0123abcd",
    target="00";
var n=0;
while(sha256(nonce+':'+n).slice(0,target.length)!==target){n++;}
var xhr=new XMLHttpRequest();
xhr.open('POST',"/__c",true);
xhr.setRequestHeader('Content-Type','application/x-www-form-urlencoded');
xhr.onload=function(){if(xhr.status>=200&&xhr.status<300)location.reload();};
xhr.send('nonce='+encodeURIComponent(nonce)+'&n='+n);
})();
</script>
</body></html>`

// challengePages are every interstitial shape the site has served.
var challengePages = map[string]string{
	"array difficulty":   testChallengeHTML,
	"literal difficulty": literalTargetChallengeHTML,
}

func TestIsChallenge(t *testing.T) {
	for name, page := range challengePages {
		if !isChallenge([]byte(page)) {
			t.Fatalf("%s interstitial should be detected as a challenge", name)
		}
	}
	if isChallenge([]byte(`<html><body><table class="b-statistics__table-row">Jon Jones</table></body></html>`)) {
		t.Fatal("real content must not be flagged as a challenge")
	}
}

func TestDifficultyReadsEitherFormAndRejectsNonsense(t *testing.T) {
	for name, page := range challengePages {
		if n, err := difficulty([]byte(page)); err != nil || n != 2 {
			t.Errorf("%s: difficulty = %d, %v; want 2", name, n, err)
		}
	}
	for _, body := range []string{
		`var nonce="ab"; target="";`,
		`target="000000000"`,
		`target=new Array(0+1).join('0')`,
		`no target here`,
	} {
		if n, err := difficulty([]byte(body)); err == nil {
			t.Errorf("difficulty(%q) = %d, want an error", body, n)
		}
	}
}

// TestGetDocSolvesChallenge stands up a local server that behaves like the real
// site: it serves the interstitial until a valid proof-of-work is POSTed to
// /__c, at which point it issues a clearance cookie and serves real content.
func TestGetDocSolvesChallenge(t *testing.T) {
	for name, page := range challengePages {
		t.Run(name, func(t *testing.T) { solvesChallenge(t, page) })
	}
}

func solvesChallenge(t *testing.T, challengeHTML string) {
	var posts int
	mux := http.NewServeMux()
	mux.HandleFunc("/page", func(w http.ResponseWriter, r *http.Request) {
		if ck, err := r.Cookie("clearance"); err == nil && ck.Value == "ok" {
			_, _ = w.Write([]byte(`<html><body><table class="b-statistics__table-row">REAL DATA</table></body></html>`))
			return
		}
		_, _ = w.Write([]byte(challengeHTML))
	})
	mux.HandleFunc("/__c", func(w http.ResponseWriter, r *http.Request) {
		posts++
		_ = r.ParseForm()
		nonce := r.FormValue("nonce")
		n := r.FormValue("n")
		sum := sha256.Sum256([]byte(nonce + ":" + n))
		if nonce == "deadbeef0123abcd" && strings.HasPrefix(hex.EncodeToString(sum[:]), "00") {
			http.SetCookie(w, &http.Cookie{Name: "clearance", Value: "ok", Path: "/"})
			w.WriteHeader(http.StatusOK)
			return
		}
		w.WriteHeader(http.StatusForbidden)
	})
	srv := httptest.NewServer(mux)
	defer srv.Close()

	c := New(1000) // effectively unthrottled for the test

	doc, err := c.GetDoc(context.Background(), srv.URL+"/page")
	if err != nil {
		t.Fatalf("GetDoc returned error: %v", err)
	}
	if !strings.Contains(doc.Text(), "REAL DATA") {
		t.Fatalf("expected real content after solving the challenge, got: %q", doc.Text())
	}
	if posts != 1 {
		t.Fatalf("expected exactly one /__c solve, got %d", posts)
	}

	// The clearance cookie must be reused: a second fetch needs no new solve.
	if _, err := c.GetDoc(context.Background(), srv.URL+"/page"); err != nil {
		t.Fatalf("second GetDoc failed: %v", err)
	}
	if posts != 1 {
		t.Fatalf("clearance cookie not reused: /__c was hit %d times", posts)
	}
}

// TestGetDocSolvesAChallengeServedAfterARedirect mirrors the live site, where
// http:// URLs 301 to https://: the challenge is served by the redirect target,
// so the solution must be POSTed there. A POST to the original origin would be
// redirected too, and Go's client turns a 301-redirected POST into a GET, so
// the solution would never arrive.
func TestGetDocSolvesAChallengeServedAfterARedirect(t *testing.T) {
	secure := http.NewServeMux()
	var solved int
	secure.HandleFunc("/page", func(w http.ResponseWriter, r *http.Request) {
		if ck, err := r.Cookie("clearance"); err == nil && ck.Value == "ok" {
			_, _ = w.Write([]byte(`<html><body>REAL DATA</body></html>`))
			return
		}
		_, _ = w.Write([]byte(literalTargetChallengeHTML))
	})
	secure.HandleFunc("/__c", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			http.Error(w, "solution must be POSTed", http.StatusMethodNotAllowed)
			return
		}
		_ = r.ParseForm()
		sum := sha256.Sum256([]byte(r.FormValue("nonce") + ":" + r.FormValue("n")))
		if !strings.HasPrefix(hex.EncodeToString(sum[:]), "00") {
			w.WriteHeader(http.StatusForbidden)
			return
		}
		solved++
		http.SetCookie(w, &http.Cookie{Name: "clearance", Value: "ok", Path: "/"})
	})
	target := httptest.NewServer(secure)
	defer target.Close()
	origin := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, target.URL+r.URL.RequestURI(), http.StatusMovedPermanently)
	}))
	defer origin.Close()

	doc, err := New(1000).GetDoc(context.Background(), origin.URL+"/page")
	if err != nil {
		t.Fatalf("GetDoc: %v", err)
	}
	if !strings.Contains(doc.Text(), "REAL DATA") || solved != 1 {
		t.Fatalf("want real content after one solve; solved=%d text=%q", solved, doc.Text())
	}
	if doc.Url == nil || doc.Url.String() != target.URL+"/page" {
		t.Fatalf("doc.Url = %v, want the final URL %s/page so relative links resolve", doc.Url, target.URL)
	}
}

func TestGetDocRejectsARelativeURLWithoutRetrying(t *testing.T) {
	start := time.Now()
	_, err := New(1000).GetDoc(context.Background(), "/event-details/abc")
	if err == nil || !strings.Contains(err.Error(), "not an absolute") {
		t.Fatalf("err = %v, want a not-an-absolute-URL error", err)
	}
	if time.Since(start) > 500*time.Millisecond {
		t.Fatalf("took %s: a URL that can never work must not be retried", time.Since(start))
	}
}
