package terminal

import (
	"strings"

	"github.com/charmbracelet/x/ansi"
)

// FrameView fixes the terminal row count and keeps an empty last row from
// becoming a trailing line feed. Styled text is clipped in terminal cells.
func FrameView(lines []string, width, height int) string {
	if width < 1 || height < 1 {
		return ""
	}
	rows := make([]string, height)
	copy(rows, lines)
	for i, line := range rows {
		if line == "" {
			rows[i] = " "
		} else {
			rows[i] = ansi.Truncate(line, width, "")
			if rows[i] == "" {
				rows[i] = " "
			}
		}
	}
	return strings.Join(rows, "\n")
}
