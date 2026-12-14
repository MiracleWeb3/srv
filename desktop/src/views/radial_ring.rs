use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    canvas, div, point, px, Animation, AnimationExt, AnyElement, App, Bounds, FontWeight,
    MouseButton, PathBuilder, Pixels, SharedString, Window,
};

use crate::views::ui;
use crate::{icons, theme};

pub const SECTOR_COUNT: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialRingAction {
    JumpWaiting,
    MissionControl,
    SplitOrGrid,
    NewAgent,
    QuickLook,
    CommandPalette,
}

impl RadialRingAction {
    pub const ALL: [Self; SECTOR_COUNT] = [
        Self::JumpWaiting,
        Self::MissionControl,
        Self::SplitOrGrid,
        Self::NewAgent,
        Self::QuickLook,
        Self::CommandPalette,
    ];

    pub fn from_index(idx: usize) -> Option<Self> {
        Self::ALL.get(idx).copied()
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::JumpWaiting => "Jump Waiting",
            Self::MissionControl => "Mission Control",
            Self::SplitOrGrid => "Split / 2×2",
            Self::NewAgent => "New Agent",
            Self::QuickLook => "Quick Look",
            Self::CommandPalette => "Palette",
        }
    }

    pub fn hint(self, waiting_count: usize) -> String {
        match self {
            Self::JumpWaiting => {
                if waiting_count == 0 {
                    "All clear".to_string()
                } else {
                    format!("{waiting_count} waiting")
                }
            }
            Self::MissionControl => "Agents · F3".to_string(),
            Self::SplitOrGrid => "Arrange panes".to_string(),
            Self::NewAgent => "Launch · ⇧⌘N".to_string(),
            Self::QuickLook => "Files · Space".to_string(),
            Self::CommandPalette => "Actions · ⇧⌘P".to_string(),
        }
    }

    pub fn icon_path(self) -> &'static str {
        match self {
            Self::JumpWaiting => icons::BELL,
            Self::MissionControl => icons::SPLIT_GRID,
            Self::SplitOrGrid => icons::SPLIT_HORIZONTAL,
            Self::NewAgent => icons::ADD,
            Self::QuickLook => icons::EYE,
            Self::CommandPalette => icons::SEARCH,
        }
    }
}

/// Maps a cursor offset `(dx, dy)` relative to the ring center into sector `0..6`
/// (starting at 12 o'clock / Top and proceeding clockwise), returning `None` inside `dead_zone`.
pub fn sector_for_offset(dx: f32, dy: f32, dead_zone: f32) -> Option<usize> {
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < dead_zone {
        return None;
    }
    let step = TAU / SECTOR_COUNT as f32;
    // Shift so sector 0 is centered at -PI/2 (straight up)
    let mut angle = dy.atan2(dx) + FRAC_PI_2 + step * 0.5;
    while angle < 0.0 {
        angle += TAU;
    }
    let idx = ((angle / step).floor() as usize) % SECTOR_COUNT;
    Some(idx)
}

/// Center angle (radians, screen coords where -PI/2 is up) for sector `idx`.
pub fn sector_center_angle(idx: usize) -> f32 {
    let step = TAU / SECTOR_COUNT as f32;
    -FRAC_PI_2 + (idx as f32) * step
}

fn build_annulus_sector(
    cx: f32,
    cy: f32,
    r_inner: f32,
    r_outer: f32,
    start_rad: f32,
    end_rad: f32,
    steps: usize,
) -> Option<gpui::Path<Pixels>> {
    let mut pb = PathBuilder::fill();
    let s = steps.max(4);
    for i in 0..=s {
        let t = i as f32 / s as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        let pt = point(px(cx + r_outer * a.cos()), px(cy + r_outer * a.sin()));
        if i == 0 {
            pb.move_to(pt);
        } else {
            pb.line_to(pt);
        }
    }
    for i in (0..=s).rev() {
        let t = i as f32 / s as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        pb.line_to(point(px(cx + r_inner * a.cos()), px(cy + r_inner * a.sin())));
    }
    pb.close();
    pb.build().ok()
}

/// Renders the visionOS / Destiny-inspired Apple Liquid Glass Radial Command Ring.
/// Appears centered on screen with 6 frosted sectors, live hover highlight, and 1–6 shortcuts.
#[allow(clippy::too_many_arguments)]
pub fn render_radial_ring_overlay(
    active_sector: Option<usize>,
    waiting_count: usize,
    anim_seq: u64,
    reduced_motion: bool,
    on_hover_sector: impl Fn(Option<usize>, &mut Window, &mut App) + 'static + Clone,
    on_select: impl Fn(RadialRingAction, &mut Window, &mut App) + 'static + Clone,
    on_close: impl Fn(&mut Window, &mut App) + 'static + Clone,
) -> AnyElement {
    let ring_d = theme::sf(372.0);
    let r_outer = ring_d * 0.49;
    let r_inner = ring_d * 0.21;
    let r_label = (r_outer + r_inner) * 0.51;
    let ring_bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let ring_bounds_move = ring_bounds.clone();

    let is_light = theme::is_light_theme();
    let scrim = if is_light {
        gpui::rgba(0x0B0C1028)
    } else {
        gpui::rgba(0x05060A72)
    };
    let mut ring_fill = theme::glass_surface();
    ring_fill.a = if is_light { 0.90 } else { 0.88 };
    let mut ring_rim = theme::glass_rim();
    ring_rim.a = if is_light { 0.72 } else { 0.52 };
    let mut sector_div = theme::border_subtle();
    sector_div.a = 0.55;
    let mut active_fill = theme::accent_link();
    active_fill.a = if is_light { 0.20 } else { 0.26 };
    let mut active_rim = theme::accent_link();
    active_rim.a = 0.82;
    let mut waiting_fill = theme::waiting();
    waiting_fill.a = 0.24;
    let mut waiting_rim = theme::waiting();
    waiting_rim.a = 0.85;

    let ring_canvas = canvas(
        move |bounds, _, _| {
            ring_bounds.set(bounds);
        },
        move |bounds: Bounds<Pixels>, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let step = TAU / SECTOR_COUNT as f32;

            // Base frosted Liquid Glass annulus
            if let Some(p) = build_annulus_sector(cx, cy, r_inner, r_outer, 0.0, TAU, 72) {
                window.paint_path(p, ring_fill);
            }
            // Outer & inner hairline glass specular rims
            if let Some(p) = build_annulus_sector(cx, cy, r_outer - 1.4, r_outer, 0.0, TAU, 72) {
                window.paint_path(p, ring_rim);
            }
            if let Some(p) = build_annulus_sector(cx, cy, r_inner, r_inner + 1.2, 0.0, TAU, 48) {
                window.paint_path(p, ring_rim);
            }

            // Highlighted active sector wedge + outer catch-light rim
            if let Some(sel) = active_sector {
                let mid = sector_center_angle(sel);
                let a0 = mid - step * 0.5 + 0.025;
                let a1 = mid + step * 0.5 - 0.025;
                let is_wait = sel == 0 && waiting_count > 0;
                let fill_col = if is_wait { waiting_fill } else { active_fill };
                let rim_col = if is_wait { waiting_rim } else { active_rim };
                if let Some(p) = build_annulus_sector(cx, cy, r_inner + 2.0, r_outer - 2.0, a0, a1, 18)
                {
                    window.paint_path(p, fill_col);
                }
                if let Some(p) = build_annulus_sector(cx, cy, r_outer - 3.0, r_outer, a0, a1, 18) {
                    window.paint_path(p, rim_col);
                }
            }

            // Subtle hairline sector spokes
            for i in 0..SECTOR_COUNT {
                let spoke_a = -FRAC_PI_2 + (i as f32 - 0.5) * step;
                if let Some(p) = build_annulus_sector(
                    cx,
                    cy,
                    r_inner + 6.0,
                    r_outer - 6.0,
                    spoke_a - 0.004,
                    spoke_a + 0.004,
                    2,
                ) {
                    window.paint_path(p, sector_div);
                }
            }
        },
    )
    .size_full();

    let badge_w = theme::sf(98.0);
    let badge_h = theme::sf(54.0);
    let sector_nodes: Vec<AnyElement> = RadialRingAction::ALL
        .iter()
        .enumerate()
        .map(|(idx, &action)| {
            let selected = active_sector == Some(idx);
            let angle = sector_center_angle(idx);
            let bx = ring_d * 0.5 + r_label * angle.cos() - badge_w * 0.5;
            let by = ring_d * 0.5 + r_label * angle.sin() - badge_h * 0.5;
            let is_waiting_hot = matches!(action, RadialRingAction::JumpWaiting) && waiting_count > 0;
            let icon_col = if selected {
                if is_waiting_hot {
                    theme::waiting()
                } else {
                    theme::accent_link()
                }
            } else if is_waiting_hot {
                theme::waiting()
            } else {
                theme::ink_primary()
            };
            let on_sel = on_select.clone();
            let on_hov = on_hover_sector.clone();

            div()
                .id(SharedString::from(format!("radial-sector-{idx}")))
                .absolute()
                .left(px(bx))
                .top(px(by))
                .w(px(badge_w))
                .h(px(badge_h))
                .rounded(theme::s(12.0))
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::s(2.0))
                .on_hover(move |&entered, w, cx| {
                    if entered {
                        on_hov(Some(idx), w, cx);
                    }
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    on_sel(action, w, cx);
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme::s(4.0))
                        .child(icons::icon(action.icon_path(), 15.0, icon_col))
                        .child(
                            div()
                                .px(theme::s(4.5))
                                .py(px(0.5))
                                .rounded(theme::s(4.0))
                                .bg(if selected {
                                    theme::accent_tint()
                                } else {
                                    theme::bg_surface()
                                })
                                .font_family(theme::mono_font_family())
                                .text_size(theme::st(9.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if selected {
                                    theme::accent_link()
                                } else {
                                    theme::ink_muted()
                                })
                                .child(SharedString::from(format!("{}", idx + 1))),
                        ),
                )
                .child(
                    div()
                        .text_size(theme::st(11.5))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if selected {
                            theme::ink_bright()
                        } else {
                            theme::ink_primary()
                        })
                        .whitespace_nowrap()
                        .child(action.title()),
                )
                .child(
                    div()
                        .text_size(theme::st(9.5))
                        .text_color(if is_waiting_hot {
                            theme::waiting()
                        } else {
                            theme::ink_secondary()
                        })
                        .whitespace_nowrap()
                        .child(SharedString::from(action.hint(waiting_count))),
                )
                .into_any_element()
        })
        .collect();

    let hub_d = r_inner * 1.92;
    let hub_xy = (ring_d - hub_d) * 0.5;
    let (hub_title, hub_sub) = match active_sector.and_then(RadialRingAction::from_index) {
        Some(act) => (act.title().to_string(), "Click or Enter".to_string()),
        None => ("Command Ring".to_string(), "1–6 · Flick · Esc".to_string()),
    };

    let on_close_hub = on_close.clone();
    let on_hov_hub = on_hover_sector.clone();
    let center_hub = div()
        .id("radial-ring-hub")
        .absolute()
        .left(px(hub_xy))
        .top(px(hub_xy))
        .w(px(hub_d))
        .h(px(hub_d))
        .rounded_full()
        .bg(theme::bg_elevated())
        .border_1()
        .border_color(theme::glass_rim())
        .shadow(ui::elevation_island())
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme::s(2.0))
        .px(theme::s(10.0))
        .on_hover(move |&entered, w, cx| {
            if entered {
                on_hov_hub(None, w, cx);
            }
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, w, cx| {
            cx.stop_propagation();
            on_close_hub(w, cx);
        })
        .child(
            div()
                .text_size(theme::st(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::ink_bright())
                .whitespace_nowrap()
                .child(SharedString::from(hub_title)),
        )
        .child(
            div()
                .text_size(theme::st(10.0))
                .text_color(theme::ink_secondary())
                .whitespace_nowrap()
                .child(SharedString::from(hub_sub)),
        );

    let on_hov_move = on_hover_sector.clone();
    let dead_zone = r_inner * 0.92;
    let ring_stage = div()
        .id("radial-ring-stage")
        .relative()
        .w(px(ring_d))
        .h(px(ring_d))
        .rounded_full()
        .shadow(ui::elevation_modal())
        .on_mouse_move(move |ev, w, cx| {
            let b = ring_bounds_move.get();
            let bw = f32::from(b.size.width);
            if bw > 10.0 {
                let cx_pt = f32::from(b.origin.x) + bw * 0.5;
                let cy_pt = f32::from(b.origin.y) + f32::from(b.size.height) * 0.5;
                let dx = f32::from(ev.position.x) - cx_pt;
                let dy = f32::from(ev.position.y) - cy_pt;
                let next = sector_for_offset(dx, dy, dead_zone);
                if next != active_sector {
                    on_hov_move(next, w, cx);
                }
            }
        })
        .child(div().absolute().inset_0().child(ring_canvas))
        .children(sector_nodes)
        .child(center_hub);

    let ring_animated: AnyElement = if reduced_motion {
        ring_stage.into_any_element()
    } else {
        ring_stage
            .with_animation(
                SharedString::from(format!("radial-ring-in-{anim_seq}")),
                Animation::new(Duration::from_millis(180))
                    .with_easing(theme::ease_spring_critically_damped),
                |el, d| el.opacity(d).mt(px(theme::sf((1.0 - d) * 14.0))),
            )
            .into_any_element()
    };

    div()
        .id("radial-ring-scrim")
        .absolute()
        .inset_0()
        .bg(scrim)
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            on_close(w, cx);
        })
        .child(ring_animated)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radial_ring_sector_mapping_covers_dead_zone_and_all_six_directions() {
        assert_eq!(sector_for_offset(0.0, 0.0, 40.0), None);
        assert_eq!(sector_for_offset(10.0, -10.0, 40.0), None);
        // Straight up = 0 (Jump Waiting)
        assert_eq!(sector_for_offset(0.0, -120.0, 40.0), Some(0));
        // Top-right = 1 (Mission Control)
        assert_eq!(sector_for_offset(105.0, -60.0, 40.0), Some(1));
        // Bottom-right = 2 (Split / 2x2)
        assert_eq!(sector_for_offset(105.0, 60.0, 40.0), Some(2));
        // Straight down = 3 (New Agent)
        assert_eq!(sector_for_offset(0.0, 120.0, 40.0), Some(3));
        // Bottom-left = 4 (Quick Look)
        assert_eq!(sector_for_offset(-105.0, 60.0, 40.0), Some(4));
        // Top-left = 5 (Command Palette)
        assert_eq!(sector_for_offset(-105.0, -60.0, 40.0), Some(5));
    }
}
