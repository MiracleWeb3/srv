package agents

import "strings"

type Agent struct {
	ID         string   `json:"id"`
	Name       string   `json:"name"`
	Command    []string `json:"-"`
	NewlineSeq string   `json:"-" yaml:"newline_seq,omitempty"`
}

func Defaults() []Agent {
	var result []Agent
	for _, item := range [][3]string{
		{"claude", "Claude Code", "claude"}, {"opencode", "OpenCode", "opencode"}, {"jcode", "JCode", "jcode"}, {"agy", "Agy", "agy"},
		{"codex", "Codex", "codex"}, {"gemini", "Gemini", "gemini"}, {"cursor", "Cursor", "agent"}, {"aider", "Aider", "aider"},
		{"copilot", "Copilot", "copilot"}, {"cline", "Cline", "cline"}, {"kiro", "Kiro", "kiro"}, {"pi", "Pi", "pi"}, {"vibe", "Vibe", "vibe"}, {"junie", "Junie", "junie"},
	} {
		result = append(result, Agent{ID: item[0], Name: item[1], Command: []string{item[2]}, NewlineSeq: "\x1b\r"})
	}
	return result
}
func Lookup(name string) (Agent, bool) {
	for _, a := range Defaults() {
		if strings.EqualFold(a.ID, name) || strings.EqualFold(a.Name, name) {
			return a, true
		}
	}
	return Agent{}, false
}
