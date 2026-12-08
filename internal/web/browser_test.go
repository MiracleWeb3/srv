//go:build !windows

package web

import (
	"os"
	"path/filepath"
	"testing"
)

func TestBrowserHelpersAndDevToolsSync(t *testing.T) {
	port, wsPath, ok := parseDevToolsActivePort([]byte("46195\n/devtools/browser/abc-123\n"))
	if !ok || port != 46195 || wsPath != "/devtools/browser/abc-123" {
		t.Fatalf("parseDevToolsActivePort = (%d, %q, %v)", port, wsPath, ok)
	}
	if _, _, ok := parseDevToolsActivePort([]byte("bad\n/devtools/browser/x\n")); ok {
		t.Fatal("expected invalid port to fail")
	}

	tabs := filterPageTargets([]cdpTarget{
		{ID: "bg", Type: "background_page", URL: "chrome-extension://x"},
		{ID: "omni", Type: "page", URL: "chrome://omnibox-popup.top-chrome/"},
		{ID: "p1", Type: "page", Title: "DeepSeek", URL: "https://chat.deepseek.com/"},
		{ID: "p2", Type: "page", Title: "", URL: "http://localhost:3000"},
	})
	if len(tabs) != 2 || tabs[0].ID != "p1" || tabs[0].Title != "DeepSeek" || tabs[1].ID != "p2" || tabs[1].Title != "http://localhost:3000" {
		t.Fatalf("unexpected filtered tabs: %+v", tabs)
	}

	if got := normalizeBrowserURL("localhost:3000/app"); got != "http://localhost:3000/app" {
		t.Fatalf("normalize localhost = %q", got)
	}
	if got := normalizeBrowserURL("example.com/test"); got != "https://example.com/test" {
		t.Fatalf("normalize domain = %q", got)
	}
	if got := normalizeBrowserURL("https://chat.deepseek.com/share/abc"); got != "https://chat.deepseek.com/share/abc" {
		t.Fatalf("normalize https = %q", got)
	}
	if got := normalizeBrowserURL("rust gpui"); got != "https://www.google.com/search?q=rust+gpui" {
		t.Fatalf("normalize search = %q", got)
	}

	home := t.TempDir()
	syncChromeAutoConnect(home, 41234, "/devtools/browser/test-guid")
	raw, err := os.ReadFile(filepath.Join(home, ".config", "google-chrome", "DevToolsActivePort"))
	if err != nil {
		t.Fatal(err)
	}
	p2, ws2, ok := parseDevToolsActivePort(raw)
	if !ok || p2 != 41234 || ws2 != "/devtools/browser/test-guid" {
		t.Fatalf("synced DevToolsActivePort = (%d, %q, %v)", p2, ws2, ok)
	}
}
