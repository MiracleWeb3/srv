package main

import "testing"

func TestParseAccessTUI(t *testing.T) {
	cases := []struct {
		args         []string
		wantHost     string
		wantExplicit bool
		wantOK       bool
	}{
		{nil, "", false, true},
		{[]string{"--host", "node1"}, "node1", false, true},
		{[]string{"--host=node1"}, "node1", false, true},
		{[]string{"ui"}, "", true, true},
		{[]string{"ui", "--host", "node1"}, "node1", true, true},
		{[]string{"--host", "node1", "ui"}, "node1", true, true},
		{[]string{"list"}, "", false, false},
		{[]string{"add", "vasya"}, "", false, false},
		{[]string{"--host"}, "", false, false},
		{[]string{"--help"}, "", false, false},
	}
	for _, tc := range cases {
		host, explicit, ok := parseAccessTUI(tc.args)
		if host != tc.wantHost || explicit != tc.wantExplicit || ok != tc.wantOK {
			t.Fatalf("parseAccessTUI(%v) = (%q, %v, %v), want (%q, %v, %v)",
				tc.args, host, explicit, ok, tc.wantHost, tc.wantExplicit, tc.wantOK)
		}
	}
}
