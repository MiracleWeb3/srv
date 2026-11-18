package kitty

import "testing"

func TestListWithChangedOptionalFields(t *testing.T) {
	raw := []byte(`[{"tabs":[{"id":"3","title":{"next":1},"unknown":[true],"windows":[{"id":9,"user_vars":false,"foreground_processes":"changed","cmdline":null}]}]}]`)
	if err := ValidateList(raw); err != nil {
		t.Fatal(err)
	}
	for _, s := range []string{"null", "{}", `[{"tabs":[{"id":1,"windows":[{}]}]}]`} {
		if ValidateList([]byte(s)) == nil {
			t.Fatalf("accepted absent IDs: %s", s)
		}
	}
}
