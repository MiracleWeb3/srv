//go:build !windows

package web

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"

	"srv.local/launcher/internal/command"
)

const (
	defaultOutputLines  = 200
	maxOutputLines      = 2000
	defaultTranscriptMs = 12
	maxTranscriptMsgs   = 100
	defaultAskTimeout   = 120
	maxAskTimeout       = 600
	defaultAskIdleMs    = 2200
	minAskIdleMs        = 15
	maxAskIdleMs        = 15000
	defaultMaxHops      = 3
	hardMaxHops         = 10
	maxAskPromptBytes   = 256 << 10
)

// TranscriptMessage is a single cleaned user or assistant turn extracted from
// an agent's structured session log (Antigravity / Claude Code).
type TranscriptMessage struct {
	Role      string `json:"role"`
	Text      string `json:"text"`
	Timestamp string `json:"timestamp,omitempty"`
	StepIndex int    `json:"step_index,omitempty"`
}

// SessionOutput is returned by GET /api/sessions/{id}/output.
type SessionOutput struct {
	ID             string              `json:"id"`
	Name           string              `json:"name,omitempty"`
	Agent          string              `json:"agent"`
	Dir            string              `json:"dir"`
	Source         string              `json:"source"`
	ConversationID string              `json:"conversation_id,omitempty"`
	Exited         bool                `json:"exited"`
	Shell          bool                `json:"shell"`
	Waiting        bool                `json:"waiting"`
	Busy           bool                `json:"busy"`
	Updated        int64               `json:"updated"`
	LineCount      int                 `json:"line_count"`
	Lines          []string            `json:"lines"`
	LastReply      string              `json:"last_reply,omitempty"`
	Messages       []TranscriptMessage `json:"messages,omitempty"`
}

// AskRequest is accepted by POST /api/sessions/{id}/ask.
type AskRequest struct {
	Prompt         string `json:"prompt"`
	Wait           *bool  `json:"wait,omitempty"`
	TimeoutSec     int    `json:"timeout_sec,omitempty"`
	IdleMs         int    `json:"idle_ms,omitempty"`
	DoneMarker     string `json:"done_marker,omitempty"`
	IdempotencyKey string `json:"idempotency_key,omitempty"`
	MaxHops        int    `json:"max_hops,omitempty"`
	Hop            int    `json:"hop,omitempty"`
}

// AskResponse is returned by POST /api/sessions/{id}/ask.
type AskResponse struct {
	ID             string   `json:"id"`
	Name           string   `json:"name,omitempty"`
	Agent          string   `json:"agent"`
	Dir            string   `json:"dir"`
	Status         string   `json:"status"`
	Source         string   `json:"source"`
	ConversationID string   `json:"conversation_id,omitempty"`
	Reply          string   `json:"reply,omitempty"`
	Waiting        bool     `json:"waiting"`
	Exited         bool     `json:"exited"`
	Busy           bool     `json:"busy"`
	Hop            int      `json:"hop"`
	ElapsedMs      int64    `json:"elapsed_ms"`
	Tail           []string `json:"tail,omitempty"`
}

type transcriptSnapshot struct {
	source            string
	conversationID    string
	messages          []TranscriptMessage
	lastReply         string
	lastUserStep      int
	lastAssistantStep int
	assistantCount    int
	busy              bool
	stopConfirmed     bool
}

type sessionTranscriptCache struct {
	rootPID       int
	agentKey      string
	kind          string // "agy" or "claude"
	path          string
	fullPath      string
	convID        string
	missUntilNano int64

	dev     uint64
	ino     uint64
	size    int64
	modNano int64
	offset  int64

	messages               []TranscriptMessage
	lastReply              string
	lastUserStep           int
	lastAssistantStep      int
	lastAnyStep            int
	assistantCount         int
	lastAssistantStatus    string
	lastAssistantTruncated bool

	claudeStep       int
	lastStopReason   string
	lastStopHookStep int

	hydratedStep    int
	hydratedSize    int64
	hydratedModNano int64
	hydratedReply   string

	readBuf    *bufio.Reader
	cachedSnap *transcriptSnapshot
}

func statIdentity(st os.FileInfo) (dev, ino uint64) {
	if sys, ok := st.Sys().(*syscall.Stat_t); ok && sys != nil {
		return uint64(sys.Dev), uint64(sys.Ino)
	}
	return 0, 0
}

func (p *session) cleanLines(maxLines int) (lines []string, info Info, count uint64) {
	if maxLines <= 0 {
		maxLines = defaultOutputLines
	}
	if maxLines > maxOutputLines {
		maxLines = maxOutputLines
	}

	p.mu.Lock()
	info = p.info
	count = p.count

	var screenLines []string
	if p.vt != nil {
		raw := strings.ReplaceAll(p.vt.String(), "\r\n", "\n")
		for _, ln := range strings.Split(raw, "\n") {
			screenLines = append(screenLines, strings.TrimRight(command.Clean(ln), " \t"))
		}
		for len(screenLines) > 0 && screenLines[len(screenLines)-1] == "" {
			screenLines = screenLines[:len(screenLines)-1]
		}
	}

	needHistory := 0
	if len(screenLines) < maxLines {
		needHistory = maxLines - len(screenLines)
	}
	if uint64(needHistory) > p.count {
		needHistory = int(p.count)
	}
	if needHistory > historyLines {
		needHistory = historyLines
	}

	all := make([]string, 0, needHistory+len(screenLines))
	start := p.count - uint64(needHistory)
	for i := start; i < p.count; i++ {
		all = append(all, strings.TrimRight(command.Clean(p.lines[i%historyLines]), " \t"))
	}
	all = append(all, screenLines...)
	p.mu.Unlock()

	for len(all) > 0 && all[len(all)-1] == "" {
		all = all[:len(all)-1]
	}
	if len(all) > maxLines {
		all = all[len(all)-maxLines:]
	}
	return all, info, count
}

func (p *session) waitingAndStatus() (Info, uint64, <-chan struct{}) {
	info := p.preview()
	p.mu.Lock()
	seq := p.ioSeq
	ch := p.changed
	p.mu.Unlock()
	return info, seq, ch
}

func (p *session) rootPID() int {
	p.procMu.Lock()
	defer p.procMu.Unlock()
	if p.finished || p.cmd == nil || p.cmd.Process == nil {
		return 0
	}
	return p.cmd.Process.Pid
}

func (p *session) resolveTranscript() (*transcriptSnapshot, bool) {
	info := p.status()
	if info.Shell {
		return nil, false
	}
	pid := p.rootPID()
	if pid <= 1 {
		return nil, false
	}
	agentLower := strings.ToLower(strings.TrimSpace(info.Agent))

	p.transcriptMu.Lock()
	defer p.transcriptMu.Unlock()

	if p.tCache == nil {
		p.tCache = &sessionTranscriptCache{
			lastUserStep:      -1,
			lastAssistantStep: -1,
			lastAnyStep:       -1,
			lastStopHookStep:  -1,
			hydratedStep:      -1,
		}
	}
	tc := p.tCache
	if tc.rootPID != pid || tc.agentKey != agentLower {
		*tc = sessionTranscriptCache{
			rootPID:           pid,
			agentKey:          agentLower,
			lastUserStep:      -1,
			lastAssistantStep: -1,
			lastAnyStep:       -1,
			lastStopHookStep:  -1,
			hydratedStep:      -1,
		}
	}

	// Fast path: reuse resolved transcript file path while it still exists on disk.
	var st os.FileInfo
	if tc.path != "" {
		if fst, err := os.Stat(tc.path); err == nil && !fst.IsDir() {
			// For Claude fallback cwd discovery, periodically check if a newer conversation file appeared only if idle >2s;
			// for FD-bound files, the file handle is exact.
			st = fst
		} else {
			tc.path = ""
			tc.fullPath = ""
			tc.convID = ""
			tc.kind = ""
			tc.cachedSnap = nil
			tc.offset = 0
		}
	}

	if tc.path == "" {
		nowNano := time.Now().UnixNano()
		if nowNano < tc.missUntilNano {
			return nil, false
		}
		pids := descendantPIDs(pid)

		if agentLower == "" || strings.Contains(agentLower, "agy") || strings.Contains(agentLower, "antigravity") {
			if appDir, convID, ok := findAgyConversationFromPIDs(pids); ok {
				tPath := filepath.Join(appDir, "brain", convID, ".system_generated", "logs", "transcript.jsonl")
				if fst, err := os.Stat(tPath); err == nil && !fst.IsDir() {
					tc.kind = "agy"
					tc.path = tPath
					tc.fullPath = filepath.Join(appDir, "brain", convID, ".system_generated", "logs", "transcript_full.jsonl")
					tc.convID = convID
					st = fst
				}
			}
		}

		if tc.path == "" && (agentLower == "" || strings.Contains(agentLower, "claude")) {
			if cPath, convID, ok := findClaudeTranscript(pids, info.Dir, info.Started); ok {
				if fst, err := os.Stat(cPath); err == nil && !fst.IsDir() {
					tc.kind = "claude"
					tc.path = cPath
					tc.fullPath = ""
					tc.convID = convID
					st = fst
				}
			}
		}

		if tc.path == "" {
			tc.missUntilNano = nowNano + int64(250*time.Millisecond)
			return nil, false
		}
	}

	snap, err := tc.updateFromDisk(st)
	if err != nil || snap == nil {
		return nil, false
	}
	return snap, true
}

func (tc *sessionTranscriptCache) resetParseState() {
	tc.offset = 0
	tc.messages = tc.messages[:0]
	tc.lastReply = ""
	tc.lastUserStep = -1
	tc.lastAssistantStep = -1
	tc.lastAnyStep = -1
	tc.assistantCount = 0
	tc.lastAssistantStatus = ""
	tc.lastAssistantTruncated = false
	tc.claudeStep = 0
	tc.lastStopReason = ""
	tc.lastStopHookStep = -1
	tc.hydratedStep = -1
	tc.hydratedReply = ""
	tc.cachedSnap = nil
}

func (tc *sessionTranscriptCache) updateFromDisk(st os.FileInfo) (*transcriptSnapshot, error) {
	dev, ino := statIdentity(st)
	sz := st.Size()
	modNano := st.ModTime().UnixNano()

	// Ultra-fast O(1) hit when transcript file metadata is completely unchanged!
	if tc.cachedSnap != nil && tc.dev == dev && tc.ino == ino && tc.size == sz && tc.modNano == modNano {
		if !tc.lastAssistantTruncated || tc.fullPath == "" {
			return tc.cachedSnap, nil
		}
		if fst, err := os.Stat(tc.fullPath); err == nil && fst.Size() == tc.hydratedSize && fst.ModTime().UnixNano() == tc.hydratedModNano {
			return tc.cachedSnap, nil
		}
	}

	if tc.offset > 0 && (tc.dev != dev || tc.ino != ino || sz < tc.offset) {
		tc.resetParseState()
	}

	f, err := os.Open(tc.path)
	if err != nil {
		return nil, err
	}
	defer f.Close()

	if tc.offset > 0 {
		if _, err := f.Seek(tc.offset, io.SeekStart); err != nil {
			tc.resetParseState()
			_, _ = f.Seek(0, io.SeekStart)
		}
	}

	if tc.readBuf == nil {
		tc.readBuf = bufio.NewReaderSize(f, 16*1024)
	} else {
		tc.readBuf.Reset(f)
	}
	r := tc.readBuf
	var consumed int64
	for {
		line, rErr := r.ReadBytes('\n')
		// Only commit complete newline-terminated JSONL records so partial concurrent writes are retried cleanly on next tick!
		if len(line) > 0 && line[len(line)-1] == '\n' {
			consumed += int64(len(line))
			trimmed := bytes.TrimSpace(line)
			if len(trimmed) > 0 {
				if tc.kind == "agy" {
					tc.consumeAgyLine(trimmed)
				} else {
					tc.consumeClaudeLine(trimmed)
				}
			}
		} else if len(line) > 0 && errors.Is(rErr, io.EOF) && tc.offset+consumed+int64(len(line)) == sz {
			// Single non-newline-terminated line at EOF: parse without advancing offset if incomplete JSON, advance only if valid JSON!
			trimmed := bytes.TrimSpace(line)
			if len(trimmed) > 0 && json.Valid(trimmed) {
				consumed += int64(len(line))
				if tc.kind == "agy" {
					tc.consumeAgyLine(trimmed)
				} else {
					tc.consumeClaudeLine(trimmed)
				}
			}
		}
		if rErr != nil {
			if errors.Is(rErr, io.EOF) {
				break
			}
			return nil, rErr
		}
	}

	tc.offset += consumed
	tc.dev = dev
	tc.ino = ino
	tc.size = sz
	tc.modNano = modNano

	if tc.kind == "agy" && tc.lastAssistantTruncated && tc.lastAssistantStep >= 0 && tc.fullPath != "" {
		var fullSize, fullMod int64
		if fst, err := os.Stat(tc.fullPath); err == nil && !fst.IsDir() {
			fullSize = fst.Size()
			fullMod = fst.ModTime().UnixNano()
		}
		if tc.hydratedStep != tc.lastAssistantStep || tc.hydratedSize != fullSize || tc.hydratedModNano != fullMod {
			if fullContent, ok := loadAgyFullStepContent(tc.fullPath, tc.lastAssistantStep); ok && strings.TrimSpace(fullContent) != "" {
				fullContent = strings.TrimSpace(fullContent)
				tc.hydratedStep = tc.lastAssistantStep
				tc.hydratedSize = fullSize
				tc.hydratedModNano = fullMod
				tc.hydratedReply = fullContent
			}
		}
		if tc.hydratedStep == tc.lastAssistantStep && tc.hydratedReply != "" {
			tc.lastReply = tc.hydratedReply
			for i := len(tc.messages) - 1; i >= 0; i-- {
				if tc.messages[i].StepIndex == tc.lastAssistantStep && tc.messages[i].Role == "assistant" {
					tc.messages[i].Text = tc.hydratedReply
					break
				}
			}
		}
	}

	// Retain at most maxTranscriptMsgs*2 in the rolling message window while preserving exact step counters.
	if len(tc.messages) > maxTranscriptMsgs*2 {
		copy(tc.messages, tc.messages[len(tc.messages)-maxTranscriptMsgs:])
		tc.messages = tc.messages[:maxTranscriptMsgs]
	}
	msgSnap := make([]TranscriptMessage, min(len(tc.messages), maxTranscriptMsgs))
	copy(msgSnap, tc.messages[max(0, len(tc.messages)-maxTranscriptMsgs):])

	snap := &transcriptSnapshot{
		conversationID:    tc.convID,
		messages:          msgSnap,
		lastReply:         tc.lastReply,
		lastUserStep:      tc.lastUserStep,
		lastAssistantStep: tc.lastAssistantStep,
		assistantCount:    tc.assistantCount,
	}
	if tc.kind == "agy" {
		snap.source = "agy_transcript"
		if tc.lastUserStep >= 0 {
			snap.busy = tc.lastAssistantStep <= tc.lastUserStep ||
				tc.lastAnyStep > tc.lastAssistantStep ||
				(tc.lastAssistantStatus != "" && tc.lastAssistantStatus != "DONE")
		}
	} else {
		snap.source = "claude_transcript"
		if tc.lastUserStep >= 0 {
			doneByStopHook := tc.lastStopHookStep > tc.lastUserStep && tc.lastAssistantStep > tc.lastUserStep
			doneByEndTurn := tc.lastAssistantStep > tc.lastUserStep && tc.lastStopReason != "tool_use"
			snap.stopConfirmed = doneByStopHook
			snap.busy = !(doneByStopHook || doneByEndTurn)
		}
	}
	tc.cachedSnap = snap
	return snap, nil
}

func (tc *sessionTranscriptCache) consumeAgyLine(line []byte) {
	var e agyTranscriptEntry
	if json.Unmarshal(line, &e) != nil {
		return
	}
	if e.StepIndex >= tc.lastAnyStep {
		tc.lastAnyStep = e.StepIndex
	}
	switch e.Type {
	case "USER_INPUT":
		text := stripAgyUserRequest(e.Content)
		if text != "" {
			tc.messages = append(tc.messages, TranscriptMessage{
				Role:      "user",
				Text:      text,
				Timestamp: e.CreatedAt,
				StepIndex: e.StepIndex,
			})
			tc.lastUserStep = e.StepIndex
		}
	case "PLANNER_RESPONSE":
		text := strings.TrimSpace(e.Content)
		if text != "" {
			tc.messages = append(tc.messages, TranscriptMessage{
				Role:      "assistant",
				Text:      text,
				Timestamp: e.CreatedAt,
				StepIndex: e.StepIndex,
			})
			tc.lastReply = text
			tc.lastAssistantStep = e.StepIndex
			tc.assistantCount++
			tc.lastAssistantStatus = e.Status
			tc.lastAssistantTruncated = false
			for _, tf := range e.TruncatedFields {
				if tf == "content" {
					tc.lastAssistantTruncated = true
					break
				}
			}
		}
	}
}

func (tc *sessionTranscriptCache) consumeClaudeLine(line []byte) {
	var rec struct {
		Type        string `json:"type"`
		Subtype     string `json:"subtype"`
		Timestamp   string `json:"timestamp"`
		IsSidechain bool   `json:"isSidechain"`
		Message     struct {
			Content    json.RawMessage `json:"content"`
			StopReason string          `json:"stop_reason"`
		} `json:"message"`
	}
	if json.Unmarshal(line, &rec) != nil || rec.IsSidechain {
		return
	}
	tc.claudeStep++
	step := tc.claudeStep
	switch rec.Type {
	case "user":
		if text, ok := extractClaudeText(rec.Message.Content); ok {
			tc.messages = append(tc.messages, TranscriptMessage{
				Role:      "user",
				Text:      text,
				Timestamp: rec.Timestamp,
				StepIndex: step,
			})
			tc.lastUserStep = step
		}
	case "assistant":
		if rec.Message.StopReason != "" {
			tc.lastStopReason = rec.Message.StopReason
		}
		if text, ok := extractClaudeText(rec.Message.Content); ok {
			tc.messages = append(tc.messages, TranscriptMessage{
				Role:      "assistant",
				Text:      text,
				Timestamp: rec.Timestamp,
				StepIndex: step,
			})
			tc.lastReply = text
			tc.lastAssistantStep = step
			tc.assistantCount++
		}
	case "system":
		if rec.Subtype == "stop_hook_summary" {
			tc.lastStopHookStep = step
		}
	}
}

func findAgyConversationFromPIDs(pids []int) (appDir, convID string, ok bool) {
	for _, pid := range pids {
		for _, target := range processFDTargets(pid) {
			if !strings.HasSuffix(target, ".lock") {
				continue
			}
			dir := filepath.Dir(target)
			if filepath.Base(dir) != "presence" {
				continue
			}
			base := filepath.Base(target)
			id := strings.TrimSuffix(base, ".lock")
			if id == "" || strings.ContainsAny(id, `/\`) || id == "." || id == ".." {
				continue
			}
			parent := filepath.Dir(dir)
			tPath := filepath.Join(parent, "brain", id, ".system_generated", "logs", "transcript.jsonl")
			if st, err := os.Stat(tPath); err == nil && !st.IsDir() {
				return parent, id, true
			}
		}
	}
	return "", "", false
}

type agyTranscriptEntry struct {
	StepIndex       int      `json:"step_index"`
	Source          string   `json:"source"`
	Type            string   `json:"type"`
	Status          string   `json:"status"`
	CreatedAt       string   `json:"created_at"`
	Content         string   `json:"content"`
	TruncatedFields []string `json:"truncated_fields"`
}

func stripAgyUserRequest(raw string) string {
	s := raw
	if start := strings.Index(s, "<USER_REQUEST>"); start >= 0 {
		s = s[start+len("<USER_REQUEST>"):]
		if end := strings.Index(s, "</USER_REQUEST>"); end >= 0 {
			s = s[:end]
		}
	}
	return strings.TrimSpace(s)
}

func readJSONLLines(path string, fn func(line []byte) error) error {
	f, err := os.Open(path)
	if err != nil {
		return err
	}
	defer f.Close()
	r := bufio.NewReaderSize(f, 64*1024)
	for {
		line, err := r.ReadBytes('\n')
		if len(line) > 0 {
			trimmed := bytes.TrimSpace(line)
			if len(trimmed) > 0 {
				if cbErr := fn(trimmed); cbErr != nil {
					return cbErr
				}
			}
		}
		if err != nil {
			if errors.Is(err, io.EOF) {
				return nil
			}
			return err
		}
	}
}

func loadAgyFullStepContent(fullPath string, targetStep int) (string, bool) {
	if fullPath == "" {
		return "", false
	}
	needle := []byte(`"step_index":` + strconv.Itoa(targetStep))
	needleSpaced := []byte(`"step_index": ` + strconv.Itoa(targetStep))
	matchesStepFast := func(line []byte) bool {
		return bytes.Contains(line, needle) || bytes.Contains(line, needleSpaced)
	}

	// Fast tail window probe (last 512 KiB): latest assistant turn is virtually always near EOF of transcript_full.jsonl.
	if f, err := os.Open(fullPath); err == nil {
		if st, sErr := f.Stat(); sErr == nil && st.Size() > 512*1024 {
			tailStart := st.Size() - 512*1024
			if _, seekErr := f.Seek(tailStart, io.SeekStart); seekErr == nil {
				r := bufio.NewReaderSize(f, 64*1024)
				_, _ = r.ReadBytes('\n') // Discard partial leading line at seek boundary.
				for {
					line, rErr := r.ReadBytes('\n')
					if len(line) > 0 {
						trimmed := bytes.TrimSpace(line)
						if len(trimmed) > 0 && matchesStepFast(trimmed) {
							var e agyTranscriptEntry
							if json.Unmarshal(trimmed, &e) == nil && e.StepIndex == targetStep {
								_ = f.Close()
								return e.Content, true
							}
						}
					}
					if rErr != nil {
						break
					}
				}
			}
		}
		_ = f.Close()
	}

	var found string
	var ok bool
	_ = readJSONLLines(fullPath, func(line []byte) error {
		if !matchesStepFast(line) {
			return nil
		}
		var e agyTranscriptEntry
		if json.Unmarshal(line, &e) != nil {
			return nil
		}
		if e.StepIndex == targetStep {
			found = e.Content
			ok = true
			return io.EOF
		}
		return nil
	})
	return found, ok
}

func parseAgyTranscriptFile(path, fullPath, convID string) (*transcriptSnapshot, error) {
	snap := &transcriptSnapshot{
		source:            "agy_transcript",
		conversationID:    convID,
		lastUserStep:      -1,
		lastAssistantStep: -1,
	}
	lastAnyStep := -1
	lastAssistantStatus := ""
	lastAssistantTruncated := false

	err := readJSONLLines(path, func(line []byte) error {
		var e agyTranscriptEntry
		if json.Unmarshal(line, &e) != nil {
			return nil
		}
		if e.StepIndex >= lastAnyStep {
			lastAnyStep = e.StepIndex
		}
		switch e.Type {
		case "USER_INPUT":
			text := stripAgyUserRequest(e.Content)
			if text != "" {
				snap.messages = append(snap.messages, TranscriptMessage{
					Role:      "user",
					Text:      text,
					Timestamp: e.CreatedAt,
					StepIndex: e.StepIndex,
				})
				snap.lastUserStep = e.StepIndex
			}
		case "PLANNER_RESPONSE":
			text := strings.TrimSpace(e.Content)
			if text != "" {
				snap.messages = append(snap.messages, TranscriptMessage{
					Role:      "assistant",
					Text:      text,
					Timestamp: e.CreatedAt,
					StepIndex: e.StepIndex,
				})
				snap.lastReply = text
				snap.lastAssistantStep = e.StepIndex
				snap.assistantCount++
				lastAssistantStatus = e.Status
				lastAssistantTruncated = false
				for _, tf := range e.TruncatedFields {
					if tf == "content" {
						lastAssistantTruncated = true
						break
					}
				}
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if lastAssistantTruncated && snap.lastAssistantStep >= 0 {
		if fullContent, ok := loadAgyFullStepContent(fullPath, snap.lastAssistantStep); ok && strings.TrimSpace(fullContent) != "" {
			fullContent = strings.TrimSpace(fullContent)
			snap.lastReply = fullContent
			for i := len(snap.messages) - 1; i >= 0; i-- {
				if snap.messages[i].StepIndex == snap.lastAssistantStep && snap.messages[i].Role == "assistant" {
					snap.messages[i].Text = fullContent
					break
				}
			}
		}
	}
	if snap.lastUserStep >= 0 {
		snap.busy = snap.lastAssistantStep <= snap.lastUserStep ||
			lastAnyStep > snap.lastAssistantStep ||
			(lastAssistantStatus != "" && lastAssistantStatus != "DONE")
	}
	return snap, nil
}

func encodeClaudeProjectDir(dir string) string {
	home, err := os.UserHomeDir()
	if err == nil && home != "" {
		if dir == "~" {
			dir = home
		} else if strings.HasPrefix(dir, "~/") {
			dir = filepath.Join(home, dir[2:])
		}
	}
	dir = filepath.Clean(dir)
	var b strings.Builder
	for _, r := range dir {
		if (r >= 'a' && r <= 'z') || (r >= 'A' && r <= 'Z') || (r >= '0' && r <= '9') {
			b.WriteRune(r)
		} else {
			b.WriteByte('-')
		}
	}
	return b.String()
}

func findClaudeTranscript(pids []int, sessionDir string, startedMs int64) (path, convID string, ok bool) {
	for _, pid := range pids {
		for _, target := range processFDTargets(pid) {
			if strings.HasSuffix(target, ".jsonl") && strings.Contains(target, string(filepath.Separator)+".claude"+string(filepath.Separator)+"projects"+string(filepath.Separator)) {
				if st, err := os.Stat(target); err == nil && !st.IsDir() {
					return target, strings.TrimSuffix(filepath.Base(target), ".jsonl"), true
				}
			}
		}
	}
	home, err := os.UserHomeDir()
	if err != nil || home == "" || sessionDir == "" {
		return "", "", false
	}
	projDir := filepath.Join(home, ".claude", "projects", encodeClaudeProjectDir(sessionDir))
	entries, err := os.ReadDir(projDir)
	if err != nil {
		return "", "", false
	}
	type candidate struct {
		path string
		id   string
		mod  time.Time
	}
	minMod := time.UnixMilli(startedMs - 5000)
	var cands []candidate
	for _, e := range entries {
		if e.IsDir() || !strings.HasSuffix(e.Name(), ".jsonl") {
			continue
		}
		info, err := e.Info()
		if err != nil || info.ModTime().Before(minMod) {
			continue
		}
		cands = append(cands, candidate{
			path: filepath.Join(projDir, e.Name()),
			id:   strings.TrimSuffix(e.Name(), ".jsonl"),
			mod:  info.ModTime(),
		})
	}
	if len(cands) == 0 {
		return "", "", false
	}
	sort.Slice(cands, func(i, j int) bool { return cands[i].mod.After(cands[j].mod) })
	return cands[0].path, cands[0].id, true
}

func extractClaudeText(raw json.RawMessage) (string, bool) {
	if len(raw) == 0 {
		return "", false
	}
	var plain string
	if json.Unmarshal(raw, &plain) == nil {
		plain = strings.TrimSpace(plain)
		return plain, plain != ""
	}
	var blocks []struct {
		Type string `json:"type"`
		Text string `json:"text"`
	}
	if json.Unmarshal(raw, &blocks) != nil {
		return "", false
	}
	var parts []string
	for _, b := range blocks {
		if b.Type == "text" && strings.TrimSpace(b.Text) != "" {
			parts = append(parts, strings.TrimSpace(b.Text))
		}
	}
	joined := strings.TrimSpace(strings.Join(parts, "\n\n"))
	return joined, joined != ""
}

func parseClaudeTranscriptFile(path, convID string) (*transcriptSnapshot, error) {
	snap := &transcriptSnapshot{
		source:            "claude_transcript",
		conversationID:    convID,
		lastUserStep:      -1,
		lastAssistantStep: -1,
	}
	step := 0
	lastStopReason := ""
	lastStopHookStep := -1

	err := readJSONLLines(path, func(line []byte) error {
		var rec struct {
			Type        string `json:"type"`
			Subtype     string `json:"subtype"`
			Timestamp   string `json:"timestamp"`
			IsSidechain bool   `json:"isSidechain"`
			Message     struct {
				Content    json.RawMessage `json:"content"`
				StopReason string          `json:"stop_reason"`
			} `json:"message"`
		}
		if json.Unmarshal(line, &rec) != nil || rec.IsSidechain {
			return nil
		}
		step++
		switch rec.Type {
		case "user":
			if text, ok := extractClaudeText(rec.Message.Content); ok {
				snap.messages = append(snap.messages, TranscriptMessage{
					Role:      "user",
					Text:      text,
					Timestamp: rec.Timestamp,
					StepIndex: step,
				})
				snap.lastUserStep = step
			}
		case "assistant":
			if rec.Message.StopReason != "" {
				lastStopReason = rec.Message.StopReason
			}
			if text, ok := extractClaudeText(rec.Message.Content); ok {
				snap.messages = append(snap.messages, TranscriptMessage{
					Role:      "assistant",
					Text:      text,
					Timestamp: rec.Timestamp,
					StepIndex: step,
				})
				snap.lastReply = text
				snap.lastAssistantStep = step
				snap.assistantCount++
			}
		case "system":
			if rec.Subtype == "stop_hook_summary" {
				lastStopHookStep = step
			}
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	if snap.lastUserStep >= 0 {
		doneByStopHook := lastStopHookStep > snap.lastUserStep && snap.lastAssistantStep > snap.lastUserStep
		doneByEndTurn := snap.lastAssistantStep > snap.lastUserStep && lastStopReason != "tool_use"
		snap.stopConfirmed = doneByStopHook
		snap.busy = !(doneByStopHook || doneByEndTurn)
	}
	return snap, nil
}

func trimMessages(msgs []TranscriptMessage, limit int) []TranscriptMessage {
	if limit <= 0 {
		limit = defaultTranscriptMs
	}
	if limit > maxTranscriptMsgs {
		limit = maxTranscriptMsgs
	}
	if len(msgs) <= limit {
		return msgs
	}
	return msgs[len(msgs)-limit:]
}

func diffTerminalLines(before, after []string, prompt string) string {
	if len(after) == 0 {
		return ""
	}
	start := 0
	if len(before) > 0 {
		anchor := before
		if len(anchor) > 12 {
			anchor = anchor[len(anchor)-12:]
		}
		for matchLen := len(anchor); matchLen >= 1; matchLen-- {
			sub := anchor[len(anchor)-matchLen:]
			found := -1
			for i := len(after) - matchLen; i >= 0; i-- {
				ok := true
				for j := 0; j < matchLen; j++ {
					if after[i+j] != sub[j] {
						ok = false
						break
					}
				}
				if ok {
					found = i + matchLen
					break
				}
			}
			if found >= 0 {
				start = found
				break
			}
		}
	}
	diff := after[start:]
	if len(diff) == 0 {
		tailN := min(len(after), 40)
		diff = after[len(after)-tailN:]
	}
	firstPromptLine := strings.TrimSpace(strings.Split(strings.ReplaceAll(prompt, "\r\n", "\n"), "\n")[0])
	if firstPromptLine != "" && len(diff) > 1 {
		if strings.TrimSpace(diff[0]) == firstPromptLine || strings.HasSuffix(strings.TrimSpace(diff[0]), firstPromptLine) {
			diff = diff[1:]
		}
	}
	return strings.TrimSpace(strings.Join(diff, "\n"))
}

func matchDoneMarkerInDiff(diffText, marker, prompt string) (cleaned string, matched bool) {
	if marker == "" || diffText == "" {
		return "", false
	}
	lines := strings.Split(diffText, "\n")
	var kept []string
	for _, ln := range lines {
		trimmed := strings.TrimSpace(ln)
		// Ignore echoed prompt line containing the marker literal inside printf/echo quotes.
		if strings.Contains(prompt, marker) && (strings.Contains(trimmed, "printf") || strings.Contains(trimmed, "echo ")) && strings.Contains(trimmed, marker) {
			continue
		}
		if idx := strings.Index(ln, marker); idx >= 0 {
			prefix := strings.TrimRight(ln[:idx], " \t")
			if prefix != "" {
				kept = append(kept, prefix)
			}
			return strings.TrimSpace(strings.Join(kept, "\n")), true
		}
		kept = append(kept, ln)
	}
	return "", false
}

func parseIntQuery(r *http.Request, key string, fallback int) int {
	raw := strings.TrimSpace(r.URL.Query().Get(key))
	if raw == "" {
		return fallback
	}
	v, err := strconv.Atoi(raw)
	if err != nil {
		return fallback
	}
	return v
}

func parseHopHeader(r *http.Request) int {
	raw := strings.TrimSpace(r.Header.Get("X-Srv-Hop"))
	if raw == "" {
		return 0
	}
	v, err := strconv.Atoi(raw)
	if err != nil || v < 0 {
		return 0
	}
	return v
}

func (s *server) sessionOutput(w http.ResponseWriter, r *http.Request, sess *session) {
	linesParam := parseIntQuery(r, "lines", defaultOutputLines)
	msgsParam := parseIntQuery(r, "messages", defaultTranscriptMs)
	sourcePref := strings.ToLower(strings.TrimSpace(r.URL.Query().Get("source")))
	if sourcePref == "" {
		sourcePref = "auto"
	}

	lines, info, _ := sess.cleanLines(linesParam)
	prev := sess.preview()

	out := SessionOutput{
		ID:        info.ID,
		Name:      info.Name,
		Agent:     info.Agent,
		Dir:       info.Dir,
		Source:    "terminal",
		Exited:    info.Exited,
		Shell:     info.Shell,
		Waiting:   prev.Waiting,
		Updated:   info.Updated,
		LineCount: len(lines),
		Lines:     lines,
	}

	if sourcePref != "terminal" {
		if snap, ok := sess.resolveTranscript(); ok {
			out.Source = snap.source
			out.ConversationID = snap.conversationID
			out.Busy = snap.busy && !info.Exited
			out.LastReply = snap.lastReply
			out.Messages = trimMessages(snap.messages, msgsParam)
		}
	}
	if out.Lines == nil {
		out.Lines = []string{}
	}
	jsonOut(w, out)
}

func (s *server) sessionAsk(w http.ResponseWriter, r *http.Request, sess *session) {
	r.Body = http.MaxBytesReader(w, r.Body, maxAskPromptBytes+8192)
	var req AskRequest
	if !decode(w, r, &req) {
		return
	}
	if req.Prompt == "" || len(req.Prompt) > maxAskPromptBytes || strings.ContainsAny(req.Prompt, "\x1b\x00") {
		http.Error(w, "prompt must be non-empty text without control escape bytes", http.StatusBadRequest)
		return
	}

	maxHops := req.MaxHops
	if maxHops <= 0 {
		maxHops = defaultMaxHops
	}
	if maxHops > hardMaxHops {
		maxHops = hardMaxHops
	}
	hop := max(parseHopHeader(r), req.Hop)
	if hop < 0 {
		hop = 0
	}
	if hop >= maxHops {
		http.Error(w, fmt.Sprintf("agent hop limit reached (hop %d >= max_hops %d)", hop, maxHops), http.StatusTooManyRequests)
		return
	}

	wait := true
	if req.Wait != nil {
		wait = *req.Wait
	}
	timeoutSec := req.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = defaultAskTimeout
	}
	if timeoutSec > maxAskTimeout {
		timeoutSec = maxAskTimeout
	}
	idleMs := req.IdleMs
	if idleMs <= 0 {
		idleMs = defaultAskIdleMs
	}
	if idleMs < minAskIdleMs {
		idleMs = minAskIdleMs
	}
	if idleMs > maxAskIdleMs {
		idleMs = maxAskIdleMs
	}
	doneMarker := strings.TrimSpace(req.DoneMarker)

	if wait {
		rc := http.NewResponseController(w)
		_ = rc.SetWriteDeadline(time.Now().Add(time.Duration(timeoutSec)*time.Second + 15*time.Second))
	}

	idempKey := strings.TrimSpace(req.IdempotencyKey)
	if idempKey == "" {
		idempKey = strings.TrimSpace(r.Header.Get("Idempotency-Key"))
	}

	// Ultra-fast non-blocking fire-and-forget path (<0.2ms): skips 2000-line history copy,
	// /proc transcript lookup, and 50ms synchronous paste->CR sleep.
	if !wait {
		startedAt := time.Now()
		baseInfo := sess.status()
		if baseInfo.Exited {
			http.Error(w, "process exited", http.StatusConflict)
			return
		}
		var err error
		if (baseInfo.Shell || strings.EqualFold(baseInfo.Agent, "shell")) && doneMarker != "" && idempKey == "" {
			err = sess.writeOnce(input{Type: "fast_cmd", Text: req.Prompt}, "")
		} else {
			err = sess.writePromptAsync(req.Prompt, idempKey)
		}
		if err != nil {
			http.Error(w, err.Error(), http.StatusConflict)
			return
		}
		jsonOut(w, AskResponse{
			ID:        baseInfo.ID,
			Name:      baseInfo.Name,
			Agent:     baseInfo.Agent,
			Dir:       baseInfo.Dir,
			Status:    "sent",
			Source:    "async_pty",
			Busy:      true,
			Hop:       hop + 1,
			ElapsedMs: time.Since(startedAt).Milliseconds(),
		})
		return
	}

	req.IdempotencyKey = idempKey
	req.TimeoutSec = timeoutSec
	req.IdleMs = idleMs
	req.DoneMarker = doneMarker
	req.MaxHops = maxHops
	req.Hop = hop

	resp, err := s.executeAskSync(r.Context(), sess, req)
	if err != nil {
		if errors.Is(err, context.Canceled) || errors.Is(err, context.DeadlineExceeded) {
			return
		}
		http.Error(w, err.Error(), http.StatusConflict)
		return
	}
	jsonOut(w, resp)
}

func (s *server) executeAskSync(ctx context.Context, sess *session, req AskRequest) (AskResponse, error) {
	timeoutSec := req.TimeoutSec
	if timeoutSec <= 0 {
		timeoutSec = defaultAskTimeout
	}
	if timeoutSec > maxAskTimeout {
		timeoutSec = maxAskTimeout
	}
	idleMs := req.IdleMs
	if idleMs <= 0 {
		idleMs = defaultAskIdleMs
	}
	if idleMs < minAskIdleMs {
		idleMs = minAskIdleMs
	}
	if idleMs > maxAskIdleMs {
		idleMs = maxAskIdleMs
	}
	doneMarker := strings.TrimSpace(req.DoneMarker)

	startedAt := time.Now()
	baseLines, baseInfo, _ := sess.cleanLines(maxOutputLines)
	if baseInfo.Exited {
		return AskResponse{}, errors.New("process exited")
	}
	sess.mu.Lock()
	baseIOSeq := sess.ioSeq
	sess.mu.Unlock()

	var baseTranscript *transcriptSnapshot
	baseAssistantStep := -1
	baseAssistantCount := 0
	if snap, ok := sess.resolveTranscript(); ok {
		baseTranscript = snap
		baseAssistantStep = snap.lastAssistantStep
		baseAssistantCount = snap.assistantCount
	}

	idempKey := strings.TrimSpace(req.IdempotencyKey)
	inputMode := "prompt"
	if (baseInfo.Shell || strings.EqualFold(baseInfo.Agent, "shell")) && doneMarker != "" && idempKey == "" {
		inputMode = "fast_cmd"
	}
	if err := sess.writeOnce(input{Type: inputMode, Text: req.Prompt}, idempKey); err != nil {
		return AskResponse{}, err
	}

	resp := AskResponse{
		ID:     baseInfo.ID,
		Name:   baseInfo.Name,
		Agent:  baseInfo.Agent,
		Dir:    baseInfo.Dir,
		Source: "terminal",
		Hop:    req.Hop + 1,
	}
	if baseTranscript != nil {
		resp.Source = baseTranscript.source
		resp.ConversationID = baseTranscript.conversationID
	}

	deadline := time.NewTimer(time.Duration(timeoutSec) * time.Second)
	defer deadline.Stop()
	poll := time.NewTicker(40 * time.Millisecond)
	defer poll.Stop()

	idleDur := time.Duration(idleMs) * time.Millisecond
	lastChangeAt := time.Now()
	lastSeenSeq := baseIOSeq
	sawActivity := false
	sentAt := time.Now()

	for {
		curInfo, curSeq, ch := sess.waitingAndStatus()
		if curSeq > lastSeenSeq {
			lastSeenSeq = curSeq
			lastChangeAt = time.Now()
			sawActivity = true
		}

		if curInfo.Exited {
			afterLines, _, _ := sess.cleanLines(maxOutputLines)
			resp.Status = "exited"
			resp.Exited = true
			resp.ElapsedMs = time.Since(startedAt).Milliseconds()
			resp.Tail = tailSlice(afterLines, 24)
			if snap, ok := sess.resolveTranscript(); ok && (snap.lastAssistantStep > baseAssistantStep || snap.assistantCount > baseAssistantCount) {
				resp.Source = snap.source
				resp.ConversationID = snap.conversationID
				resp.Reply = snap.lastReply
			} else {
				resp.Reply = diffTerminalLines(baseLines, afterLines, req.Prompt)
			}
			return resp, nil
		}

		// Zero-idle sentinel fast path: return immediately when DoneMarker is emitted.
		if sawActivity && doneMarker != "" {
			afterLines, _, _ := sess.cleanLines(maxOutputLines)
			diff := diffTerminalLines(baseLines, afterLines, req.Prompt)
			if cleaned, ok := matchDoneMarkerInDiff(diff, doneMarker, req.Prompt); ok {
				resp.Status = "completed"
				resp.Source = "terminal_marker"
				resp.Reply = cleaned
				resp.Busy = false
				resp.ElapsedMs = time.Since(startedAt).Milliseconds()
				resp.Tail = tailSlice(afterLines, 24)
				return resp, nil
			}
		}

		// After initial paste/echo settles, surface interactive approval prompts immediately.
		if time.Since(sentAt) >= 400*time.Millisecond && curInfo.Waiting {
			afterLines, _, _ := sess.cleanLines(100)
			resp.Status = "waiting_approval"
			resp.Waiting = true
			resp.Busy = true
			resp.ElapsedMs = time.Since(startedAt).Milliseconds()
			resp.Tail = tailSlice(afterLines, 24)
			resp.Reply = strings.Join(resp.Tail, "\n")
			return resp, nil
		}

		quietFor := time.Since(lastChangeAt)

		// Dual-plane check: prefer structured agent transcript when available.
		if snap, ok := sess.resolveTranscript(); ok {
			resp.Source = snap.source
			resp.ConversationID = snap.conversationID
			hasNewReply := (snap.lastAssistantStep > baseAssistantStep || snap.assistantCount > baseAssistantCount) && strings.TrimSpace(snap.lastReply) != ""
			neededQuiet := idleDur
			if snap.stopConfirmed && neededQuiet > 700*time.Millisecond {
				neededQuiet = 700 * time.Millisecond
			}
			if hasNewReply && !snap.busy && quietFor >= neededQuiet {
				if snap2, ok2 := sess.resolveTranscript(); ok2 && !snap2.busy && strings.TrimSpace(snap2.lastReply) != "" {
					afterLines, _, _ := sess.cleanLines(60)
					resp.Status = "completed"
					resp.Source = snap2.source
					resp.ConversationID = snap2.conversationID
					resp.Reply = snap2.lastReply
					resp.Busy = false
					resp.ElapsedMs = time.Since(startedAt).Milliseconds()
					resp.Tail = tailSlice(afterLines, 16)
					return resp, nil
				}
			}
		} else if sawActivity && quietFor >= idleDur {
			afterLines, _, _ := sess.cleanLines(maxOutputLines)
			resp.Status = "completed"
			resp.Source = "terminal"
			resp.Reply = diffTerminalLines(baseLines, afterLines, req.Prompt)
			resp.Busy = false
			resp.ElapsedMs = time.Since(startedAt).Milliseconds()
			resp.Tail = tailSlice(afterLines, 24)
			return resp, nil
		}

		select {
		case <-ctx.Done():
			return AskResponse{}, ctx.Err()
		case <-sess.done:
		case <-deadline.C:
			afterLines, _, _ := sess.cleanLines(maxOutputLines)
			resp.Status = "timeout"
			resp.Busy = true
			resp.Waiting = curInfo.Waiting
			resp.ElapsedMs = time.Since(startedAt).Milliseconds()
			resp.Tail = tailSlice(afterLines, 24)
			if snap, ok := sess.resolveTranscript(); ok {
				resp.Source = snap.source
				resp.ConversationID = snap.conversationID
				if snap.lastAssistantStep > baseAssistantStep || snap.assistantCount > baseAssistantCount {
					resp.Reply = snap.lastReply
				}
			} else {
				resp.Reply = diffTerminalLines(baseLines, afterLines, req.Prompt)
			}
			return resp, nil
		case <-ch:
		case <-poll.C:
		}
	}
}

func tailSlice(lines []string, n int) []string {
	if len(lines) <= n {
		return lines
	}
	return lines[len(lines)-n:]
}
