package vt

import (
	"image/color"
	"io"

	uv "github.com/charmbracelet/ultraviolet"
	"github.com/charmbracelet/ultraviolet/screen"
	"github.com/charmbracelet/x/ansi"
	"github.com/charmbracelet/x/ansi/parser"
)

// Logger represents a logger interface.
type Logger interface {
	Printf(format string, v ...any)
}

// Emulator represents a virtual terminal emulator.
type Emulator struct {
	handlers

	// The terminal's indexed 256 colors.
	colors [256]color.Color

	// Both main and alt screens and a pointer to the currently active screen.
	scrs [2]Screen
	scr  *Screen

	// Character sets
	charsets [4]CharSet

	// log is the logger to use.
	logger Logger

	// terminal default colors.
	defaultFg, defaultBg, defaultCur color.Color
	fgColor, bgColor, curColor       color.Color

	// Terminal modes.
	modes ansi.Modes

	// The last written character.
	lastChar rune // either ansi.Rune or ansi.Grapheme
	// The bytes of a grapheme cluster still being composed. Bytes rather than
	// runes, so the segmenter can read the buffer without a conversion on
	// every character.
	grapheme []byte

	// The ANSI parser to use.
	parser *ansi.Parser
	cb     Callbacks

	// The terminal's icon name and title.
	iconName, title string
	// The current reported working directory. This is not validated.
	cwd string

	// tabstop is the list of tab stops.
	tabstops *uv.TabStops

	// I/O pipes.
	pr *io.PipeReader
	pw *io.PipeWriter

	// The GL and GR character set identifiers.
	gl, gr  int
	gsingle int // temporarily select GL or GR

	// Indicates if the terminal is closed.
	closed bool

	// atPhantom indicates if the cursor is out of bounds.
	// When true, and a character is written, the cursor is moved to the next line.
	atPhantom bool

	// Reusable scratch slice of (start, end) line offsets for multi-line ASCII batch writes.
	batchSpans [][2]int
}

var _ Terminal = (*Emulator)(nil)

// NewEmulator creates a new virtual terminal emulator.
func NewEmulator(w, h int) *Emulator {
	t := new(Emulator)
	t.scrs[0] = *NewScreen(w, h)
	t.scrs[1] = *NewScreen(w, h)
	t.scr = &t.scrs[0]
	t.scrs[0].cb = &t.cb
	t.scrs[1].cb = &t.cb
	t.parser = ansi.NewParser()
	t.parser.SetParamsSize(parser.MaxParamsSize)
	t.parser.SetDataSize(1024 * 1024 * 4) // 4 MiB OSC 52 buffer
	t.parser.SetHandler(ansi.Handler{
		Print:     t.handlePrint,
		Execute:   t.handleControl,
		HandleCsi: t.handleCsi,
		HandleEsc: t.handleEsc,
		HandleDcs: t.handleDcs,
		HandleOsc: t.handleOsc,
		HandleApc: t.handleApc,
		HandlePm:  t.handlePm,
		HandleSos: t.handleSos,
	})
	t.pr, t.pw = io.Pipe()
	t.resetModes()
	t.tabstops = uv.DefaultTabStops(w)
	t.registerDefaultHandlers()

	// Default colors
	t.defaultFg = color.White
	t.defaultBg = color.Black
	t.defaultCur = color.White

	return t
}

// SetLogger sets the terminal's logger.
func (e *Emulator) SetLogger(l Logger) {
	e.logger = l
}

// SetCallbacks sets the terminal's callbacks.
func (e *Emulator) SetCallbacks(cb Callbacks) {
	e.cb = cb
	e.scrs[0].cb = &e.cb
	e.scrs[1].cb = &e.cb
}

// Touched returns the touched lines in the current screen buffer.
func (e *Emulator) Touched() []*uv.LineData {
	return e.scr.Touched()
}

// String returns a string representation of the underlying screen buffer.
func (e *Emulator) String() string {
	s := e.scr.buf.String()
	return uv.TrimSpace(s)
}

// Render renders a snapshot of the terminal screen as a string with styles and
// links encoded as ANSI escape codes.
func (e *Emulator) Render() string {
	return e.scr.buf.Render()
}

var _ uv.Screen = (*Emulator)(nil)

// Bounds returns the bounds of the terminal.
func (e *Emulator) Bounds() uv.Rectangle {
	return e.scr.Bounds()
}

// CellAt returns the current focused screen cell at the given x, y position.
// It returns nil if the cell is out of bounds.
func (e *Emulator) CellAt(x, y int) *uv.Cell {
	return e.scr.CellAt(x, y)
}

// SetCell sets the current focused screen cell at the given x, y position.
func (e *Emulator) SetCell(x, y int, c *uv.Cell) {
	e.scr.SetCell(x, y, c)
}

// WidthMethod returns the width method used by the terminal.
func (e *Emulator) WidthMethod() uv.WidthMethod {
	if e.isModeSet(ansi.ModeUnicodeCore) {
		return ansi.GraphemeWidth
	}
	return ansi.WcWidth
}

// Draw implements the [uv.Drawable] interface.
//
// It paints the entire visible screen, not just the lines that changed
// since the last write: most hosts (including Bubble Tea) rebuild the frame
// every render pass and diff it themselves, so an incremental paint here
// would make content vanish between writes.
func (e *Emulator) Draw(scr uv.Screen, area uv.Rectangle) {
	bg := uv.EmptyCell
	bg.Style.Bg = e.BackgroundColor()
	screen.FillArea(scr, &bg, area)
	for y := 0; y < e.Height(); y++ {
		for x := 0; x < e.Width(); {
			w := 1
			cell := e.CellAt(x, y)
			if cell != nil {
				cell = cell.Clone()
				if cell.Width > 1 {
					w = cell.Width
				}
				if cell.Style.Bg == nil && e.bgColor != nil {
					cell.Style.Bg = e.bgColor
				}
				if cell.Style.Fg == nil && e.fgColor != nil {
					cell.Style.Fg = e.fgColor
				}
				scr.SetCell(x+area.Min.X, y+area.Min.Y, cell)
			}
			x += w
		}
	}
}

// Height returns the height of the terminal.
func (e *Emulator) Height() int {
	return e.scr.Height()
}

// Width returns the width of the terminal.
func (e *Emulator) Width() int {
	return e.scr.Width()
}

// CursorPosition returns the terminal's cursor position.
func (e *Emulator) CursorPosition() uv.Position {
	x, y := e.scr.CursorPosition()
	return uv.Pos(x, y)
}

// CursorHidden reports whether the cursor is currently hidden. Full-screen
// TUIs hide the cursor constantly, and a host that renders the cursor on
// top of this emulator must respect that or it will show a phantom cursor.
func (e *Emulator) CursorHidden() bool {
	return e.scr.cur.Hidden
}

// CursorStyle returns the current cursor style and whether it is blinking.
func (e *Emulator) CursorStyle() (style CursorStyle, blink bool) {
	return e.scr.cur.Style, !e.scr.cur.Steady
}

// Resize resizes the terminal.
func (e *Emulator) Resize(width int, height int) {
	x, y := e.scr.CursorPosition()
	if e.atPhantom {
		if x < width-1 {
			e.atPhantom = false
			x++
		}
	}

	if y < 0 {
		y = 0
	}
	if y >= height {
		y = height - 1
	}
	if x < 0 {
		x = 0
	}
	if x >= width {
		x = width - 1
	}

	e.scrs[0].Resize(width, height)
	e.scrs[1].Resize(width, height)
	e.tabstops = uv.DefaultTabStops(width)

	e.setCursor(x, y)

	if e.isModeSet(ansi.ModeInBandResize) {
		_, _ = io.WriteString(e.pw, ansi.InBandResize(e.Height(), e.Width(), 0, 0))
	}
}

// Read reads data from the terminal input buffer.
func (e *Emulator) Read(p []byte) (n int, err error) {
	if e.closed {
		return 0, io.EOF
	}

	return e.pr.Read(p) //nolint:wrapcheck
}

// Close closes the terminal.
func (e *Emulator) Close() error {
	if e.closed {
		return nil
	}

	e.closed = true
	return e.pw.CloseWithError(io.EOF) //nolint:wrapcheck
}

// Write writes data to the terminal output buffer.
func (e *Emulator) Write(p []byte) (n int, err error) {
	if e.closed {
		return 0, io.ErrClosedPipe
	}

	awm := e.isModeSet(ansi.ModeAutoWrap)
	lnm := e.isModeSet(ansi.ModeLineFeedNewLine)
	decom := e.isModeSet(ansi.DECOM)

	i := 0
	for i < len(p) {
		if e.parser.State() == parser.GroundState &&
			len(e.grapheme) == 0 &&
			e.gsingle == 0 &&
			e.charsets[e.gl] == nil &&
			e.cb.CursorPosition == nil {
			b := p[i]
			if e.scr.cur.X == 0 &&
				!e.atPhantom &&
				!decom &&
				e.scr.cur.Pen.Bg == nil &&
				e.scr.cur.Y == e.scr.buf.Height()-1 &&
				e.scr.buf.Height() >= 2 &&
				e.scr.buf.Width() >= 2 &&
				e.scr.scroll.Min.X == 0 &&
				e.scr.scroll.Max.X == e.scr.buf.Width() &&
				e.scr.scroll.Min.Y == 0 &&
				e.scr.scroll.Max.Y == e.scr.buf.Height() &&
				e.scr.buf.RowDirtyEnd(e.scr.cur.Y) == 0 {
				if consumed := e.tryWriteAsciiBatch(p[i:], lnm); consumed > 0 {
					i += consumed
					continue
				}
			}
			if b >= 0x20 && b < 0x7f && (i+1 == len(p) || p[i+1] < 0x80) {
				scr := e.scr
				w := scr.buf.Width()
				h := scr.buf.Height()
				if w > 0 && scr.cur.Y >= 0 && scr.cur.Y < h {
					if e.atPhantom && awm {
						e.index()
						scr.cur.X = 0
					}
					x, y := scr.cur.X, scr.cur.Y
					if y >= 0 && y < scr.buf.Height() && x >= 0 && x < w {
						line := scr.buf.Lines[y]
						pen := scr.cur.Pen
						link := scr.cur.Link
						plainPen := pen.IsZero() && link.IsZero()
						startX := x
						maxX := x
						for i < len(p) {
							ch := p[i]
							if ch < 0x20 || ch >= 0x7f {
								break
							}
							if i+1 < len(p) && p[i+1] >= 0x80 {
								break
							}
							if e.atPhantom {
								if !awm {
									x = w - 1
								} else {
									break
								}
							}
							prev := &line[x]
							if prev.Width != 1 {
								c := uv.Cell{Content: uv.AsciiStrings[ch], Width: 1, Style: pen, Link: link}
								line.Set(x, &c)
							} else if plainPen {
								if ch == ' ' {
									*prev = uv.EmptyCell
								} else {
									*prev = uv.Cell{Content: uv.AsciiStrings[ch], Width: 1}
								}
							} else {
								*prev = uv.Cell{Content: uv.AsciiStrings[ch], Width: 1, Style: pen, Link: link}
							}
							if x > maxX {
								maxX = x
							}
							e.lastChar = rune(ch)
							i++
							if awm && x >= w-1 {
								e.atPhantom = true
							} else if x < w-1 {
								x++
							}
						}
						scr.cur.X = x
						scr.buf.MarkDirtyEnd(y, maxX+1)
						scr.buf.TouchLine(startX, y, maxX-startX+1)
						continue
					}
				}
			} else if b == '\r' {
				if !decom && e.scr.scroll.Min.X == 0 {
					e.scr.cur.X = 0
					e.atPhantom = false
				} else {
					e.carriageReturn()
				}
				i++
				continue
			} else if b == '\n' {
				scr := e.scr
				if !decom &&
					scr.scroll.Min.X == 0 &&
					scr.scroll.Max.X == scr.buf.Width() &&
					scr.scroll.Min.Y == 0 &&
					scr.scroll.Max.Y == scr.buf.Height() {
					if scr.cur.Y >= scr.scroll.Max.Y-1 {
						if scr.scrollback != nil {
							scr.scrollback.PushN(scr.buf, 0, 1)
						}
						scr.buf.DeleteLineArea(0, 1, scr.blankCell(), scr.scroll)
					} else {
						scr.cur.Y++
					}
					if lnm {
						scr.cur.X = 0
					}
					e.atPhantom = false
				} else {
					e.linefeed()
				}
				i++
				continue
			}
		}

		e.parser.Advance(p[i])
		if len(e.grapheme) > 0 && i == len(p)-1 {
			e.flushGrapheme()
		}
		if e.parser.State() == parser.GroundState {
			awm = e.isModeSet(ansi.ModeAutoWrap)
			lnm = e.isModeSet(ansi.ModeLineFeedNewLine)
			decom = e.isModeSet(ansi.DECOM)
		}
		i++
	}
	return len(p), nil
}

// tryWriteAsciiBatch processes 2+ complete printable-ASCII lines at the bottom of a full-screen scroll
// region in a single bulk pass, writing scrolled-past lines straight into Scrollback and the surviving
// bottom (H-1) lines directly into Screen without intermediate per-line copy/clear/shift cycles.
func (e *Emulator) tryWriteAsciiBatch(p []byte, lnm bool) int {
	scr := e.scr
	w := scr.buf.Width()
	h := scr.buf.Height()
	spans := e.batchSpans[:0]
	pos := 0
	consumed := 0
	var lastNonEmptyChar rune

	for pos < len(p) {
		lineStart := pos
		for pos < len(p) {
			ch := p[pos]
			if ch < 0x20 || ch >= 0x7f {
				break
			}
			pos++
		}
		lineLen := pos - lineStart
		if lineLen >= w || pos >= len(p) {
			break
		}
		nextPos := 0
		if p[pos] == '\r' && pos+1 < len(p) && p[pos+1] == '\n' {
			nextPos = pos + 2
		} else if lnm && p[pos] == '\n' {
			nextPos = pos + 1
		} else {
			break
		}
		if lineLen > 0 {
			lastNonEmptyChar = rune(p[pos-1])
		}
		spans = append(spans, [2]int{lineStart, pos})
		consumed = nextPos
		pos = nextPos
	}
	e.batchSpans = spans
	m := len(spans)
	if m < 2 {
		return 0
	}

	if lastNonEmptyChar != 0 {
		e.lastChar = lastNonEmptyChar
	}
	pen := scr.cur.Pen
	link := scr.cur.Link
	plainPen := pen.IsZero() && link.IsZero()
	keepScreen := h - 1

	writeScreenRow := func(rowIdx int, raw []byte) {
		dst := scr.buf.Lines[rowIdx]
		oldDirty := scr.buf.RowDirtyEnd(rowIdx)
		n := len(raw)
		if plainPen {
			for x := 0; x < n; x++ {
				ch := raw[x]
				if ch == ' ' {
					dst[x] = uv.EmptyCell
				} else {
					dst[x] = uv.Cell{Content: uv.AsciiStrings[ch], Width: 1}
				}
			}
		} else {
			for x := 0; x < n; x++ {
				dst[x] = uv.Cell{Content: uv.AsciiStrings[raw[x]], Width: 1, Style: pen, Link: link}
			}
		}
		for x := n; x < oldDirty; x++ {
			dst[x] = uv.EmptyCell
		}
		if len(scr.buf.DirtyCols) == len(scr.buf.Lines) {
			scr.buf.DirtyCols[rowIdx] = n
		} else {
			scr.buf.MarkDirtyEnd(rowIdx, n)
		}
	}

	if m < keepScreen {
		if scr.scrollback != nil {
			scr.scrollback.PushN(scr.buf, 0, m)
		}
		scr.buf.DeleteLineArea(0, m, nil, scr.scroll)
		baseRow := keepScreen - m
		for k := 0; k < m; k++ {
			sp := spans[k]
			writeScreenRow(baseRow+k, p[sp[0]:sp[1]])
		}
	} else {
		batchToSB := m - keepScreen
		if sb := scr.scrollback; sb != nil && sb.MaxLines() > 0 {
			sbMax := sb.MaxLines()
			startK := 0
			if batchToSB >= sbMax {
				sb.SkipPushed(uint64(keepScreen + (batchToSB - sbMax)))
				startK = batchToSB - sbMax
			} else {
				needOld := min(keepScreen, sbMax-batchToSB)
				skipOld := keepScreen - needOld
				if skipOld > 0 {
					sb.SkipPushed(uint64(skipOld))
				}
				if needOld > 0 {
					sb.PushN(scr.buf, skipOld, needOld)
				}
			}
			if startK < batchToSB {
				if plainPen {
					// Single string conversion for the entire scrolled-off slice -> 0 per-line allocs!
					baseOff := spans[startK][0]
					endOff := spans[batchToSB-1][1]
					chunkStr := string(p[baseOff:endOff])
					for k := startK; k < batchToSB; k++ {
						sp := spans[k]
						sb.PushPlainAsciiString(chunkStr[sp[0]-baseOff : sp[1]-baseOff])
					}
				} else {
					for k := startK; k < batchToSB; k++ {
						sp := spans[k]
						sb.PushStyledAsciiBytes(p[sp[0]:sp[1]], pen, link)
					}
				}
			}
		}
		for r := 0; r < keepScreen; r++ {
			sp := spans[batchToSB+r]
			writeScreenRow(r, p[sp[0]:sp[1]])
		}
		for r := 0; r < h; r++ {
			scr.buf.TouchLine(0, r, w)
		}
	}
	return consumed
}

// WriteString writes a string to the terminal output buffer.
func (e *Emulator) WriteString(s string) (n int, err error) {
	return e.Write([]byte(s))
}

// InputPipe returns the terminal's input pipe.
// This can be used to send input to the terminal.
func (e *Emulator) InputPipe() io.Writer {
	return e.pw
}

// Paste pastes text into the terminal.
// If bracketed paste mode is enabled, the text is bracketed with the
// appropriate escape sequences.
func (e *Emulator) Paste(text string) {
	if e.isModeSet(ansi.ModeBracketedPaste) {
		_, _ = io.WriteString(e.pw, ansi.BracketedPasteStart)
		defer io.WriteString(e.pw, ansi.BracketedPasteEnd) //nolint:errcheck
	}

	_, _ = io.WriteString(e.pw, text)
}

// SendText sends arbitrary text to the terminal.
func (e *Emulator) SendText(text string) {
	_, _ = io.WriteString(e.pw, text)
}

// SendKeys sends multiple keys to the terminal.
func (e *Emulator) SendKeys(keys ...uv.KeyEvent) {
	for _, k := range keys {
		e.SendKey(k)
	}
}

// ForegroundColor returns the terminal's foreground color. This returns nil if
// the foreground color is not set which means the outer terminal color is
// used.
func (e *Emulator) ForegroundColor() color.Color {
	if e.fgColor == nil {
		return e.defaultFg
	}
	return e.fgColor
}

// SetForegroundColor sets the terminal's foreground color.
func (e *Emulator) SetForegroundColor(c color.Color) {
	if c == nil {
		c = e.defaultFg
	}
	e.fgColor = c
	if e.cb.ForegroundColor != nil {
		e.cb.ForegroundColor(c)
	}
}

// SetDefaultForegroundColor sets the terminal's default foreground color.
func (e *Emulator) SetDefaultForegroundColor(c color.Color) {
	if c == nil {
		c = color.White
	}
	e.defaultFg = c
}

// BackgroundColor returns the terminal's background color. This returns nil if
// the background color is not set which means the outer terminal color is
// used.
func (e *Emulator) BackgroundColor() color.Color {
	if e.bgColor == nil {
		return e.defaultBg
	}
	return e.bgColor
}

// SetBackgroundColor sets the terminal's background color.
func (e *Emulator) SetBackgroundColor(c color.Color) {
	if c == nil {
		c = e.defaultBg
	}
	e.bgColor = c
	if e.cb.BackgroundColor != nil {
		e.cb.BackgroundColor(c)
	}
}

// SetDefaultBackgroundColor sets the terminal's default background color.
func (e *Emulator) SetDefaultBackgroundColor(c color.Color) {
	if c == nil {
		c = color.Black
	}
	e.defaultBg = c
}

// CursorColor returns the terminal's cursor color. This returns nil if the
// cursor color is not set which means the outer terminal color is used.
func (e *Emulator) CursorColor() color.Color {
	if e.curColor == nil {
		return e.defaultCur
	}
	return e.curColor
}

// SetCursorColor sets the terminal's cursor color.
func (e *Emulator) SetCursorColor(c color.Color) {
	if c == nil {
		c = e.defaultCur
	}
	e.curColor = c
	if e.cb.CursorColor != nil {
		e.cb.CursorColor(c)
	}
}

// SetDefaultCursorColor sets the terminal's default cursor color.
func (e *Emulator) SetDefaultCursorColor(c color.Color) {
	if c == nil {
		c = color.White
	}
	e.defaultCur = c
}

// IndexedColor returns a terminal's indexed color. An indexed color is a color
// between 0 and 255.
func (e *Emulator) IndexedColor(i int) color.Color {
	if i < 0 || i > 255 {
		return nil
	}

	c := e.colors[i]
	if c == nil {
		// Return the default color.
		return ansi.IndexedColor(i)
	}

	return c
}

// SetIndexedColor sets a terminal's indexed color.
// The index must be between 0 and 255.
func (e *Emulator) SetIndexedColor(i int, c color.Color) {
	if i < 0 || i > 255 {
		return
	}

	e.colors[i] = c
}

// resetTabStops resets the terminal tab stops to the default set.
func (e *Emulator) resetTabStops() {
	e.tabstops = uv.DefaultTabStops(e.Width())
}

func (e *Emulator) logf(format string, v ...any) {
	if e.logger != nil {
		e.logger.Printf(format, v...)
	}
}

// Scrollback returns the scrollback buffer for the main screen.
// Returns nil if the terminal is in alternate screen mode, as the alternate
// screen typically doesn't use scrollback.
func (e *Emulator) Scrollback() *Scrollback {
	// Return main screen's scrollback only
	return e.scrs[0].Scrollback()
}

// ScrollbackLen returns the number of lines in the scrollback buffer.
func (e *Emulator) ScrollbackLen() int {
	sb := e.Scrollback()
	if sb == nil {
		return 0
	}
	return sb.Len()
}

// ScrollbackCellAt returns the cell at the given position in the scrollback buffer.
// x is the column, y is the line index (0 = oldest line in scrollback).
// Returns nil if position is out of bounds.
func (e *Emulator) ScrollbackCellAt(x, y int) *uv.Cell {
	sb := e.Scrollback()
	if sb == nil {
		return nil
	}
	return sb.CellAt(x, y)
}

// SetScrollbackSize sets the maximum number of lines in the scrollback buffer.
func (e *Emulator) SetScrollbackSize(maxLines int) {
	e.scrs[0].SetScrollbackSize(maxLines)
}

// ClearScrollback clears the scrollback buffer.
func (e *Emulator) ClearScrollback() {
	sb := e.Scrollback()
	if sb != nil {
		sb.Clear()
	}
}

// IsAltScreen returns whether the terminal is in alternate screen mode.
func (e *Emulator) IsAltScreen() bool {
	return e.scr == &e.scrs[1]
}
