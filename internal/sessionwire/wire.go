package sessionwire

// Input messages are newline-delimited JSON on SSH stdin. SSH stdout carries
// terminal bytes only. Data is encoded as base64 to preserve arbitrary PTY input.
type Input struct {
	Type string `json:"type"`
	Data []byte `json:"data,omitempty"`
	Cols int    `json:"cols,omitempty"`
	Rows int    `json:"rows,omitempty"`
}

func Size(cols, rows int) Input {
	return Input{Type: "resize", Cols: max(20, min(240, cols)), Rows: max(6, min(240, rows))}
}

type Info struct {
	ID       string   `json:"id"`
	Name     string   `json:"name,omitempty"`
	Host     string   `json:"host"`
	Dir      string   `json:"dir"`
	Agent    string   `json:"agent"`
	Model    string   `json:"model,omitempty"`
	Effort   string   `json:"effort,omitempty"`
	Worker   string   `json:"worker,omitempty"`
	Started  int64    `json:"started"`
	Updated  int64    `json:"updated"`
	Exited   bool     `json:"exited"`
	Shell    bool     `json:"shell,omitempty"`
	Preview  []string `json:"preview"`
	Waiting  bool     `json:"waiting"`
	Shared   bool     `json:"shared"`
	State    string   `json:"state,omitempty"`
	CtxPct   *int     `json:"ctx_pct,omitempty"`
	LastLine string   `json:"last_line,omitempty"`
}

// CompactSession is the <100-byte structured state view returned by compact srv_sessions and srv_wait.
type CompactSession struct {
	ID       string `json:"id"`
	Host     string `json:"host,omitempty"`
	Name     string `json:"name,omitempty"`
	Agent    string `json:"agent"`
	Dir      string `json:"dir,omitempty"`
	Worker   string `json:"worker,omitempty"`
	State    string `json:"state"` // ready | working | waiting | exited
	Model    string `json:"model,omitempty"`
	Effort   string `json:"effort,omitempty"`
	CtxPct   *int   `json:"ctx_pct,omitempty"`
	LastLine string `json:"last_line,omitempty"`
	Active   bool   `json:"active_desktop_tab,omitempty"`
}
