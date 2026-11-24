package theme

import "github.com/charmbracelet/lipgloss"

type Palette struct{ Text, Muted, Line, Accent, Secondary, Good, Warn, Danger, Surface, Dim string }

var All = map[string]Palette{
	"auto": {},
	"catppuccin-mocha": {
		Text:      "#cdd6f4",
		Muted:     "#9399b2",
		Line:      "#585b70",
		Accent:    "#cba6f7",
		Secondary: "#89b4fa",
		Good:      "#a6e3a1",
		Warn:      "#f9e2af",
		Danger:    "#f38ba8",
		Surface:   "#313244",
		Dim:       "#1e1e2e",
	},
	"tokyo-night": {
		Text:      "#c0caf5",
		Muted:     "#8995b7",
		Line:      "#485578",
		Accent:    "#7aa2f7",
		Secondary: "#bb9af7",
		Good:      "#9ece6a",
		Warn:      "#e0af68",
		Danger:    "#f7768e",
		Surface:   "#24283b",
		Dim:       "#1a1b26",
	},
	"rose-pine": {
		Text:      "#e0def4",
		Muted:     "#a39fb7",
		Line:      "#524f67",
		Accent:    "#ebbcba",
		Secondary: "#c4a7e7",
		Good:      "#9ccfd8",
		Warn:      "#f6c177",
		Danger:    "#eb6f92",
		Surface:   "#26233a",
		Dim:       "#191724",
	},
	"gruvbox": {
		Text:      "#ebdbb2",
		Muted:     "#bdae93",
		Line:      "#665c54",
		Accent:    "#fabd2f",
		Secondary: "#83a598",
		Good:      "#b8bb26",
		Warn:      "#fe8019",
		Danger:    "#fb4934",
		Surface:   "#3c3836",
		Dim:       "#282828",
	},
}

func terminalColor(s string) lipgloss.TerminalColor {
	if s == "" {
		return lipgloss.NoColor{}
	}
	return lipgloss.Color(s)
}

func Paint(s, color string) string {
	return lipgloss.NewStyle().Foreground(terminalColor(color)).Render(s)
}
func Bold(s, color string) string {
	return lipgloss.NewStyle().Foreground(terminalColor(color)).Bold(true).Render(s)
}
func Selected(s string, p Palette) string {
	style := lipgloss.NewStyle().Foreground(terminalColor(p.Text)).Background(terminalColor(p.Surface)).Bold(true)
	if p.Surface == "" {
		style = style.Underline(true)
	}
	return style.Render(s)
}

func Badge(label, fg, bg string) string {
	if bg == "" {
		return Paint("["+label+"]", fg)
	}
	return lipgloss.NewStyle().
		Foreground(terminalColor(fg)).
		Background(terminalColor(bg)).
		Bold(true).
		Padding(0, 1).
		Render(label)
}
