package vt

import (
	"slices"

	uv "github.com/charmbracelet/ultraviolet"
)

// DefaultScrollbackSize is the default maximum number of lines in the scrollback buffer.
const DefaultScrollbackSize = 10000

// Scrollback represents an O(1) circular ring scrollback buffer with lazy plain-ASCII
// cell materialization and backing-slice reuse.
type Scrollback struct {
	ring             []uv.Line
	raw              []string
	isRaw            []bool
	head             int
	count            int
	maxLines         int
	totalPushed      uint64
	pushedSinceClear uint64
	linearScratch    []uv.Line
}

// NewScrollback creates a new scrollback buffer with the given maximum number of lines.
func NewScrollback(maxLines int) *Scrollback {
	if maxLines <= 0 {
		maxLines = DefaultScrollbackSize
	}
	initCap := min(maxLines, 256)
	return &Scrollback{
		ring:     make([]uv.Line, 0, initCap),
		raw:      make([]string, 0, initCap),
		isRaw:    make([]bool, 0, initCap),
		maxLines: maxLines,
	}
}

func isBlankScrollbackCell(c *uv.Cell) bool {
	if c.Width == 0 && c.Content == "" && c.Style.IsZero() && c.Link.IsZero() {
		return true
	}
	return c.Width == 1 && c.Content == " " && c.Style.IsZero() && c.Link.IsZero()
}

func (s *Scrollback) linearizeForGrow() {
	if s.head == 0 {
		return
	}
	newCap := min(s.maxLines, max(s.count*2, 64))
	ordRing := make([]uv.Line, s.count, newCap)
	ordRaw := make([]string, s.count, newCap)
	ordFlag := make([]bool, s.count, newCap)
	first := len(s.ring) - s.head
	if first >= s.count {
		copy(ordRing, s.ring[s.head:s.head+s.count])
		copy(ordRaw, s.raw[s.head:s.head+s.count])
		copy(ordFlag, s.isRaw[s.head:s.head+s.count])
	} else {
		copy(ordRing, s.ring[s.head:])
		copy(ordRing[first:], s.ring[:s.count-first])
		copy(ordRaw, s.raw[s.head:])
		copy(ordRaw[first:], s.raw[:s.count-first])
		copy(ordFlag, s.isRaw[s.head:])
		copy(ordFlag[first:], s.isRaw[:s.count-first])
	}
	s.ring = ordRing
	s.raw = ordRaw
	s.isRaw = ordFlag
	s.head = 0
}

func (s *Scrollback) materializeSlot(idx int) uv.Line {
	if !s.isRaw[idx] {
		return s.ring[idx]
	}
	str := s.raw[idx]
	n := len(str)
	old := s.ring[idx]
	var dst uv.Line
	if cap(old) >= n {
		dst = old[:n]
	} else {
		dst = make(uv.Line, n)
	}
	for i := 0; i < n; i++ {
		ch := str[i]
		if ch == ' ' {
			dst[i] = uv.EmptyCell
		} else {
			dst[i] = uv.Cell{Content: uv.AsciiStrings[ch], Width: 1}
		}
	}
	s.ring[idx] = dst
	s.raw[idx] = ""
	s.isRaw[idx] = false
	return dst
}

// Push adds a line to the scrollback buffer.
func (s *Scrollback) Push(line uv.Line) {
	s.PushBounded(line, len(line))
}

// PushBounded trims starting at dirtyLimit (sound upper bound on non-blank cells).
func (s *Scrollback) PushBounded(line uv.Line, dirtyLimit int) {
	if s == nil || s.maxLines <= 0 {
		return
	}
	if dirtyLimit > len(line) {
		dirtyLimit = len(line)
	}
	lastNonEmpty := -1
	for i := dirtyLimit - 1; i >= 0; i-- {
		if !isBlankScrollbackCell(&line[i]) {
			lastNonEmpty = i
			break
		}
	}
	n := lastNonEmpty + 1
	src := line[:n]

	s.totalPushed++
	s.pushedSinceClear++

	storeLine := func(idx int) {
		var dst uv.Line
		if old := s.ring[idx]; cap(old) >= n {
			dst = old[:n]
			copy(dst, src)
		} else {
			dst = slices.Clone(src)
		}
		s.ring[idx] = dst
		s.raw[idx] = ""
		s.isRaw[idx] = false
	}

	if s.count < s.maxLines {
		slot := s.head + s.count
		if slot < len(s.ring) {
			storeLine(slot)
			s.count++
			return
		}
		if s.head > 0 && len(s.ring) >= s.maxLines {
			storeLine(slot - len(s.ring))
			s.count++
			return
		}
		s.linearizeForGrow()
		s.ring = append(s.ring, slices.Clone(src))
		s.raw = append(s.raw, "")
		s.isRaw = append(s.isRaw, false)
		s.count++
		return
	}

	storeLine(s.head)
	s.head++
	if s.head >= len(s.ring) {
		s.head = 0
	}
}

// PushPlainAsciiString records an unstyled printable-ASCII line in O(1) without materializing []uv.Cell until read.
func (s *Scrollback) PushPlainAsciiString(str string) {
	if s == nil || s.maxLines <= 0 {
		return
	}
	end := len(str)
	for end > 0 && str[end-1] == ' ' {
		end--
	}
	str = str[:end]

	s.totalPushed++
	s.pushedSinceClear++

	if s.count < s.maxLines {
		slot := s.head + s.count
		if slot < len(s.ring) {
			s.raw[slot] = str
			s.isRaw[slot] = true
			s.count++
			return
		}
		if s.head > 0 && len(s.ring) >= s.maxLines {
			idx := slot - len(s.ring)
			s.raw[idx] = str
			s.isRaw[idx] = true
			s.count++
			return
		}
		s.linearizeForGrow()
		s.ring = append(s.ring, nil)
		s.raw = append(s.raw, str)
		s.isRaw = append(s.isRaw, true)
		s.count++
		return
	}

	s.raw[s.head] = str
	s.isRaw[s.head] = true
	s.head++
	if s.head >= len(s.ring) {
		s.head = 0
	}
}

// PushStyledAsciiBytes materializes a styled printable-ASCII line directly into a scrollback ring slot.
func (s *Scrollback) PushStyledAsciiBytes(raw []byte, pen uv.Style, link uv.Link) {
	if s == nil || s.maxLines <= 0 {
		return
	}
	end := len(raw)
	s.totalPushed++
	s.pushedSinceClear++

	writeStyled := func(old uv.Line) uv.Line {
		var dst uv.Line
		if cap(old) >= end {
			dst = old[:end]
		} else {
			dst = make(uv.Line, end)
		}
		for i := 0; i < end; i++ {
			dst[i] = uv.Cell{Content: uv.AsciiStrings[raw[i]], Width: 1, Style: pen, Link: link}
		}
		return dst
	}

	if s.count < s.maxLines {
		slot := s.head + s.count
		if slot < len(s.ring) {
			s.ring[slot] = writeStyled(s.ring[slot])
			s.raw[slot] = ""
			s.isRaw[slot] = false
			s.count++
			return
		}
		if s.head > 0 && len(s.ring) >= s.maxLines {
			idx := slot - len(s.ring)
			s.ring[idx] = writeStyled(s.ring[idx])
			s.raw[idx] = ""
			s.isRaw[idx] = false
			s.count++
			return
		}
		s.linearizeForGrow()
		s.ring = append(s.ring, writeStyled(nil))
		s.raw = append(s.raw, "")
		s.isRaw = append(s.isRaw, false)
		s.count++
		return
	}

	s.ring[s.head] = writeStyled(s.ring[s.head])
	s.raw[s.head] = ""
	s.isRaw[s.head] = false
	s.head++
	if s.head >= len(s.ring) {
		s.head = 0
	}
}

// PushN adds n lines from the buffer starting at line y to the scrollback.
func (s *Scrollback) PushN(buf *uv.RenderBuffer, y, n int) {
	if s == nil || buf == nil || n <= 0 {
		return
	}
	limit := min(n, buf.Height()-y)
	for i := 0; i < limit; i++ {
		if line := buf.Line(y + i); line != nil {
			s.PushBounded(line, buf.RowDirtyEnd(y+i))
		}
	}
}

// SkipPushed advances monotonic push counters for lines immediately evicted by a larger burst.
func (s *Scrollback) SkipPushed(n uint64) {
	if s == nil || n == 0 {
		return
	}
	s.totalPushed += n
	s.pushedSinceClear += n
}

// DrainRendered emits each buffered line's ANSI-rendered string in chronological order and clears the buffer,
// avoiding []uv.Cell materialization entirely for unstyled ASCII lines.
func (s *Scrollback) DrainRendered(fn func(string)) {
	if s == nil || s.count == 0 {
		return
	}
	for i := 0; i < s.count; i++ {
		idx := s.head + i
		if idx >= len(s.ring) {
			idx -= len(s.ring)
		}
		if s.isRaw[idx] {
			fn(s.raw[idx])
			s.raw[idx] = ""
			s.isRaw[idx] = false
		} else {
			fn(s.ring[idx].Render())
		}
	}
	s.head = 0
	s.count = 0
	s.pushedSinceClear = 0
}

// TotalPushed returns the monotonic count of lines pushed into scrollback over its lifetime.
func (s *Scrollback) TotalPushed() uint64 {
	if s == nil {
		return 0
	}
	return s.totalPushed
}

// PushedSinceClear returns lines pushed since creation or the last Clear() call.
func (s *Scrollback) PushedSinceClear() uint64 {
	if s == nil {
		return 0
	}
	return s.pushedSinceClear
}

// Len returns the number of lines in the scrollback buffer.
func (s *Scrollback) Len() int {
	if s == nil {
		return 0
	}
	return s.count
}

// MaxLines returns the maximum number of lines the scrollback buffer can hold.
func (s *Scrollback) MaxLines() int {
	if s == nil {
		return 0
	}
	return s.maxLines
}

// SetMaxLines sets the maximum number of lines in the scrollback buffer.
func (s *Scrollback) SetMaxLines(maxLines int) {
	if s == nil || maxLines <= 0 || maxLines == s.maxLines {
		return
	}
	if s.count > maxLines {
		drop := s.count - maxLines
		s.head += drop
		if len(s.ring) > 0 && s.head >= len(s.ring) {
			s.head %= len(s.ring)
		}
		s.count = maxLines
	}
	if s.head > 0 || len(s.ring) > maxLines {
		newCap := min(maxLines, max(s.count, 64))
		ordRing := make([]uv.Line, s.count, newCap)
		ordRaw := make([]string, s.count, newCap)
		ordFlag := make([]bool, s.count, newCap)
		for i := 0; i < s.count; i++ {
			idx := s.head + i
			if idx >= len(s.ring) {
				idx -= len(s.ring)
			}
			ordRing[i] = s.ring[idx]
			ordRaw[i] = s.raw[idx]
			ordFlag[i] = s.isRaw[idx]
		}
		s.ring = ordRing
		s.raw = ordRaw
		s.isRaw = ordFlag
		s.head = 0
	}
	s.maxLines = maxLines
}

// Line returns the line at the given index (0 = oldest, Len()-1 = newest).
func (s *Scrollback) Line(index int) uv.Line {
	if s == nil || index < 0 || index >= s.count || len(s.ring) == 0 {
		return nil
	}
	idx := s.head + index
	if idx >= len(s.ring) {
		idx -= len(s.ring)
	}
	return s.materializeSlot(idx)
}

// Lines returns all lines in chronological order (0 = oldest).
func (s *Scrollback) Lines() []uv.Line {
	if s == nil || s.count == 0 {
		return nil
	}
	for i := 0; i < s.count; i++ {
		idx := s.head + i
		if idx >= len(s.ring) {
			idx -= len(s.ring)
		}
		if s.isRaw[idx] {
			s.materializeSlot(idx)
		}
	}
	if s.head == 0 && s.count <= len(s.ring) {
		return s.ring[:s.count]
	}
	if cap(s.linearScratch) < s.count {
		s.linearScratch = make([]uv.Line, s.count)
	} else {
		s.linearScratch = s.linearScratch[:s.count]
	}
	first := len(s.ring) - s.head
	if first >= s.count {
		copy(s.linearScratch, s.ring[s.head:s.head+s.count])
	} else {
		copy(s.linearScratch, s.ring[s.head:])
		copy(s.linearScratch[first:], s.ring[:s.count-first])
	}
	return s.linearScratch
}

// Clear removes all active lines while retaining backing slices in s.ring for zero-alloc reuse.
func (s *Scrollback) Clear() {
	if s == nil {
		return
	}
	for i := 0; i < s.count; i++ {
		idx := s.head + i
		if idx >= len(s.ring) {
			idx -= len(s.ring)
		}
		s.raw[idx] = ""
		s.isRaw[idx] = false
	}
	s.head = 0
	s.count = 0
	s.pushedSinceClear = 0
}

// CellAt returns the cell at (x, y) in scrollback (0 = oldest).
func (s *Scrollback) CellAt(x, y int) *uv.Cell {
	line := s.Line(y)
	if line == nil || x < 0 || x >= len(line) {
		return nil
	}
	return &line[x]
}
