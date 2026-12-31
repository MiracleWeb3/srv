//! Native GPUI physics & GPU canvas primitives for SRV Desktop (`v0.9.19` WOW Motion Engine).
//! Zero external dependencies, 100% interruptible springs, strictly 0% CPU once settled,
//! and full `Reduced Motion` compliance.

use gpui::{
    canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, size,
    AnyElement, Bounds, Pixels, Rgba,
};
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::time::Instant;

/// 1D physical harmonic spring supporting both critically-damped (`damping >= 1.0`, zero overshoot)
/// and gently underdamped (`0.72..0.95`, tactile Apple bounce) dynamics.
/// Always steps analytically from current `(value, velocity)` -> unconditionally stable & 100% interruptible.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub omega: f32,
    pub damping: f32,
}

impl Spring {
    pub fn new(initial: f32, omega: f32, damping: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            omega: omega.max(1.0),
            damping: damping.clamp(0.4, 2.0),
        }
    }

    /// Snappy critically-damped spring (~210ms settle, zero overshoot) for toggles, pills & slides.
    pub fn snappy(initial: f32) -> Self {
        Self::new(initial, 23.0, 1.0)
    }

    /// Silky critically-damped spring (~320ms settle, zero overshoot) for panels, splits & drawers.
    pub fn silky(initial: f32) -> Self {
        Self::new(initial, 16.5, 1.0)
    }

    /// Tactile underdamped Apple spring (subtle ~4% organic settle) for Dynamic Island & pop cards.
    pub fn bouncy(initial: f32) -> Self {
        Self::new(initial, 19.5, 0.80)
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Updates the target without resetting velocity (100% interruptible mid-flight).
    /// Returns `true` if the spring now needs frame ticks.
    pub fn set_target(&mut self, target: f32, instant: bool) -> bool {
        self.target = target;
        if instant {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }
        !self.is_settled()
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 1e-3 && self.velocity.abs() < 5e-3
    }

    /// Analytical harmonic step (unconditionally stable for any frame delta).
    /// Returns `true` while still moving; snaps cleanly to `target` once settled.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt.clamp(0.001, 0.05);
        let x0 = self.value - self.target;
        let v0 = self.velocity;
        let w = self.omega;
        let z = self.damping;

        if (z - 1.0).abs() < 1e-3 {
            // Critically damped
            let e = (-w * dt).exp();
            let c = v0 + w * x0;
            self.value = self.target + (x0 + c * dt) * e;
            self.velocity = (c - w * (x0 + c * dt)) * e;
        } else if z < 1.0 {
            // Underdamped (gentle spring settle)
            let wd = w * (1.0 - z * z).sqrt();
            let e = (-z * w * dt).exp();
            let a = x0;
            let b = (v0 + z * w * x0) / wd;
            let cos = (wd * dt).cos();
            let sin = (wd * dt).sin();
            self.value = self.target + e * (a * cos + b * sin);
            self.velocity =
                e * ((b * wd - z * w * a) * cos - (a * wd + z * w * b) * sin);
        } else {
            // Overdamped
            let s = (z * z - 1.0).sqrt();
            let r1 = -w * (z - s);
            let r2 = -w * (z + s);
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            self.value = self.target + c1 * e1 + c2 * e2;
            self.velocity = c1 * r1 * e1 + c2 * r2 * e2;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// 4-corner convex polygon + head/tail rects for Neovide-style single-pass GPU smear cursor rendering.
/// Coordinates are in local pixels relative to the terminal/editor content origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmearTrail {
    pub corners: [(f32, f32); 4],
    pub head_rect: (f32, f32, f32, f32),
    pub tail_rect: (f32, f32, f32, f32),
    pub intensity: f32,
}

/// Tracks the trailing tail corners behind the live terminal cursor to produce a seamless,
/// zero-gap Neovide-style comet smear trail that settles cleanly in ~130ms.
#[derive(Debug, Clone)]
pub struct SmearCursorState {
    initialized: bool,
    target_x: f32,
    target_y: f32,
    target_w: f32,
    target_h: f32,
    tail_x: Spring,
    tail_y: Spring,
}

impl Default for SmearCursorState {
    fn default() -> Self {
        Self::new()
    }
}

impl SmearCursorState {
    pub fn new() -> Self {
        Self {
            initialized: false,
            target_x: 0.0,
            target_y: 0.0,
            target_w: 8.0,
            target_h: 16.0,
            tail_x: Spring::new(0.0, 26.0, 1.0),
            tail_y: Spring::new(0.0, 26.0, 1.0),
        }
    }

    /// Updates the desired cursor rectangle (local px). Returns `true` when animating.
    pub fn update_target(&mut self, x: f32, y: f32, w: f32, h: f32, instant: bool) -> bool {
        let w = w.max(2.0);
        let h = h.max(2.0);
        self.target_w = w;
        self.target_h = h;

        if !self.initialized || instant {
            self.initialized = true;
            self.target_x = x;
            self.target_y = y;
            self.tail_x.snap(x);
            self.tail_y.snap(y);
            return false;
        }

        let dx = x - self.target_x;
        let dy = y - self.target_y;
        if dx.abs() < 0.5 && dy.abs() < 0.5 {
            return self.is_animating();
        }
        self.target_x = x;
        self.target_y = y;

        // Cap very long alt-screen/prompt jumps so the comet stays tight and refined.
        let dist = (dx * dx + dy * dy).sqrt();
        if dist > 260.0 {
            let scale = 140.0 / dist;
            self.tail_x.snap(x - dx * scale);
            self.tail_y.snap(y - dy * scale);
        }

        let c = self.tail_x.set_target(x, false);
        let d = self.tail_y.set_target(y, false);
        c || d
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.initialized {
            return false;
        }
        let c = self.tail_x.step(dt);
        let d = self.tail_y.step(dt);
        c || d
    }

    pub fn is_animating(&self) -> bool {
        self.initialized && (!self.tail_x.is_settled() || !self.tail_y.is_settled())
    }

    /// Computes a crisp 4-corner smear polygon anchored directly to the live cursor head
    /// `(target_x, target_y)` with zero gap, tapering back to the trailing tail rect.
    pub fn trail(&self) -> Option<SmearTrail> {
        if !self.initialized {
            return None;
        }
        let lx = self.target_x;
        let ly = self.target_y;
        let tx = self.tail_x.value;
        let ty = self.tail_y.value;
        let dx = lx - tx;
        let dy = ly - ty;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 2.0 {
            return None;
        }
        let w = self.target_w;
        let h = self.target_h;
        // Shrink tail thickness (0.58x) for a sleek aerodynamic Neovide comet taper.
        let tw = (w * 0.58).max(1.5);
        let th = (h * 0.58).max(2.0);
        let tox = tx + (w - tw) * 0.5;
        let toy = ty + (h - th) * 0.5;

        // Anchor flush against the live cursor edge so head & tail never detach.
        let corners = if dx.abs() >= dy.abs() {
            if dx >= 0.0 {
                // Moving right: taper from tail left to live cursor left edge
                [(tox, toy), (lx, ly), (lx, ly + h), (tox, toy + th)]
            } else {
                // Moving left: taper from live cursor right edge to tail right
                [(lx + w, ly), (tox + tw, toy), (tox + tw, toy + th), (lx + w, ly + h)]
            }
        } else if dy >= 0.0 {
            // Moving down
            [(tox, toy), (tox + tw, toy), (lx + w, ly), (lx, ly)]
        } else {
            // Moving up
            [(lx, ly + h), (lx + w, ly + h), (tox + tw, toy + th), (tox, toy + th)]
        };

        let intensity = (dist / 42.0).clamp(0.10, 0.34);
        Some(SmearTrail {
            corners,
            head_rect: (lx, ly, w, h),
            tail_rect: (tox, toy, tw, th),
            intensity,
        })
    }
}

const ACTIVITY_DECAY_RATE: f32 = 2.6;
const ACTIVITY_CUTOFF: f32 = 0.015;

/// Finite attention-pulse easing that oscillates smoothly `cycles` times between `min_val` and
/// `max_val`, then settles cleanly onto `rest_val` at `t = 1.0` so idle views drop to 0 FPS / 0% CPU.
pub fn finite_pulse(
    cycles: f32,
    min_val: f32,
    max_val: f32,
    rest_val: f32,
) -> impl Fn(f32) -> f32 + 'static {
    let cycles = cycles.max(1.0);
    move |t: f32| {
        let t = t.clamp(0.0, 1.0);
        if t >= 0.999 {
            return rest_val;
        }
        // Smooth raised-cosine wave starting at max_val, dipping to min_val `cycles` times,
        // and fading cleanly into `rest_val` during the final 18% of the window.
        let wave = 0.5 + 0.5 * (t * cycles * TAU).cos();
        let pulsed = min_val + (max_val - min_val) * wave;
        if t > 0.82 {
            let blend = ((t - 0.82) / 0.18).clamp(0.0, 1.0);
            let smooth = blend * blend * (3.0 - 2.0 * blend);
            pulsed + (rest_val - pulsed) * smooth
        } else {
            pulsed
        }
    }
}

/// Real-time PTY output energy & organic 3-bar equalizer state per session.
/// Purely timestamp-driven (zero background timers!): decays smoothly to 0.0 after ~1.6s of silence
/// by computing exponential decay & closed-form integrated phase directly from `Instant`.
#[derive(Debug, Clone)]
pub struct ActivityMeter {
    base_energy: f32,
    base_phase: f32,
    last_update: Option<Instant>,
}

impl Default for ActivityMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl ActivityMeter {
    pub fn new() -> Self {
        Self {
            base_energy: 0.0,
            base_phase: 0.0,
            last_update: None,
        }
    }

    pub fn reset(&mut self) {
        self.base_energy = 0.0;
        self.base_phase = 0.0;
        self.last_update = None;
    }

    /// Boosts activity smoothly when PTY bytes arrive from an agent (0 timers, O(1)).
    pub fn pulse(&mut self, bytes: usize) {
        self.pulse_at(bytes, Instant::now());
    }

    pub fn pulse_at(&mut self, bytes: usize, now: Instant) {
        if bytes == 0 {
            return;
        }
        let cur_e = self.energy_at(now);
        let cur_p = self.phase_at(now);
        let boost = ((bytes as f32).ln_1p() * 0.14).clamp(0.18, 0.75);
        self.base_energy = (cur_e + boost).min(1.0);
        self.base_phase = cur_p;
        self.last_update = Some(now);
    }

    /// Computes decayed activity energy purely from elapsed wall-clock time (0 timers).
    pub fn energy_at(&self, now: Instant) -> f32 {
        let Some(last) = self.last_update else {
            return 0.0;
        };
        if self.base_energy <= ACTIVITY_CUTOFF {
            return 0.0;
        }
        let dt = now.saturating_duration_since(last).as_secs_f32().max(0.0);
        let e = self.base_energy * (-ACTIVITY_DECAY_RATE * dt).exp();
        if e <= ACTIVITY_CUTOFF { 0.0 } else { e }
    }

    /// Exact closed-form integral of `d(phase)/dt = 5.2 + 6.5 * E(t)` over `[0, dt]`.
    pub fn phase_at(&self, now: Instant) -> f32 {
        let Some(last) = self.last_update else {
            return 0.0;
        };
        if self.base_energy <= ACTIVITY_CUTOFF {
            return 0.0;
        }
        let dt = now.saturating_duration_since(last).as_secs_f32().max(0.0);
        let e = self.base_energy * (-ACTIVITY_DECAY_RATE * dt).exp();
        if e <= ACTIVITY_CUTOFF {
            return 0.0;
        }
        // Integral of (5.2 + 6.5 * E0 * exp(-2.6 * t)) dt = 5.2*dt + (6.5/2.6)*(E0 - E(dt))
        let delta = 5.2 * dt + (6.5 / ACTIVITY_DECAY_RATE) * (self.base_energy - e);
        (self.base_phase + delta).rem_euclid(TAU)
    }

    pub fn energy(&self) -> f32 {
        self.energy_at(Instant::now())
    }

    pub fn phase(&self) -> f32 {
        self.phase_at(Instant::now())
    }

    /// Three distinct phase-shifted bar heights in `[0.20..=1.0]` for the agent pulse visualizer.
    pub fn bar_heights_at(&self, now: Instant) -> [f32; 3] {
        let e = self.energy_at(now);
        if e <= ACTIVITY_CUTOFF {
            return [0.24, 0.24, 0.24];
        }
        let p = self.phase_at(now);
        let b0 = 0.22 + e * (0.42 + 0.36 * (p * 1.15).sin().abs());
        let b1 = 0.26 + e * (0.48 + 0.26 * (p * 1.45 + 1.1).sin().abs());
        let b2 = 0.20 + e * (0.40 + 0.40 * (p * 1.05 + 2.3).sin().abs());
        [b0.clamp(0.20, 1.0), b1.clamp(0.20, 1.0), b2.clamp(0.20, 1.0)]
    }

    pub fn bar_heights(&self) -> [f32; 3] {
        self.bar_heights_at(Instant::now())
    }
}

/// Fixed-capacity ring buffer for live GPU sparklines (CPU, RAM, Transfer throughput).
#[derive(Debug, Clone)]
pub struct SparklineHistory {
    samples: VecDeque<f32>,
    capacity: usize,
    min_ceiling: f32,
}

impl SparklineHistory {
    pub fn new(capacity: usize, min_ceiling: f32) -> Self {
        let cap = capacity.max(4);
        Self {
            samples: VecDeque::with_capacity(cap),
            capacity: cap,
            min_ceiling: min_ceiling.max(1e-3),
        }
    }

    pub fn push(&mut self, value: f32) {
        let v = if value.is_finite() { value.max(0.0) } else { 0.0 };
        if self.samples.len() >= self.capacity {
            self.samples.pop_front();
        }
        self.samples.push_back(v);
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    #[allow(dead_code)]
    pub fn latest(&self) -> f32 {
        self.samples.back().copied().unwrap_or(0.0)
    }

    /// Returns `(x_norm: 0..=1, y_norm: 0..=1)` where `y_norm = 1.0` is the top edge.
    pub fn normalized_points(&self) -> Vec<(f32, f32)> {
        let n = self.samples.len();
        if n == 0 {
            return Vec::new();
        }
        let max_v = self
            .samples
            .iter()
            .copied()
            .fold(self.min_ceiling, f32::max);
        if n == 1 {
            let y = (self.samples[0] / max_v).clamp(0.06, 1.0);
            return vec![(0.0, y), (1.0, y)];
        }
        let denom = (n - 1) as f32;
        self.samples
            .iter()
            .enumerate()
            .map(|(i, &v)| (i as f32 / denom, (v / max_v).clamp(0.06, 1.0)))
            .collect()
    }
}

/// Draws a live GPU vector sparkline (translucent filled area + crisp vector stroke) via `gpui::canvas`.
pub fn render_sparkline(
    points: Vec<(f32, f32)>,
    width: Pixels,
    height: Pixels,
    stroke: Rgba,
    fill_color: Rgba,
) -> AnyElement {
    let w_px = f32::from(width);
    let h_px = f32::from(height);
    div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    if points.len() < 2 || w_px < 4.0 || h_px < 4.0 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width).max(1.0);
                    let bh = f32::from(bounds.size.height).max(1.0);
                    let pad_y = 1.5;
                    let inner_h = (bh - pad_y * 2.0).max(2.0);
                    let to_y = |yn: f32| oy + pad_y + (1.0 - yn.clamp(0.0, 1.0)) * inner_h;

                    // Single-pass quad sparkline (zero paint_path => avoids allocating full-viewport
                    // path_intermediate_texture and keeps every statusbar frame in 1 render pass).
                    let n = points.len();
                    let col_w = (bw / n as f32).max(1.2);
                    for i in 0..n {
                        let (xn, yn) = points[i];
                        let next_x = if i + 1 < n {
                            ox + points[i + 1].0 * bw
                        } else {
                            ox + bw
                        };
                        let x0 = ox + xn * bw;
                        let seg_w = (next_x - x0).max(col_w).min(ox + bw - x0).max(1.0);
                        let y_top = to_y(yn);
                        let area_h = ((oy + bh) - y_top).max(1.0);
                        window.paint_quad(fill(
                            Bounds::new(point(px(x0), px(y_top)), size(px(seg_w), px(area_h))),
                            fill_color,
                        ));
                        // Crisp 1.4px top telemetry crest
                        window.paint_quad(
                            fill(
                                Bounds::new(
                                    point(px(x0), px((y_top - 0.5).max(oy))),
                                    size(px(seg_w.max(1.4)), px(1.4)),
                                ),
                                stroke,
                            )
                            .corner_radii(px(0.6)),
                        );
                    }

                    // Live glowing endpoint dot
                    let last = points[n - 1];
                    let last_pt = point(px(ox + last.0 * bw), px(to_y(last.1)));
                    let dot_r = px(1.6);
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(last_pt.x - dot_r, last_pt.y - dot_r),
                                size(dot_r * 2.0, dot_r * 2.0),
                            ),
                            stroke,
                        )
                        .corner_radii(dot_r),
                    );
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Draws a live 3-bar Agent Activity Equalizer on GPU (`paint_quad`).
pub fn render_activity_bars(
    bars: [f32; 3],
    energy: f32,
    width: Pixels,
    height: Pixels,
    color: Rgba,
) -> AnyElement {
    let mut bar_col = color;
    bar_col.a = (0.38 + energy * 0.62).clamp(0.35, 1.0);
    div()
        .w(width)
        .h(height)
        .flex_shrink_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width).max(6.0);
                    let bh = f32::from(bounds.size.height).max(6.0);
                    let gap = 1.6_f32;
                    let bar_w = ((bw - gap * 2.0) / 3.0).max(1.5);
                    let rad = px((bar_w * 0.5).max(0.75));
                    for (i, frac) in bars.iter().enumerate() {
                        let h = (bh * frac.clamp(0.18, 1.0)).max(2.0);
                        let x = ox + (i as f32) * (bar_w + gap);
                        let y = oy + (bh - h) * 0.5;
                        window.paint_quad(
                            fill(Bounds::new(point(px(x), px(y)), size(px(bar_w), px(h))), bar_col)
                                .corner_radii(rad),
                        );
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Apple WWDC *Designing Fluid Interfaces* progressive boundary resistance.
/// The further past an edge the pointer moves, the stronger the resistance feels.
pub fn rubberband(overshoot: f32, dimension: f32, constant: f32) -> f32 {
    let dim = dimension.abs().max(1.0);
    let c = constant.clamp(0.05, 0.95);
    (overshoot * dim * c) / (dim + c * overshoot.abs())
}

/// Clamps `value` to `[min, max]` with soft elastic rubber-banding outside the range.
/// Inside `[min, max]` returns `value` 1:1; outside, resists asymptotically up to `span`.
pub fn rubberband_clamp(value: f32, min: f32, max: f32, span: f32) -> f32 {
    if value < min {
        min - rubberband(min - value, span.max(0.01), 0.55)
    } else if value > max {
        max + rubberband(value - max, span.max(0.01), 0.55)
    } else {
        value
    }
}

/// Apple *Designing Fluid Interfaces* exponential scroll/flick momentum projection.
/// `deceleration_rate` ≈ `0.998` for normal scroll feel, `0.99` for snappier snaps.
#[allow(dead_code)]
pub fn project_momentum(initial_velocity: f32, deceleration_rate: f32) -> f32 {
    let d = deceleration_rate.clamp(0.90, 0.9995);
    (initial_velocity / 1000.0) * d / (1.0 - d)
}

/// Applies magnetic snap detents (e.g. 50/50 split) when `raw` enters `±snap_radius` of a detent.
/// Returns `(adjusted_value, Some(detent))` when snapped, or `(raw, None)` when free.
pub fn apply_magnetic_detent(raw: f32, detents: &[f32], snap_radius: f32) -> (f32, Option<f32>) {
    let r = snap_radius.max(0.0);
    let mut best: Option<(f32, f32)> = None;
    for &d in detents {
        let dist = (raw - d).abs();
        if dist <= r && best.is_none_or(|(_, bd)| dist < bd) {
            best = Some((d, dist));
        }
    }
    if let Some((d, _)) = best {
        (d, Some(d))
    } else {
        (raw, None)
    }
}

/// Shared-geometry gliding pill (`matchedGeometryEffect`-style) driven by two critically-damped
/// springs (`x`, `width`). 100% interruptible mid-flight, strictly 0% CPU once settled.
#[derive(Debug, Clone)]
pub struct SlidingPillState {
    pub initialized: bool,
    pub x: Spring,
    pub width: Spring,
    pub active_key: Option<u64>,
}

impl Default for SlidingPillState {
    fn default() -> Self {
        Self::new()
    }
}

impl SlidingPillState {
    pub fn new() -> Self {
        Self {
            initialized: false,
            x: Spring::snappy(0.0),
            width: Spring::snappy(0.0),
            active_key: None,
        }
    }

    /// Retargets the pill to `(key, x, width)`. Snaps on first layout or when `instant` is true;
    /// glides smoothly when `key` changes (preserving live velocity if interrupted mid-flight).
    pub fn set_rect(&mut self, key: u64, x: f32, width: f32, instant: bool) -> bool {
        let width = width.max(4.0);
        if !self.initialized || instant {
            self.initialized = true;
            self.active_key = Some(key);
            self.x.snap(x);
            self.width.snap(width);
            return false;
        }
        let key_changed = self.active_key != Some(key);
        self.active_key = Some(key);
        if !key_changed && self.is_settled() {
            // Track passive resizes (window/sidebar resize) immediately with zero needless animation.
            self.x.snap(x);
            self.width.snap(width);
            return false;
        }
        let mx = self.x.set_target(x, false);
        let mw = self.width.set_target(width, false);
        mx || mw
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if !self.initialized {
            return false;
        }
        let mx = self.x.step(dt);
        let mw = self.width.step(dt);
        mx || mw
    }

    pub fn is_settled(&self) -> bool {
        !self.initialized || (self.x.is_settled() && self.width.is_settled())
    }
}

/// Apple Liquid Glass Scroll Edge Effect (`liquid-glass.md`):
/// soft non-blocking gradient fade where scrollable content meets floating chrome.
pub fn render_scroll_edge_fade(top: bool, surface_bg: Rgba, height: Pixels) -> AnyElement {
    let mut solid = surface_bg;
    solid.a = 0.92;
    let mut clear = surface_bg;
    clear.a = 0.0;
    let angle = if top { 180.0 } else { 0.0 };

    let mut strip = div().absolute().left_0().right_0().h(height);
    strip = if top { strip.top_0() } else { strip.bottom_0() };
    strip
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    if f32::from(bounds.size.width) < 4.0 || f32::from(bounds.size.height) < 2.0 {
                        return;
                    }
                    window.paint_quad(fill(
                        bounds,
                        linear_gradient(
                            angle,
                            linear_color_stop(solid, 0.0),
                            linear_color_stop(clear, 1.0),
                        ),
                    ));
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Draws a sleek luminous border beam gliding continuously along the 4 edges of its container.
/// On Apple Glass/Light themes, automatically refines into a calm, delicate Liquid Glass filament;
/// on expressive themes, keeps full vivid contrast. Zero pointer interception.
pub fn render_border_beam(
    phase_0_to_1: f32,
    intensity: f32,
    color: Rgba,
    radius: Pixels,
) -> AnyElement {
    let t = phase_0_to_1.rem_euclid(1.0);
    let alpha = intensity.clamp(0.0, 1.0);
    let apple_calm = matches!(
        crate::theme::current_theme(),
        crate::theme::ThemeId::AppleGlass
            | crate::theme::ThemeId::AppleLight
            | crate::theme::ThemeId::AnodizedObsidian
            | crate::theme::ThemeId::SwissCeramic
    );
    let mut clear = color;
    clear.a = 0.0;
    let mut core = color;
    core.a = (if apple_calm { 0.44 } else { 0.90 } * alpha).clamp(0.0, 1.0);
    let mut glow = color;
    glow.a = (if apple_calm { 0.11 } else { 0.26 } * alpha).clamp(0.0, 1.0);
    let thick = if apple_calm { 1.5_f32 } else { 2.0_f32 };
    let _ = radius;

    div()
        .absolute()
        .inset_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    if alpha < 0.02 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    if bw < 20.0 || bh < 20.0 {
                        return;
                    }
                    let perim = 2.0 * (bw + bh);
                    let pos = t * perim;
                    let beam_len = (perim * 0.14).clamp(48.0, 180.0);

                    // Paint beam segment on whichever edge `pos` currently traverses.
                    if pos < bw {
                        // Top edge (left -> right)
                        let x0 = (pos - beam_len * 0.5).max(0.0);
                        let x1 = (pos + beam_len * 0.5).min(bw);
                        let seg = (x1 - x0).max(4.0);
                        let grad = linear_gradient(
                            90.0,
                            linear_color_stop(clear, 0.0),
                            linear_color_stop(core, 1.0),
                        );
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox + x0), px(oy)), size(px(seg), px(thick))),
                            grad,
                        ));
                        // Soft inner halo right below the beam
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + x0), px(oy + thick)),
                                size(px(seg), px(4.0)),
                            ),
                            linear_gradient(
                                180.0,
                                linear_color_stop(glow, 0.0),
                                linear_color_stop(clear, 1.0),
                            ),
                        ));
                    } else if pos < bw + bh {
                        // Right edge (top -> bottom)
                        let p = pos - bw;
                        let y0 = (p - beam_len * 0.5).max(0.0);
                        let y1 = (p + beam_len * 0.5).min(bh);
                        let seg = (y1 - y0).max(4.0);
                        let grad = linear_gradient(
                            180.0,
                            linear_color_stop(clear, 0.0),
                            linear_color_stop(core, 1.0),
                        );
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + bw - thick), px(oy + y0)),
                                size(px(thick), px(seg)),
                            ),
                            grad,
                        ));
                    } else if pos < 2.0 * bw + bh {
                        // Bottom edge (right -> left)
                        let p = pos - (bw + bh);
                        let rx = bw - p;
                        let x0 = (rx - beam_len * 0.5).max(0.0);
                        let x1 = (rx + beam_len * 0.5).min(bw);
                        let seg = (x1 - x0).max(4.0);
                        let grad = linear_gradient(
                            270.0,
                            linear_color_stop(clear, 0.0),
                            linear_color_stop(core, 1.0),
                        );
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(ox + x0), px(oy + bh - thick)),
                                size(px(seg), px(thick)),
                            ),
                            grad,
                        ));
                    } else {
                        // Left edge (bottom -> top)
                        let p = pos - (2.0 * bw + bh);
                        let ry = bh - p;
                        let y0 = (ry - beam_len * 0.5).max(0.0);
                        let y1 = (ry + beam_len * 0.5).min(bh);
                        let seg = (y1 - y0).max(4.0);
                        let grad = linear_gradient(
                            0.0,
                            linear_color_stop(clear, 0.0),
                            linear_color_stop(core, 1.0),
                        );
                        window.paint_quad(fill(
                            Bounds::new(point(px(ox), px(oy + y0)), size(px(thick), px(seg))),
                            grad,
                        ));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Subtle expanding aurora wave across the titlebar when Chameleon Chrome switches hue.
/// Automatically invisible (`0` GPU work) once `progress >= 0.99`.
pub fn render_chameleon_wash(progress: f32, color: Rgba) -> AnyElement {
    let p = progress.clamp(0.0, 1.0);
    let fade = (1.0 - p) * (1.0 - p);
    let mut clear = color;
    clear.a = 0.0;
    let mut band = color;
    band.a = (0.26 * fade).clamp(0.0, 0.32);

    div()
        .absolute()
        .inset_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    if fade < 0.01 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    let band_w = (bw * 0.42).max(160.0);
                    let cx = ox - band_w * 0.5 + (bw + band_w) * p;
                    let left = cx.max(ox);
                    let right = (cx + band_w).min(ox + bw);
                    if right <= left {
                        return;
                    }
                    let grad = linear_gradient(
                        90.0,
                        linear_color_stop(clear, 0.0),
                        linear_color_stop(band, 1.0),
                    );
                    window.paint_quad(fill(
                        Bounds::new(point(px(left), px(oy)), size(px(right - left), px(bh))),
                        grad,
                    ));
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Cursor-reactive specular catch-light along the top edge of glass surfaces & active cards.
pub fn render_cursor_glint(rel_x: f32, _rel_y: f32, color: Rgba, radius: Pixels) -> AnyElement {
    let rx = rel_x.clamp(0.0, 1.0);
    let mut clear = color;
    clear.a = 0.0;
    let mut rim = color;
    rim.a = 0.58;
    let mut wash = color;
    wash.a = 0.055;

    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .overflow_hidden()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    if bw < 16.0 || bh < 16.0 {
                        return;
                    }
                    let cx = ox + bw * rx;
                    let half = (bw * 0.34).clamp(40.0, 180.0);
                    let l0 = (cx - half).max(ox);
                    let r0 = cx.min(ox + bw);
                    let l1 = cx.max(ox);
                    let r1 = (cx + half).min(ox + bw);

                    // Soft full-width top edge ambient sheen (flush with card edges — zero interior seams)
                    let sheen_h = (bh * 0.28).clamp(8.0, 18.0);
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy)), size(px(bw), px(sheen_h))),
                        linear_gradient(
                            180.0,
                            linear_color_stop(wash, 0.0),
                            linear_color_stop(clear, 1.0),
                        ),
                    ));

                    // Left half of tapered 1.5px top specular catch-light
                    if r0 > l0 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(l0), px(oy)), size(px(r0 - l0), px(1.5))),
                            linear_gradient(
                                90.0,
                                linear_color_stop(clear, 0.0),
                                linear_color_stop(rim, 1.0),
                            ),
                        ));
                    }
                    // Right half of tapered 1.5px top specular catch-light
                    if r1 > l1 {
                        window.paint_quad(fill(
                            Bounds::new(point(px(l1), px(oy)), size(px(r1 - l1), px(1.5))),
                            linear_gradient(
                                90.0,
                                linear_color_stop(rim, 0.0),
                                linear_color_stop(clear, 1.0),
                            ),
                        ));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// One-shot diagonal specular glass sweep across an Apple Liquid Glass Trophy banner
/// (inspired by PS5 Trophy / Apple Pay glass catch-light). Zero GPU cost once `progress >= 0.99`.
#[allow(dead_code)]
pub fn render_trophy_sheen(
    progress: f32,
    accent: Rgba,
    is_major: bool,
    radius: Pixels,
) -> AnyElement {
    let p = progress.clamp(0.0, 1.0);
    let envelope = (p * std::f32::consts::PI).sin().max(0.0);
    let mut clear = accent;
    clear.a = 0.0;
    let mut band = gpui::rgb(0xFFFFFF);
    band.a = (if is_major { 0.22 } else { 0.14 } * envelope).clamp(0.0, 0.26);
    let mut rim = accent;
    rim.a = (if is_major { 0.65 } else { 0.42 } * envelope).clamp(0.0, 0.72);
    let mut static_rim = accent;
    static_rim.a = if is_major { 0.34 } else { 0.16 };

    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .overflow_hidden()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    if bw < 20.0 || bh < 14.0 {
                        return;
                    }
                    // Subtle resting top glass hairline (full-width, zero vertical seams)
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy)), size(px(bw), px(1.0))),
                        linear_gradient(
                            90.0,
                            linear_color_stop(clear, 0.0),
                            linear_color_stop(static_rim, 0.5),
                        ),
                    ));
                    if envelope < 0.01 {
                        return;
                    }
                    // Diagonal specular band sweeping left -> right (staggered quad strips,
                    // avoiding paint_path intermediate full-screen texture & render-pass split)
                    let band_w = (bw * 0.34).clamp(52.0, 140.0);
                    let skew = (bh * 0.35).clamp(14.0, 34.0);
                    let x0 = ox - band_w - skew + (bw + band_w + skew * 2.0) * p;
                    const SHEEN_STRIPS: usize = 6;
                    let strip_h = bh / SHEEN_STRIPS as f32;
                    for i in 0..SHEEN_STRIPS {
                        let frac = 1.0 - (i as f32 + 0.5) / SHEEN_STRIPS as f32;
                        let sx = (x0 + skew * frac).max(ox);
                        let sr = (x0 + skew * frac + band_w).min(ox + bw);
                        if sr > sx {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(sx), px(oy + i as f32 * strip_h)),
                                    size(px(sr - sx), px(strip_h + 0.5)),
                                ),
                                band,
                            ));
                        }
                    }
                    // Synchronized 1.5px top-rim specular glint following the sweep
                    let l = (x0 + skew).max(ox);
                    let r = (x0 + skew + band_w).min(ox + bw);
                    if r > l {
                        window.paint_quad(fill(
                            Bounds::new(point(px(l), px(oy)), size(px(r - l), px(1.5))),
                            linear_gradient(
                                90.0,
                                linear_color_stop(clear, 0.0),
                                linear_color_stop(rim, 1.0),
                            ),
                        ));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// One-shot diegetic perimeter light pulse on a split pane / terminal stage when an agent
/// finishes a task or raises a question. Decays smoothly to zero GPU cost in ~520ms.
pub fn render_pane_completion_sheen(progress: f32, accent: Rgba) -> AnyElement {
    let p = progress.clamp(0.0, 1.0);
    let fade = (1.0 - p) * (1.0 - p);
    let mut clear = accent;
    clear.a = 0.0;
    let mut edge = accent;
    edge.a = (0.58 * fade).clamp(0.0, 0.64);
    let mut wash = accent;
    wash.a = (0.11 * fade).clamp(0.0, 0.14);

    div()
        .absolute()
        .inset_0()
        .child(
            canvas(
                move |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    if fade < 0.01 {
                        return;
                    }
                    let ox = f32::from(bounds.origin.x);
                    let oy = f32::from(bounds.origin.y);
                    let bw = f32::from(bounds.size.width);
                    let bh = f32::from(bounds.size.height);
                    if bw < 24.0 || bh < 24.0 {
                        return;
                    }
                    let thick = 2.0f32;
                    let wash_h = (bh * 0.12).clamp(12.0, 44.0);
                    // Top soft inner atmospheric wash + crisp perimeter frame
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy)), size(px(bw), px(wash_h))),
                        linear_gradient(
                            180.0,
                            linear_color_stop(wash, 0.0),
                            linear_color_stop(clear, 1.0),
                        ),
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy)), size(px(bw), px(thick))),
                        edge,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy + bh - thick)), size(px(bw), px(thick))),
                        edge,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox), px(oy)), size(px(thick), px(bh))),
                        edge,
                    ));
                    window.paint_quad(fill(
                        Bounds::new(point(px(ox + bw - thick), px(oy)), size(px(thick), px(bh))),
                        edge,
                    ));
                },
            )
            .size_full(),
        )
        .into_any_element()
}

/// Formats active agent work duration cleanly in Apple compact style (`18s`, `4m 12s`, `1h 05m`).
pub fn format_duration_compact(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        let m = secs / 60;
        let s = secs % 60;
        if s == 0 {
            format!("{m}m")
        } else {
            format!("{m}m {s:02}s")
        }
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        format!("{h}h {m:02}m")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_without_overshoot_and_interrupts_smoothly() {
        let mut s = Spring::snappy(0.0);
        assert!(s.set_target(100.0, false));
        let mut prev = 0.0;
        let mut steps = 0;
        while s.step(1.0 / 60.0) {
            assert!(s.value >= prev - 1e-4, "critically damped spring went backwards");
            assert!(s.value <= 100.01, "critically damped spring overshot: {}", s.value);
            prev = s.value;
            steps += 1;
            assert!(steps < 120, "spring failed to settle in 2s");
        }
        assert!((s.value - 100.0).abs() < 1e-3);

        // Interrupt halfway and verify continuous velocity turnaround (no teleport)
        let mut mid = Spring::silky(0.0);
        mid.set_target(100.0, false);
        for _ in 0..8 {
            mid.step(1.0 / 60.0);
        }
        let val_before = mid.value;
        assert!(val_before > 10.0 && val_before < 90.0);
        mid.set_target(0.0, false);
        assert_eq!(mid.value, val_before, "retarget must never teleport position");
        let mut settle_steps = 0;
        while mid.step(1.0 / 60.0) {
            settle_steps += 1;
            assert!(settle_steps < 180);
        }
        assert!(mid.value.abs() < 1e-3);

        // Underdamped bouncy spring also converges cleanly
        let mut b = Spring::bouncy(0.0);
        b.set_target(1.0, false);
        let mut b_steps = 0;
        while b.step(1.0 / 60.0) {
            b_steps += 1;
            assert!(b_steps < 180);
        }
        assert!((b.value - 1.0).abs() < 1e-3);
    }

    #[test]
    fn smear_cursor_emits_trail_while_moving_and_settles_to_none() {
        let mut sm = SmearCursorState::new();
        assert!(!sm.update_target(10.0, 20.0, 8.0, 16.0, false));
        assert!(sm.trail().is_none());

        assert!(sm.update_target(170.0, 20.0, 8.0, 16.0, false));
        sm.step(1.0 / 60.0);
        sm.step(1.0 / 60.0);
        let tr = sm.trail().expect("smear trail active mid-glide");
        assert!(tr.intensity > 0.1);

        let mut steps = 0;
        while sm.step(1.0 / 60.0) {
            steps += 1;
            assert!(steps < 90);
        }
        assert!(sm.trail().is_none(), "trail clears at rest (0% idle CPU)");

        // Reduced motion / instant snaps with zero trail
        assert!(!sm.update_target(300.0, 80.0, 8.0, 16.0, true));
        assert!(sm.trail().is_none());
    }

    #[test]
    fn activity_meter_pulses_and_decays_to_zero_cpu() {
        let mut m = ActivityMeter::new();
        let t0 = Instant::now();
        assert_eq!(m.energy_at(t0), 0.0);
        m.pulse_at(512, t0);
        assert!(m.energy_at(t0) > 0.015);
        let bars = m.bar_heights_at(t0);
        assert!(bars.iter().all(|&h| (0.20..=1.0).contains(&h)));

        // Phase advances analytically over time with zero background ticker steps.
        let t_mid = t0 + std::time::Duration::from_millis(250);
        assert!(m.energy_at(t_mid) > 0.015);
        assert!(m.energy_at(t_mid) < m.energy_at(t0));
        assert!(m.phase_at(t_mid) > 0.0);

        // Decays cleanly to exact 0.0 after ~2s of silence without calling any tick/step.
        let t_idle = t0 + std::time::Duration::from_secs(2);
        assert_eq!(m.energy_at(t_idle), 0.0);
        assert_eq!(m.phase_at(t_idle), 0.0);
        assert_eq!(m.bar_heights_at(t_idle), [0.24, 0.24, 0.24]);
    }

    #[test]
    fn finite_pulse_oscillates_and_settles_at_rest() {
        let ease = finite_pulse(2.0, 0.4, 1.0, 1.0);
        assert!((ease(0.0) - 1.0).abs() < 1e-4);
        assert!(ease(0.25) < 0.45, "mid-cycle dip should reach low opacity");
        assert!((ease(1.0) - 1.0).abs() < 1e-5, "must settle cleanly at rest");
    }

    #[test]
    fn sparkline_ring_buffer_normalizes_and_caps() {
        let mut h = SparklineHistory::new(8, 10.0);
        for i in 0..16 {
            h.push(i as f32 * 2.0);
        }
        assert_eq!(h.len(), 8);
        let pts = h.normalized_points();
        assert_eq!(pts.len(), 8);
        assert_eq!(pts[0].0, 0.0);
        assert_eq!(pts[7].0, 1.0);
        assert!((pts[7].1 - 1.0).abs() < 1e-4);
    }

    #[test]
    fn rubberband_and_magnetic_detents_follow_fluid_interfaces_physics() {
        // Inside bounds: 1:1 tracking
        assert_eq!(rubberband_clamp(0.50, 0.18, 0.82, 0.20), 0.50);
        // Past upper bound: monotonic resistance strictly below hard overshoot
        let past_a = rubberband_clamp(0.92, 0.18, 0.82, 0.20);
        let past_b = rubberband_clamp(1.20, 0.18, 0.82, 0.20);
        assert!(past_a > 0.82 && past_a < 0.92);
        assert!(past_b > past_a && past_b < 1.02);

        // Magnetic detent snaps within radius and stays free outside
        let (snapped, hit) = apply_magnetic_detent(0.511, &[0.333, 0.50, 0.667], 0.016);
        assert_eq!(hit, Some(0.50));
        assert!((snapped - 0.50).abs() < 1e-6);
        let (free, hit_none) = apply_magnetic_detent(0.56, &[0.333, 0.50, 0.667], 0.016);
        assert_eq!(hit_none, None);
        assert!((free - 0.56).abs() < 1e-6);

        // Momentum projection scales linearly with velocity
        assert!(project_momentum(1000.0, 0.998) > 400.0);
        assert!(project_momentum(-1000.0, 0.998) < -400.0);
    }

    #[test]
    fn sliding_pill_snaps_initially_then_glides_and_settles_to_zero_cpu() {
        let mut pill = SlidingPillState::new();
        assert!(!pill.set_rect(1, 10.0, 100.0, false));
        assert_eq!(pill.x.value, 10.0);
        assert_eq!(pill.width.value, 100.0);

        // Retarget to tab 2: starts gliding continuously from x=10
        assert!(pill.set_rect(2, 120.0, 140.0, false));
        pill.step(1.0 / 60.0);
        assert!(pill.x.value > 10.0 && pill.x.value < 120.0);

        // Interrupt mid-flight back to tab 1: no teleport
        let mid_x = pill.x.value;
        assert!(pill.set_rect(1, 10.0, 100.0, false));
        assert_eq!(pill.x.value, mid_x);

        let mut steps = 0;
        while pill.step(1.0 / 60.0) {
            steps += 1;
            assert!(steps < 120);
        }
        assert!((pill.x.value - 10.0).abs() < 1e-3);
        assert!((pill.width.value - 100.0).abs() < 1e-3);
    }

    #[test]
    fn format_duration_compact_handles_seconds_minutes_hours() {
        assert_eq!(format_duration_compact(9), "9s");
        assert_eq!(format_duration_compact(60), "1m");
        assert_eq!(format_duration_compact(134), "2m 14s");
        assert_eq!(format_duration_compact(3900), "1h 05m");
    }

    #[test]
    fn g2_squircle_2pow_identity_matches_exact_gradient_and_never_nans() {
        // Verifies our UB-free 2-pow() quad_sdf_impl formula matches the original 5-pow()
        // implicit gradient norm to <1e-5 and produces strictly finite results across subnormals.
        fn sdf_2pow(qx: f32, qy: f32, r: f32, exp_n: f32) -> f32 {
            let m = qx.max(qy);
            let k = qx.min(qy);
            if exp_n > 2.01 && m > 0.0 && k > m * 1e-4 {
                let t = (k / m).clamp(1e-4, 1.0);
                let t_pow = t.powf(exp_n);
                let sum_pow = 1.0 + t_pow;
                let s_unit = sum_pow.powf(1.0 / exp_n);
                let t_nm1 = t_pow / t;
                let grad_len = s_unit * (1.0 + t_nm1 * t_nm1).sqrt() / sum_pow;
                (m * s_unit - r) / grad_len.max(0.5)
            } else {
                (qx * qx + qy * qy).sqrt() - r
            }
        }
        fn sdf_5pow_ref(qx: f32, qy: f32, r: f32, exp_n: f32) -> f32 {
            let m = qx.max(qy);
            let a = qx / m;
            let b = qy / m;
            let s_unit = (a.powf(exp_n) + b.powf(exp_n)).powf(1.0 / exp_n);
            let u = a / s_unit;
            let v = b / s_unit;
            let grad_len = (u.powf(2.0 * exp_n - 2.0) + v.powf(2.0 * exp_n - 2.0)).sqrt();
            (m * s_unit - r) / grad_len.max(0.5)
        }

        let r = 12.0_f32;
        for &exp_n in &[2.05_f32, 2.40, 2.78] {
            for &t in &[1e-3_f32, 0.02, 0.1, 0.25, 0.5, 0.75, 0.95, 1.0] {
                let a = sdf_2pow(10.0, 10.0 * t, r, exp_n);
                let b = sdf_5pow_ref(10.0, 10.0 * t, r, exp_n);
                assert!(a.is_finite(), "2-pow SDF must stay finite for t={t}");
                assert!(
                    (a - b).abs() < 1e-5,
                    "2-pow ({a}) diverged from 5-pow ({b}) at exp_n={exp_n}, t={t}"
                );
            }
            // Extreme edge ratios & zeros (subnormals that trigger SPIR-V pow(0, y) UB):
            for &(qx, qy) in &[
                (0.0_f32, 0.0),
                (0.0, 12.0),
                (1e-30, 12.0),
                (1e-12, 200.0),
                (1e-4, 1.0),
                (12.0, 1e-30),
            ] {
                let d = sdf_2pow(qx, qy, r, exp_n);
                assert!(d.is_finite(), "must stay finite at ({qx}, {qy}), got {d}");
            }
        }
    }
}
