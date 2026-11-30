package nodeclient

import (
	"bytes"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/gorilla/websocket"
	"srv.local/launcher/internal/clipboard"
	"srv.local/launcher/internal/ptyio"
)

func TestWriteDesktopFrameEmitsOSC52Clipboard(t *testing.T) {
	const copied = "плохо: top\nШаг 4."
	var out bytes.Buffer
	err := writeDesktopFrame(&out, desktopFrame{
		Data:      "\x1b[1;1Hhello\x1b[?2026l",
		Clipboard: copied,
		Cols:      80,
		Rows:      24,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasSuffix(out.String(), clipboard.OSC52(copied)) {
		t.Fatalf("writeDesktopFrame did not append OSC 52: %q", out.String())
	}
}

// AttachSession negotiates WS compression, acks frames that carry Seq, and
// omits acks when talking to older servers (Seq == 0).
func TestAttachSessionAcksSequencedFramesAndNegotiatesCompression(t *testing.T) {
	gotAck := make(chan string, 4)
	compressed := make(chan bool, 1)
	upgrader := websocket.Upgrader{EnableCompression: true, CheckOrigin: func(*http.Request) bool { return true }}

	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasSuffix(r.URL.Path, "/resize") {
			w.WriteHeader(http.StatusNoContent)
			return
		}
		compressed <- strings.Contains(r.Header.Get("Sec-WebSocket-Extensions"), "permessage-deflate")
		conn, err := upgrader.Upgrade(w, r, nil)
		if err != nil {
			return
		}
		defer conn.Close()
		conn.EnableWriteCompression(true)
		_ = conn.WriteJSON(desktopFrame{Seq: 7, Data: "hello", Cols: 80, Rows: 24})
		for {
			typ, msg, err := conn.ReadMessage()
			if err != nil {
				return
			}
			if typ == websocket.TextMessage {
				gotAck <- string(msg)
				_ = conn.WriteJSON(desktopFrame{Seq: 8, Data: "done", Cols: 80, Rows: 24, Exited: true})
				return
			}
		}
	}))
	defer srv.Close()

	c := New(srv.URL, "token", srv.Client())
	att, err := c.AttachSession("0123456789abcdef0123456789abcdef", ptyio.Size{Cols: 80, Rows: 24})
	if err != nil {
		t.Fatal(err)
	}
	defer att.Close()

	buf := make([]byte, 256)
	_, _ = att.Read(buf)

	select {
	case ok := <-compressed:
		if !ok {
			t.Fatal("client did not advertise permessage-deflate compression")
		}
	case <-time.After(2 * time.Second):
		t.Fatal("timed out waiting for WS handshake")
	}
	select {
	case msg := <-gotAck:
		if !strings.Contains(msg, `"type":"ack"`) || !strings.Contains(msg, `"text":"7"`) {
			t.Fatalf("unexpected ack payload: %s", msg)
		}
	case <-time.After(2 * time.Second):
		t.Fatal("client did not ack sequenced frame")
	}
}
