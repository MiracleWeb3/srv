//go:build !windows

package web

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestFoldersMissingSuggestAndCreate(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)

	moneyDir := filepath.Join(home, "Money", "Website")
	if err := os.MkdirAll(moneyDir, 0o755); err != nil {
		t.Fatal(err)
	}

	h := newHub(config.Config{})
	owner := viewer{role: "owner", id: "owner"}

	// 1. Wrong casing ("money/website" vs "Money/Website") returns missing=true + suggestion + can_create=true.
	req := httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape("~/money/website"), nil)
	rec := httptest.NewRecorder()
	h.folders(rec, req, owner)
	if rec.Code != http.StatusOK {
		t.Fatalf("GET missing dir status = %d, body = %s", rec.Code, rec.Body.String())
	}
	var res folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &res); err != nil {
		t.Fatalf("decode: %v", err)
	}
	if !res.Missing || !res.CanCreate {
		t.Fatalf("want missing=true can_create=true, got %+v", res)
	}
	if res.Suggestion != moneyDir {
		t.Fatalf("suggestion = %q, want %q", res.Suggestion, moneyDir)
	}

	// 2. Small typo ("Monee") also suggests "Money".
	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape("~/Monee"), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, owner)
	var typo folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &typo); err != nil {
		t.Fatal(err)
	}
	if !typo.Missing || typo.Suggestion != filepath.Join(home, "Money") {
		t.Fatalf("typo suggestion = %+v, want %q", typo, filepath.Join(home, "Money"))
	}

	// 3. Brand new folder inside allowed sandbox returns missing=true, empty suggestion, can_create=true.
	brandNew := filepath.Join(home, "brand-new-proj")
	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape(brandNew), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, owner)
	var fresh folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &fresh); err != nil {
		t.Fatal(err)
	}
	if !fresh.Missing || fresh.Suggestion != "" || !fresh.CanCreate {
		t.Fatalf("brand new listing = %+v", fresh)
	}

	// 4. POST /api/dirs creates the folder and returns non-missing listing.
	body, _ := json.Marshal(map[string]string{"host": "local", "path": brandNew})
	postReq := httptest.NewRequest(http.MethodPost, "/api/dirs", bytes.NewReader(body))
	postReq.Header.Set("Content-Type", "application/json")
	postRec := httptest.NewRecorder()
	h.createFolder(postRec, postReq, owner)
	if postRec.Code != http.StatusOK {
		t.Fatalf("POST /api/dirs status = %d, body = %s", postRec.Code, postRec.Body.String())
	}
	var created folderListing
	if err := json.Unmarshal(postRec.Body.Bytes(), &created); err != nil {
		t.Fatal(err)
	}
	if created.Missing || created.Path != brandNew {
		t.Fatalf("created listing = %+v", created)
	}
	if st, err := os.Stat(brandNew); err != nil || !st.IsDir() {
		t.Fatalf("expected created dir on disk: %v", err)
	}

	// 5. Worker policy blocks creating outside sandbox and blocks read-only worker.
	outside := filepath.Join(t.TempDir(), "escape")
	worker := viewer{role: "team", id: "w1", policy: &GrantPolicy{AllowedDirs: []string{home}}}
	body, _ = json.Marshal(map[string]string{"host": "local", "path": outside})
	postReq = httptest.NewRequest(http.MethodPost, "/api/dirs", bytes.NewReader(body))
	postReq.Header.Set("Content-Type", "application/json")
	postRec = httptest.NewRecorder()
	h.createFolder(postRec, postReq, worker)
	if postRec.Code != http.StatusForbidden {
		t.Fatalf("worker outside sandbox POST = %d, want 403", postRec.Code)
	}

	roWorker := viewer{role: "team", id: "ro", policy: &GrantPolicy{ReadOnly: true, AllowedDirs: []string{home}}}
	body, _ = json.Marshal(map[string]string{"host": "local", "path": filepath.Join(home, "ro-new")})
	postReq = httptest.NewRequest(http.MethodPost, "/api/dirs", bytes.NewReader(body))
	postReq.Header.Set("Content-Type", "application/json")
	postRec = httptest.NewRecorder()
	h.createFolder(postRec, postReq, roWorker)
	if postRec.Code != http.StatusForbidden {
		t.Fatalf("readonly worker POST = %d, want 403", postRec.Code)
	}

	// 6. Worker typing wrong case of an allowed root gets suggestion with can_create=false.
	allowedRoot := filepath.Join(home, "Money")
	caseWorker := viewer{role: "team", id: "cw", policy: &GrantPolicy{AllowedDirs: []string{allowedRoot}}}
	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape(filepath.Join(home, "money")), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, caseWorker)
	if rec.Code != http.StatusOK {
		t.Fatalf("case-mismatch allowed root status = %d, body = %s", rec.Code, rec.Body.String())
	}
	var cwRes folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &cwRes); err != nil {
		t.Fatal(err)
	}
	if !cwRes.Missing || cwRes.Suggestion != allowedRoot || cwRes.CanCreate {
		t.Fatalf("case-mismatch allowed root = %+v, want suggestion=%q can_create=false", cwRes, allowedRoot)
	}

	// 7. Worker with home allowed typing "/" or "/Money/Website" gets a safe suggestion inside home.
	homeWorker := viewer{role: "team", id: "hw", policy: &GrantPolicy{}}
	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape("/"), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, homeWorker)
	if rec.Code != http.StatusOK {
		t.Fatalf("worker root / status = %d, want 200 suggestion, body = %s", rec.Code, rec.Body.String())
	}
	var rootRes folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &rootRes); err != nil {
		t.Fatal(err)
	}
	if !rootRes.Missing || rootRes.Suggestion != home || rootRes.CanCreate {
		t.Fatalf("worker root / = %+v, want missing=true suggestion=%q can_create=false", rootRes, home)
	}

	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape("/money/website"), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, homeWorker)
	if rec.Code != http.StatusOK {
		t.Fatalf("worker /money/website status = %d, want 200 suggestion, body = %s", rec.Code, rec.Body.String())
	}
	var subRes folderListing
	if err := json.Unmarshal(rec.Body.Bytes(), &subRes); err != nil {
		t.Fatal(err)
	}
	if !subRes.Missing || subRes.Suggestion != moneyDir || subRes.CanCreate {
		t.Fatalf("worker /money/website = %+v, want missing=true suggestion=%q can_create=false", subRes, moneyDir)
	}

	// Protected host paths outside home without a matching home subdir remain 403.
	req = httptest.NewRequest(http.MethodGet, "/api/dirs?host=local&path="+url.QueryEscape("/etc"), nil)
	rec = httptest.NewRecorder()
	h.folders(rec, req, homeWorker)
	if rec.Code != http.StatusForbidden {
		t.Fatalf("worker /etc status = %d, want 403", rec.Code)
	}
}
