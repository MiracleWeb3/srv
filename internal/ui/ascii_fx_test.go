package ui

import (
	"strings"
	"testing"
	"time"

	"github.com/charmbracelet/lipgloss"
	"github.com/charmbracelet/x/ansi"
	"github.com/muesli/termenv"
	"srv.local/launcher/internal/ui/theme"
)

func withTrueColor(t *testing.T) {
	t.Helper()
	prev := lipgloss.ColorProfile()
	lipgloss.SetColorProfile(termenv.TrueColor)
	t.Cleanup(func() { lipgloss.SetColorProfile(prev) })
}

func clearAnimEnv(t *testing.T) {
	t.Helper()
	t.Setenv("SRV_NO_ANIM", "")
	t.Setenv("NO_COLOR", "")
}

func TestThemePaletteAndBadgeFX(t *testing.T) {
	withTrueColor(t)

	for _, name := range []string{"catppuccin-mocha", "tokyo-night", "rose-pine", "gruvbox"} {
		p, ok := theme.All[name]
		if !ok {
			t.Fatalf("missing theme %q", name)
		}
		if p.Danger == "" {
			t.Errorf("theme %q missing Danger color", name)
		}
		if p.Dim == "" {
			t.Errorf("theme %q missing Dim color", name)
		}
	}
	if auto := theme.All["auto"]; auto != (theme.Palette{}) {
		t.Errorf("auto palette should be zero value, got %+v", auto)
	}

	p := theme.All["catppuccin-mocha"]
	pill := theme.Badge("LIVE", p.Text, p.Surface)
	if stripped := ansi.Strip(pill); stripped != " LIVE " {
		t.Errorf("Badge with bg stripped = %q, want %q", stripped, " LIVE ")
	}
	if !strings.Contains(pill, "\x1b[") {
		t.Errorf("Badge with bg should contain ANSI styling, got %q", pill)
	}

	fallback := theme.Badge("LIVE", p.Accent, "")
	if stripped := ansi.Strip(fallback); stripped != "[LIVE]" {
		t.Errorf("Badge without bg stripped = %q, want %q", stripped, "[LIVE]")
	}
}

func TestAnimDisabledFX(t *testing.T) {
	clearAnimEnv(t)
	if AnimDisabled() {
		t.Fatal("expected AnimDisabled() == false when env vars unset")
	}

	t.Setenv("SRV_NO_ANIM", "1")
	if !AnimDisabled() {
		t.Fatal("expected AnimDisabled() == true when SRV_NO_ANIM=1")
	}

	t.Setenv("SRV_NO_ANIM", "")
	t.Setenv("NO_COLOR", "1")
	if !AnimDisabled() {
		t.Fatal("expected AnimDisabled() == true when NO_COLOR=1")
	}
}

func TestAnimatedCrestAsciiFX(t *testing.T) {
	withTrueColor(t)
	clearAnimEnv(t)
	p := theme.All["catppuccin-mocha"]

	out0 := AnimatedCrest("ACCESS", 0.0, p)
	out1 := AnimatedCrest("ACCESS", 1.25, p)
	if !strings.Contains(ansi.Strip(out0), "ACCESS") {
		t.Errorf("expected title in crest, got %q", ansi.Strip(out0))
	}
	if out0 == out1 {
		t.Errorf("expected animated crest to vary with phase, got identical %q", out0)
	}

	// Auto palette falls back to static ◆ title
	autoOut := AnimatedCrest("ACCESS", 1.25, theme.All["auto"])
	if got := ansi.Strip(autoOut); got != "◆ ACCESS" {
		t.Errorf("auto palette crest = %q, want %q", got, "◆ ACCESS")
	}

	// SRV_NO_ANIM=1 degrades to static ◆ title
	t.Setenv("SRV_NO_ANIM", "1")
	staticOut := AnimatedCrest("ACCESS", 2.5, p)
	if got := ansi.Strip(staticOut); got != "◆ ACCESS" {
		t.Errorf("SRV_NO_ANIM crest = %q, want %q", got, "◆ ACCESS")
	}
}

func TestBrailleSpinnerAsciiFX(t *testing.T) {
	clearAnimEnv(t)
	seen := make(map[string]bool)
	for i := 0; i < 10; i++ {
		seen[BrailleSpinner(i)] = true
	}
	if len(seen) != 10 {
		t.Errorf("expected 10 distinct spinner frames, got %d", len(seen))
	}
	if BrailleSpinner(-1) != BrailleSpinner(9) {
		t.Errorf("negative tick wrap failed: -1=%q 9=%q", BrailleSpinner(-1), BrailleSpinner(9))
	}

	t.Setenv("SRV_NO_ANIM", "1")
	if got := BrailleSpinner(3); got != "●" {
		t.Errorf("SRV_NO_ANIM spinner = %q, want ●", got)
	}

	t.Setenv("SRV_NO_ANIM", "")
	t.Setenv("NO_COLOR", "1")
	if got := BrailleSpinner(4); got != "●" {
		t.Errorf("NO_COLOR spinner = %q, want ●", got)
	}
}

func TestActivityBarsAsciiFX(t *testing.T) {
	withTrueColor(t)
	clearAnimEnv(t)
	p := theme.All["tokyo-night"]

	idle := ansi.Strip(ActivityBars(1, 5, false, p))
	if idle != "▁▁▁▁▁" {
		t.Errorf("idle ActivityBars = %q, want ▁▁▁▁▁", idle)
	}

	busy0 := ansi.Strip(ActivityBars(1, 0, true, p))
	busy3 := ansi.Strip(ActivityBars(1, 3, true, p))
	if len([]rune(busy0)) != 5 {
		t.Errorf("busy ActivityBars width = %d, want 5", len([]rune(busy0)))
	}
	if busy0 == busy3 {
		t.Errorf("expected busy ActivityBars to animate across ticks, got %q", busy0)
	}

	t.Setenv("SRV_NO_ANIM", "1")
	noAnim := ansi.Strip(ActivityBars(1, 3, true, p))
	if noAnim != "▁▁▁▁▁" {
		t.Errorf("SRV_NO_ANIM ActivityBars = %q, want ▁▁▁▁▁", noAnim)
	}
}

func TestMeterBarThresholds(t *testing.T) {
	withTrueColor(t)
	p := theme.All["catppuccin-mocha"]

	// Width checks and shading
	low := MeterBar(25, 100, 10, p)
	mid := MeterBar(70, 100, 10, p)
	high := MeterBar(90, 100, 10, p)

	for name, bar := range map[string]string{"low": low, "mid": mid, "high": high} {
		stripped := ansi.Strip(bar)
		if got := len([]rune(stripped)); got != 10 {
			t.Errorf("%s MeterBar rune len = %d (%q), want 10", name, got, stripped)
		}
	}

	// Verify distinct color thresholds: Good (<=65%), Warn (>65%), Danger (>85%)
	goodANSI := theme.Paint("█", p.Good)
	warnANSI := theme.Paint("█", p.Warn)
	dangerANSI := theme.Paint("█", p.Danger)

	extractSGR := func(rendered string) string {
		idx := strings.Index(rendered, "m")
		if idx < 0 {
			return ""
		}
		return rendered[:idx+1]
	}

	if !strings.Contains(low, extractSGR(goodANSI)) {
		t.Errorf("low MeterBar should use Good color")
	}
	if !strings.Contains(mid, extractSGR(warnANSI)) {
		t.Errorf("mid (>65%%) MeterBar should use Warn color")
	}
	if !strings.Contains(high, extractSGR(dangerANSI)) {
		t.Errorf("high (>85%%) MeterBar should use Danger color")
	}

	// Fractional shading check: 55% of width 10 = 5.5 -> 5 full + 1 medium (▒) + 4 empty (░)
	half := ansi.Strip(MeterBar(55, 100, 10, p))
	if half != "█████▒░░░░" {
		t.Errorf("55%% MeterBar = %q, want █████▒░░░░", half)
	}
	// 58% of width 10 = 5.8 -> 5 full + 1 dark (▓) + 4 empty (░)
	threeQuarter := ansi.Strip(MeterBar(58, 100, 10, p))
	if threeQuarter != "█████▓░░░░" {
		t.Errorf("58%% MeterBar = %q, want █████▓░░░░", threeQuarter)
	}

	if MeterBar(10, 0, 10, p) == "" {
		t.Errorf("zero total MeterBar should still render empty track")
	}
	if MeterBar(10, 100, 0, p) != "" {
		t.Errorf("zero width MeterBar should be empty")
	}
}

func TestBrailleSparklineAsciiFX(t *testing.T) {
	withTrueColor(t)
	p := theme.All["rose-pine"]

	out := ansi.Strip(BrailleSparkline([]float64{0, 1, 2, 3}, 4, p.Accent))
	if out != "⣀⣤⣶⣿" {
		t.Errorf("BrailleSparkline([0,1,2,3], 4) = %q, want ⣀⣤⣶⣿", out)
	}

	padded := ansi.Strip(BrailleSparkline([]float64{0, 10}, 5, p.Accent))
	if got := len([]rune(padded)); got != 5 {
		t.Errorf("padded sparkline width = %d (%q), want 5", got, padded)
	}

	clipped := ansi.Strip(BrailleSparkline([]float64{100, 0, 1, 2, 3}, 4, p.Accent))
	if clipped != "⣀⣤⣶⣿" {
		t.Errorf("clipped sparkline = %q, want ⣀⣤⣶⣿", clipped)
	}

	empty := ansi.Strip(BrailleSparkline(nil, 3, p.Accent))
	if empty != "⣀⣀⣀" {
		t.Errorf("empty sparkline = %q, want ⣀⣀⣀", empty)
	}
}

func TestRenderHalfBlockQR(t *testing.T) {
	if lines := RenderHalfBlockQR(""); lines != nil {
		t.Errorf("empty QR should return nil, got %v", lines)
	}
	if lines := RenderHalfBlockQR("   "); lines != nil {
		t.Errorf("whitespace QR should return nil, got %v", lines)
	}

	lines := RenderHalfBlockQR("https://example.test/enroll?code=ABC123")
	if len(lines) < 5 {
		t.Fatalf("expected multi-line QR output, got %d lines", len(lines))
	}
	for i, line := range lines {
		if line == "" {
			t.Errorf("line %d should not be empty", i)
		}
		if !strings.ContainsAny(line, "█▀▄ ") {
			t.Errorf("line %d missing half-block QR characters: %q", i, line)
		}
	}

	url := "https://srv.95.133.236.222.sslip.io/?key=754a7917dadfa4f00847eb5776f0284441ea8d27d089f119"
	normal := renderQRForAspect(url, 2.0, 0)
	tall := renderQRForAspect(url, 2.86, 0)
	extreme := renderQRForAspect(url, 3.6, 0)
	narrow := renderQRForAspect(url, 2.86, ansi.StringWidth(normal[0]))

	if len(normal) != len(tall) || len(normal) != len(extreme) {
		t.Fatalf("QR row counts must stay identical across aspects: normal=%d tall=%d extreme=%d", len(normal), len(tall), len(extreme))
	}
	wNorm := ansi.StringWidth(normal[0])
	wTall := ansi.StringWidth(tall[0])
	wExt := ansi.StringWidth(extreme[0])
	if want := (wNorm*3 + 1) / 2; wTall != want {
		t.Errorf("tall aspect QR width = %d, want %d (1.5x of %d)", wTall, want, wNorm)
	}
	if want := wNorm * 2; wExt != want {
		t.Errorf("extreme aspect QR width = %d, want %d (2x of %d)", wExt, want, wNorm)
	}
	if wNarrow := ansi.StringWidth(narrow[0]); wNarrow != wNorm {
		t.Errorf("narrow maxWidth fallback width = %d, want %d", wNarrow, wNorm)
	}
}

func TestToastBarFX(t *testing.T) {
	withTrueColor(t)
	p := theme.All["gruvbox"]

	okToast := ToastBar("Grant approved", 0.5, false, p)
	okLines := strings.Split(okToast, "\n")
	if len(okLines) != 2 {
		t.Fatalf("expected 2-line ToastBar, got %d", len(okLines))
	}
	if !strings.Contains(ansi.Strip(okLines[0]), "Grant approved") {
		t.Errorf("toast missing message: %q", okLines[0])
	}
	underline := ansi.Strip(okLines[1])
	if !strings.Contains(underline, "━") || !strings.Contains(underline, "░") {
		t.Errorf("half-progress toast underline should have ━ and ░, got %q", underline)
	}

	errToast := ToastBar("Denied", 1.0, true, p)
	dangerSGR := theme.Paint("x", p.Danger)
	sgrPrefix := dangerSGR[:strings.Index(dangerSGR, "m")+1]
	if !strings.Contains(errToast, sgrPrefix) {
		t.Errorf("error ToastBar should use Danger color")
	}
}

func TestMotionAmbientAndNoAnim(t *testing.T) {
	clearAnimEnv(t)
	p := theme.All["catppuccin-mocha"]

	if cmd := nextAmbientTick(); cmd == nil {
		t.Fatal("expected nextAmbientTick() to return non-nil cmd when anim enabled")
	}

	var m motion
	now := time.Now()
	m.stepAmbient(now)
	m.stepAmbient(now.Add(ambientTickInterval))
	if m.ambient != 2 {
		t.Errorf("m.ambient = %d, want 2", m.ambient)
	}

	m.transition = now
	m.now = now.Add(20 * time.Millisecond)
	if cmd := m.schedule(); cmd == nil {
		t.Error("expected schedule() to return cmd when anim enabled")
	}
	m.pending = false

	// Now disable animations and verify degradation
	t.Setenv("SRV_NO_ANIM", "1")
	if cmd := nextAmbientTick(); cmd != nil {
		t.Error("expected nextAmbientTick() == nil when SRV_NO_ANIM=1")
	}
	m.stepAmbient(now.Add(2 * ambientTickInterval))
	if m.ambient != 2 {
		t.Errorf("m.ambient incremented despite SRV_NO_ANIM=1: got %d, want 2", m.ambient)
	}
	if cmd := m.schedule(); cmd != nil {
		t.Error("expected schedule() == nil when SRV_NO_ANIM=1")
	}
	if got := m.morph("hello world", 1); got != "hello world" {
		t.Errorf("morph() should be identity when SRV_NO_ANIM=1, got %q", got)
	}
	if got := ansi.Strip(m.header(p)); got != "SRV" {
		t.Errorf("header() should be static SRV when SRV_NO_ANIM=1, got %q", got)
	}
}
