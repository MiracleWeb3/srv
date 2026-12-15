//go:build !windows

package web

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"srv.local/launcher/internal/config"
)

func TestSessionVisibility(t *testing.T) {
	id := strings.Repeat("a", 32)
	makeServer := func(personal bool) *server {
		h := newHub(config.Config{})
		h.sessions[id] = &session{info: Info{ID: id}, owner: "browser-a", changed: make(chan struct{})}
		return &server{h: h, worker: true, personal: personal}
	}
	owner := viewer{role: "owner"}
	a := viewer{role: "team", id: "browser-a"}
	b := viewer{role: "team", id: "browser-b"}
	call := func(s *server, v viewer, method, path, body string) *httptest.ResponseRecorder {
		r := httptest.NewRequest(method, path, strings.NewReader(body))
		r.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		s.handler(true).ServeHTTP(w, withViewer(r, v))
		return w
	}
	for _, personal := range []bool{true, false} {
		s := makeServer(personal)
		meta := "/api/session-access/" + id
		base := "/api/sessions/" + id + "/"
		if call(s, b, "GET", meta, "").Code != 404 {
			t.Fatal("private session visible to team")
		}
		if !personal && call(s, a, "GET", meta, "").Code != 200 {
			t.Fatal("creator can't see their session")
		}
		if call(s, owner, "POST", base+"visibility", `{"shared":true}`).Code != 200 {
			t.Fatal("share failed")
		}
		w := call(s, b, "GET", meta, "")
		var info Info
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &info) != nil || info.ReadOnly != personal || !info.Shared || info.CanShare {
			t.Fatal("incorrect shared permissions", w.Code, info)
		}
		if personal {
			for _, op := range []string{"input", "ask", "resize", "shell", "restart", "close", "png", "redraw", "visibility"} {
				if call(s, b, "POST", base+op, `{}`).Code != 404 {
					t.Fatalf("team can execute %s on owner PTY", op)
				}
			}
		}
		if call(s, owner, "POST", base+"visibility", `{"shared":false}`).Code != 200 || call(s, b, "GET", meta, "").Code != 404 {
			t.Fatal("revocation failed")
		}
	}
}

func TestFolderListing(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	if err := os.MkdirAll(filepath.Join(home, "opt", "receipt bot"), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(home, "opt", "file"), nil, 0600); err != nil {
		t.Fatal(err)
	}
	found, err := listFolders("local", "~/opt")
	if err != nil || found.Path != filepath.Join(home, "opt") || found.Parent != home || strings.Join(found.Dirs, ",") != "receipt bot" {
		t.Fatalf("wrong directory search: %+v %v", found, err)
	}
}
