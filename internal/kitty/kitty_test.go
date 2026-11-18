package kitty

import (
	"srv.local/launcher/internal/config"
	"testing"
)

func TestImageDestination(t *testing.T) {
	c := config.Config{Servers: []config.Server{{Host: "srv1"}, {Host: "srv2"}}}
	for _, test := range []struct {
		argv []string
		want string
	}{
		{[]string{"kitten", "ssh", "--kitten", "share_connections=no", "-t", "srv1", "exec something"}, "srv1"},
		{[]string{"ssh", "srv1"}, "srv1"},
		{[]string{"ssh", "-p", "2022", "srv1"}, ""},
		{[]string{"ssh", "-oHostName=other", "srv1"}, ""},
		{[]string{"ssh", "elsewhere", "srv2"}, ""},
		{[]string{"bash"}, ""},
	} {
		w := winJSON{Cmdline: test.argv, Vars: map[string]string{"srv_host": "srv2"}}
		if got := peer(w, c); got != test.want {
			t.Errorf("peer(%v) = %q, want %q", test.argv, got, test.want)
		}
	}
}
