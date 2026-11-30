package clipboard

import (
	"encoding/base64"
	"strings"
	"testing"
)

func TestDecodeOSC52(t *testing.T) {
	text := "плохо: line 1\n- Ослабить _EVERYDAY_ANCHOR\nШаг 4."
	enc := base64.StdEncoding.EncodeToString([]byte(text))

	cases := []struct {
		name string
		in   string
		want string
		ok   bool
	}{
		{"standard", "52;c;" + enc, text, true},
		{"empty_selection_target", "52;;" + enc, text, true},
		{"wrapped_base64", "52;c;" + enc[:8] + "\r\n" + enc[8:], text, true},
		{"unpadded_base64", "52;c;" + strings.TrimRight(enc, "="), text, true},
		{"query_rejected", "52;c;?", "", false},
		{"empty_rejected", "52;c;", "", false},
		{"wrong_cmd", "53;c;" + enc, "", false},
		{"nul_rejected", "52;c;" + base64.StdEncoding.EncodeToString([]byte("a\x00b")), "", false},
		{"invalid_utf8", "52;c;" + base64.StdEncoding.EncodeToString([]byte{0xff, 0xfe}), "", false},
	}
	for _, tc := range cases {
		got, ok := DecodeOSC52([]byte(tc.in))
		if ok != tc.ok || got != tc.want {
			t.Errorf("%s: DecodeOSC52(%q) = (%q, %v), want (%q, %v)", tc.name, tc.in, got, ok, tc.want, tc.ok)
		}
	}
}
