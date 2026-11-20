package ssh

import (
	"bytes"
	"srv.local/launcher/internal/keyseq"
	"testing"
	"time"
)

func TestLinkInputFragments(t *testing.T) {
	raw := []byte("Привет\x1b[13;2u\x03\x1b[A\x1b[<0;4;7M\x1b[200~\a\x1b hello\x1b[201~\x1b[32;3u")
	for size := 1; size < 16; size++ {
		var out bytes.Buffer
		var stream keyseq.Stream
		opens := 0
		for i := 0; i < len(raw); i += size {
			stream.Feed(raw[i:min(i+size, len(raw))], func(b []byte, paste bool) {
				if !paste && isCompose(string(b)) {
					opens++
					return
				}
				out.Write(b)
			})
		}
		if opens != 1 || !bytes.Equal(out.Bytes(), raw[:len(raw)-7]) || stream.Pending() {
			t.Fatalf("size %d: %q opens %d", size, out.String(), opens)
		}
	}
}
func TestPredictiveLayer(t *testing.T) {
	now := time.Now()
	const key = "ш"
	p := prediction{}
	p.typed([]byte(key), now)
	if p.desired(now.Add(time.Second)) != "" {
		t.Fatal("predicted without evidence of echo")
	}
	p.output([]byte(key), now.Add(80*time.Millisecond))
	p.typed([]byte("и"), now.Add(90*time.Millisecond))
	if p.desired(now.Add(90*time.Millisecond)) != "и" {
		t.Fatal("slow echo not predicted")
	}
	t.Setenv("SRV_WORKSPACE_SOCKET", "")
	p.render("predict")
	if p.visible != "" {
		t.Fatal("standalone SSH cannot paint a mux overlay")
	}

}
func TestProtocolBoundaries(t *testing.T) {
	prefix := []byte("\x1b]777;srv-nonce;")
	ordinary := "\x1b[>3u\x1b]8;;https://example.org\x1b\\abc\x1b_Gq=2;aaaa\x1b\\"
	m := wireMarkers{prefix: prefix}
	var out bytes.Buffer
	var seen []string
	for _, b := range []byte(ordinary + string(prefix) + "direct\a" + ordinary) {
		m.feed([]byte{b}, func(b []byte) { out.Write(b) }, func(s string) { seen = append(seen, s) })
	}
	if len(seen) != 1 || seen[0] != "direct" || out.String() != ordinary+ordinary {
		t.Fatal("marker decoder changed protocol bytes")
	}

}
func TestComposeTransaction(t *testing.T) {
	l := link{edit: &editor{}, attempt: 1, paste: true}
	for _, s := range []string{"проект", "\x1b[13;2u", "два!", "\x7f", "\r"} {
		l.key([]byte(s), false)
	}
	if len(l.queue) != 1 || string(l.queue[0].data) != "\x1b[200~проект\nдва\x1b[201~\r" || l.edit != nil {
		t.Fatal("compose did not produce one paste")
	}
}
