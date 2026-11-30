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
	ID      string   `json:"id"`
	Name    string   `json:"name,omitempty"`
	Host    string   `json:"host"`
	Dir     string   `json:"dir"`
	Agent   string   `json:"agent"`
	Worker  string   `json:"worker,omitempty"`
	Started int64    `json:"started"`
	Updated int64    `json:"updated"`
	Exited  bool     `json:"exited"`
	Preview []string `json:"preview"`
	Waiting bool     `json:"waiting"`
	Shared  bool     `json:"shared"`
}
