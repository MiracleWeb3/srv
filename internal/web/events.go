//go:build !windows

package web

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"sync"
	"time"

	"github.com/gorilla/websocket"
)

type eventHub struct {
	mu   sync.Mutex
	subs map[chan struct{}]struct{}
}

func newEventHub() *eventHub {
	return &eventHub{subs: make(map[chan struct{}]struct{})}
}

func (e *eventHub) subscribe() (<-chan struct{}, func()) {
	ch := make(chan struct{}, 1)
	e.mu.Lock()
	e.subs[ch] = struct{}{}
	e.mu.Unlock()
	unsub := func() {
		e.mu.Lock()
		delete(e.subs, ch)
		e.mu.Unlock()
	}
	return ch, unsub
}

func (e *eventHub) notify() {
	e.mu.Lock()
	defer e.mu.Unlock()
	for ch := range e.subs {
		select {
		case ch <- struct{}{}:
		default:
		}
	}
}

func (s *server) eventHub() *eventHub {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.events == nil {
		s.events = newEventHub()
	}
	return s.events
}

func (s *server) notifyEvents() {
	s.mu.Lock()
	ev := s.events
	s.mu.Unlock()
	if ev != nil {
		ev.notify()
	}
}

type sessionsEvent struct {
	Type     string `json:"type"`
	Sessions []Info `json:"sessions"`
}

type grantsEvent struct {
	Type   string      `json:"type"`
	Grants []GrantView `json:"grants"`
}

type accessRequestsEvent struct {
	Type           string          `json:"type"`
	Requests       []AccessRequest `json:"requests"`
	ProtectedPaths []string        `json:"protected_paths,omitempty"`
}

func (s *server) eventsWS(w http.ResponseWriter, r *http.Request, private bool, v viewer) {
	retire := s.retire
	if private {
		retire = nil
	}
	var grantRetire <-chan struct{}
	var deviceRetire <-chan struct{}
	if !private && s.grants != nil && v.isGrant() {
		grantRetire = s.grants.RetireChan(v.grantID)
		if v.deviceID != "" {
			deviceRetire = s.grants.RetireDeviceChan(v.grantID, v.deviceID)
		}
		gr, ok := s.grants.Get(v.grantID)
		if !ok || !gr.Active(time.Now()) || (v.channel == "desktop" && !gr.AllowDesktop) || (v.channel == "web" && !gr.AllowWeb) || (v.deviceID != "" && !s.grants.HasDevice(v.grantID, v.deviceID)) {
			http.Error(w, "Please sign in again", http.StatusUnauthorized)
			return
		}
	}

	upgrader := websocket.Upgrader{
		CheckOrigin:      func(*http.Request) bool { return true },
		HandshakeTimeout: 5 * time.Second,
	}
	conn, err := upgrader.Upgrade(w, r, nil)
	if err != nil {
		return
	}
	defer conn.Close()

	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()

	conn.SetReadLimit(4 << 10)
	_ = conn.SetReadDeadline(time.Now().Add(70 * time.Second))
	conn.SetPongHandler(func(string) error {
		return conn.SetReadDeadline(time.Now().Add(70 * time.Second))
	})
	conn.SetPingHandler(func(appData string) error {
		_ = conn.SetReadDeadline(time.Now().Add(70 * time.Second))
		return conn.WriteControl(websocket.PongMessage, []byte(appData), time.Now().Add(4*time.Second))
	})
	go func() {
		defer cancel()
		for {
			if _, _, err := conn.ReadMessage(); err != nil {
				return
			}
			_ = conn.SetReadDeadline(time.Now().Add(70 * time.Second))
		}
	}()

	updates, unsub := s.eventHub().subscribe()
	defer unsub()

	preview := r.URL.Query().Get("preview") != "0"
	var lastSessions, lastGrants, lastReqs []byte

	send := func(force bool) error {
		sessions := s.collectSessions(ctx, v, preview)
		if sessions == nil {
			sessions = []Info{}
		}
		rawSessions, err := json.Marshal(sessionsEvent{Type: "sessions", Sessions: sessions})
		if err != nil {
			return err
		}
		if force || !bytes.Equal(rawSessions, lastSessions) {
			_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
			if err := conn.WriteMessage(websocket.TextMessage, rawSessions); err != nil {
				return err
			}
			lastSessions = rawSessions
		}

		if v.isRootAdmin() {
			grants := s.listGrantViewsWithSessions(ctx, sessions)
			rawGrants, err := json.Marshal(grantsEvent{Type: "grants", Grants: grants})
			if err != nil {
				return err
			}
			if force || !bytes.Equal(rawGrants, lastGrants) {
				_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
				if err := conn.WriteMessage(websocket.TextMessage, rawGrants); err != nil {
					return err
				}
				lastGrants = rawGrants
			}

			pg := s.pathGuard()
			reqs := pg.ListAll()
			rawReqs, err := json.Marshal(accessRequestsEvent{
				Type:           "access_requests",
				Requests:       reqs,
				ProtectedPaths: pg.ProtectedPaths(),
			})
			if err != nil {
				return err
			}
			if (force && len(reqs) > 0) || (!force && len(lastReqs) > 0 && !bytes.Equal(rawReqs, lastReqs)) || (!force && len(lastReqs) == 0 && len(reqs) > 0) {
				_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
				if err := conn.WriteMessage(websocket.TextMessage, rawReqs); err != nil {
					return err
				}
				lastReqs = rawReqs
			}
		} else if v.isGrant() {
			pg := s.pathGuard()
			reqs := pg.ListForGrant(v.grantID)
			rawReqs, err := json.Marshal(accessRequestsEvent{
				Type:     "my_access_requests",
				Requests: reqs,
			})
			if err != nil {
				return err
			}
			if (force && len(reqs) > 0) || (!force && len(lastReqs) > 0 && !bytes.Equal(rawReqs, lastReqs)) || (!force && len(lastReqs) == 0 && len(reqs) > 0) {
				_ = conn.SetWriteDeadline(time.Now().Add(10 * time.Second))
				if err := conn.WriteMessage(websocket.TextMessage, rawReqs); err != nil {
					return err
				}
				lastReqs = rawReqs
			}
		}
		return nil
	}

	if err := send(true); err != nil {
		return
	}

	pollTicker := time.NewTicker(1 * time.Second)
	defer pollTicker.Stop()
	pingTicker := time.NewTicker(10 * time.Second)
	defer pingTicker.Stop()

	closeRetired := func() {
		_ = conn.WriteControl(
			websocket.CloseMessage,
			websocket.FormatCloseMessage(websocket.ClosePolicyViolation, "access retired"),
			time.Now().Add(200*time.Millisecond),
		)
	}

	for {
		select {
		case <-ctx.Done():
			return
		case <-retire:
			return
		case <-grantRetire:
			closeRetired()
			return
		case <-deviceRetire:
			closeRetired()
			return
		case <-updates:
			if !private && s.grants != nil && v.isGrant() {
				gr, ok := s.grants.Get(v.grantID)
				if !ok || !gr.Active(time.Now()) || (v.channel == "desktop" && !gr.AllowDesktop) || (v.channel == "web" && !gr.AllowWeb) || (v.deviceID != "" && !s.grants.HasDevice(v.grantID, v.deviceID)) {
					closeRetired()
					return
				}
			}
			if err := send(false); err != nil {
				return
			}
		case <-pollTicker.C:
			if !private && s.grants != nil && v.isGrant() {
				gr, ok := s.grants.Get(v.grantID)
				if !ok || !gr.Active(time.Now()) || (v.channel == "desktop" && !gr.AllowDesktop) || (v.channel == "web" && !gr.AllowWeb) || (v.deviceID != "" && !s.grants.HasDevice(v.grantID, v.deviceID)) {
					closeRetired()
					return
				}
			}
			if err := send(false); err != nil {
				return
			}
		case <-pingTicker.C:
			if conn.WriteControl(websocket.PingMessage, nil, time.Now().Add(4*time.Second)) != nil {
				return
			}
		}
	}
}
