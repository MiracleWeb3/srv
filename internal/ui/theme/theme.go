package theme

import "github.com/charmbracelet/lipgloss"

type Palette struct{ Text, Muted, Line, Accent, Secondary, Good, Warn, Surface string }

var All = map[string]Palette{
	"catppuccin-mocha": {"#cdd6f4", "#9399b2", "#585b70", "#cba6f7", "#89b4fa", "#a6e3a1", "#f9e2af", "#313244"},
	"tokyo-night":      {"#c0caf5", "#8995b7", "#485578", "#7aa2f7", "#bb9af7", "#9ece6a", "#e0af68", "#24283b"},
	"rose-pine":        {"#e0def4", "#a39fb7", "#524f67", "#ebbcba", "#c4a7e7", "#9ccfd8", "#f6c177", "#26233a"},
	"gruvbox":          {"#ebdbb2", "#bdae93", "#665c54", "#fabd2f", "#83a598", "#b8bb26", "#fe8019", "#3c3836"},
}

func Paint(s, color string) string {
	return lipgloss.NewStyle().Foreground(lipgloss.Color(color)).Render(s)
}
func Bold(s, color string) string {
	return lipgloss.NewStyle().Foreground(lipgloss.Color(color)).Bold(true).Render(s)
}
func Selected(s string, p Palette) string {
	return lipgloss.NewStyle().Foreground(lipgloss.Color(p.Text)).Background(lipgloss.Color(p.Surface)).Bold(true).Render(s)
}
