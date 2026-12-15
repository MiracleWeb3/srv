package nodeclient

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
)

type TranscriptMessage struct {
	Role      string `json:"role"`
	Text      string `json:"text"`
	Timestamp string `json:"timestamp,omitempty"`
	StepIndex int    `json:"step_index,omitempty"`
}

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

type AskRequest struct {
	Prompt         string `json:"prompt"`
	Wait           *bool  `json:"wait,omitempty"`
	TimeoutSec     int    `json:"timeout_sec,omitempty"`
	IdleMs         int    `json:"idle_ms,omitempty"`
	IdempotencyKey string `json:"idempotency_key,omitempty"`
	MaxHops        int    `json:"max_hops,omitempty"`
	Hop            int    `json:"hop,omitempty"`
}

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

type FileEntry struct {
	Name    string `json:"name"`
	IsDir   bool   `json:"is_dir"`
	Size    int64  `json:"size"`
	Mode    string `json:"mode"`
	ModTime int64  `json:"mod_time"`
}

type FileListing struct {
	Path    string      `json:"path"`
	Parent  string      `json:"parent"`
	Entries []FileEntry `json:"entries"`
}

type FilePreview struct {
	Path      string `json:"path"`
	Size      int64  `json:"size"`
	ModTime   int64  `json:"mod_time"`
	Truncated bool   `json:"truncated"`
	Binary    bool   `json:"binary"`
	Content   string `json:"content"`
}

type FileWriteResult struct {
	Path    string `json:"path"`
	Size    int    `json:"size"`
	ModTime int64  `json:"mod_time"`
}

func (c *Client) doRequestEx(ctx context.Context, method, path string, body io.Reader, contentType string, headers map[string]string, longPoll bool, out any) error {
	if c.baseURL == "" || c.token == "" {
		return errors.New("node URL and token are not configured")
	}
	if ctx == nil {
		ctx = context.Background()
	}
	req, err := http.NewRequestWithContext(ctx, method, c.baseURL+path, body)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", c.authHeader())
	if contentType != "" {
		req.Header.Set("Content-Type", contentType)
	}
	for k, v := range headers {
		if v != "" {
			req.Header.Set(k, v)
		}
	}
	hc := c.httpClient
	if longPoll && hc != nil {
		// Long-running /ask calls are bounded by ctx rather than the 20s pooled client Timeout.
		hc = &http.Client{Transport: hc.Transport}
	}
	resp, err := hc.Do(req)
	if err != nil {
		return err
	}
	defer func() {
		_, _ = io.Copy(io.Discard, io.LimitReader(resp.Body, 4096))
		_ = resp.Body.Close()
	}()
	if resp.StatusCode >= 400 {
		msgBytes, _ := io.ReadAll(io.LimitReader(resp.Body, 8192))
		return &APIError{
			StatusCode: resp.StatusCode,
			Message:    strings.TrimSpace(string(msgBytes)),
		}
	}
	if out != nil && resp.StatusCode != http.StatusNoContent {
		if err := json.NewDecoder(resp.Body).Decode(out); err != nil {
			return fmt.Errorf("response %s %s: %w", method, path, err)
		}
	}
	return nil
}

func (c *Client) SendInput(ctx context.Context, id, inputType, text, idempotencyKey string) error {
	if !sessionIDPattern.MatchString(id) {
		return errors.New("invalid session ID")
	}
	payload, err := json.Marshal(struct {
		Type string `json:"type"`
		Text string `json:"text"`
	}{Type: inputType, Text: text})
	if err != nil {
		return err
	}
	var hdr map[string]string
	if idempotencyKey != "" {
		hdr = map[string]string{"Idempotency-Key": idempotencyKey}
	}
	return c.doRequestEx(ctx, http.MethodPost, "/api/sessions/"+id+"/input", bytes.NewReader(payload), "application/json", hdr, false, nil)
}

func (c *Client) SessionOutput(ctx context.Context, id string, lines, messages int, source string) (SessionOutput, error) {
	if !sessionIDPattern.MatchString(id) {
		return SessionOutput{}, errors.New("invalid session ID")
	}
	q := url.Values{}
	if lines > 0 {
		q.Set("lines", strconv.Itoa(lines))
	}
	if messages > 0 {
		q.Set("messages", strconv.Itoa(messages))
	}
	if source != "" {
		q.Set("source", source)
	}
	path := "/api/sessions/" + id + "/output"
	if enc := q.Encode(); enc != "" {
		path += "?" + enc
	}
	var out SessionOutput
	err := c.doRequestEx(ctx, http.MethodGet, path, nil, "", nil, false, &out)
	if err != nil {
		var apiErr *APIError
		if errors.As(err, &apiErr) && apiErr.StatusCode == http.StatusNotFound {
			// Graceful fallback for older srv web servers without /output.
			rows, listErr := c.ListSessions(ctx, true)
			if listErr == nil {
				for _, row := range rows {
					if row.ID == id {
						return SessionOutput{
							ID:        row.ID,
							Name:      row.Name,
							Agent:     row.Agent,
							Dir:       row.Dir,
							Source:    "legacy_preview",
							Exited:    row.Exited,
							Waiting:   row.Waiting,
							Updated:   row.Updated,
							LineCount: len(row.Preview),
							Lines:     row.Preview,
						}, nil
					}
				}
			}
		}
		return SessionOutput{}, err
	}
	return out, nil
}

func (c *Client) AskSession(ctx context.Context, id string, req AskRequest, hop int) (AskResponse, error) {
	if !sessionIDPattern.MatchString(id) {
		return AskResponse{}, errors.New("invalid session ID")
	}
	if hop > req.Hop {
		req.Hop = hop
	}
	payload, err := json.Marshal(req)
	if err != nil {
		return AskResponse{}, err
	}
	hdr := map[string]string{
		"X-Srv-Hop": strconv.Itoa(max(0, req.Hop)),
	}
	if req.IdempotencyKey != "" {
		hdr["Idempotency-Key"] = req.IdempotencyKey
	}
	var out AskResponse
	err = c.doRequestEx(ctx, http.MethodPost, "/api/sessions/"+id+"/ask", bytes.NewReader(payload), "application/json", hdr, true, &out)
	if err != nil {
		var apiErr *APIError
		if errors.As(err, &apiErr) && apiErr.StatusCode == http.StatusNotFound {
			// Graceful fallback for older srv web servers without /ask: deliver prompt via /input.
			if sendErr := c.SendInput(ctx, id, "prompt", req.Prompt, req.IdempotencyKey); sendErr != nil {
				return AskResponse{}, sendErr
			}
			return AskResponse{
				ID:     id,
				Status: "sent",
				Source: "legacy_input",
				Busy:   true,
				Hop:    req.Hop + 1,
				Reply:  "Prompt delivered via legacy /input endpoint (upgrade remote srv web for full dual-plane wait & transcript reading).",
			}, nil
		}
		return AskResponse{}, err
	}
	return out, nil
}

func (c *Client) ListFiles(ctx context.Context, dirPath string, showHidden bool) (FileListing, error) {
	q := url.Values{}
	if dirPath != "" {
		q.Set("path", dirPath)
	}
	if showHidden {
		q.Set("hidden", "1")
	}
	path := "/api/files"
	if enc := q.Encode(); enc != "" {
		path += "?" + enc
	}
	var out FileListing
	err := c.doJSON(ctx, http.MethodGet, path, nil, &out)
	return out, err
}

func (c *Client) ReadFile(ctx context.Context, filePath string) (FilePreview, error) {
	if strings.TrimSpace(filePath) == "" {
		return FilePreview{}, errors.New("file path is required")
	}
	path := "/api/files/preview?path=" + url.QueryEscape(filePath)
	var out FilePreview
	err := c.doJSON(ctx, http.MethodGet, path, nil, &out)
	return out, err
}

func (c *Client) WriteFile(ctx context.Context, filePath, content string, expectedModTime int64) (FileWriteResult, error) {
	if strings.TrimSpace(filePath) == "" {
		return FileWriteResult{}, errors.New("file path is required")
	}
	path := "/api/files/write?path=" + url.QueryEscape(filePath)
	var out FileWriteResult
	err := c.doJSON(ctx, http.MethodPost, path, struct {
		Content         string `json:"content"`
		ExpectedModTime int64  `json:"expected_mod_time,omitempty"`
	}{
		Content:         content,
		ExpectedModTime: expectedModTime,
	}, &out)
	return out, err
}
