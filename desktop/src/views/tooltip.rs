use gpui::{div, prelude::*, px, AnyView, App, Context, SharedString, Window};

use crate::theme;

/// Formats a cross-platform shortcut string into native macOS symbols (`⌘`, `⇧`, `⌥`, `⌃`)
/// when `is_macos` is true, and preserves familiar `Ctrl+...` notation on Linux/Windows.
pub fn format_shortcut_for_platform(shortcut: &str, is_macos: bool) -> String {
    if !is_macos {
        return shortcut.to_string();
    }
    let trimmed = shortcut.trim();
    if trimmed.contains('⌘') || trimmed.contains('⌃') {
        return trimmed.to_string();
    }
    // Preserve multi-chord separators cleanly (e.g., "Ctrl+Shift+D · Alt+Shift+N")
    if trimmed.contains(" · ") {
        return trimmed
            .split(" · ")
            .map(|part| format_shortcut_for_platform(part, true))
            .collect::<Vec<_>>()
            .join(" · ");
    }
    match trimmed {
        "Ctrl+Shift+N" => return "⌘N".to_string(),
        "Ctrl+Shift+W" | "Ctrl+W" => return "⌘W".to_string(),
        "Ctrl+Shift+B" => return "⌘B".to_string(),
        "Ctrl+Shift+C" => return "⌘C".to_string(),
        "Ctrl+Tab" => return "⌃Tab".to_string(),
        "Ctrl+Shift+Tab" => return "⌃⇧Tab".to_string(),
        "F11" => return "⌃⌘F".to_string(),
        "Enter" => return "Return".to_string(),
        _ => {}
    }

    let mut control = false;
    let mut cmd = false;
    let mut alt = false;
    let mut shift = false;
    let mut rest = Vec::new();
    for part in trimmed.split('+') {
        match part.trim() {
            "Control" => control = true,
            "Ctrl" | "Cmd" => cmd = true,
            "Alt" | "Option" => alt = true,
            "Shift" => shift = true,
            other if !other.is_empty() => rest.push(other),
            _ => {}
        }
    }
    let key = rest.join("+");
    // macOS HIG modifier display order: ⌃ ⌥ ⇧ ⌘
    let mut out = String::new();
    if control {
        out.push('⌃');
    }
    if alt {
        out.push('⌥');
    }
    if shift {
        out.push('⇧');
    }
    if cmd {
        out.push('⌘');
    }
    out.push_str(&key);
    out
}

pub fn format_shortcut(shortcut: &str) -> String {
    format_shortcut_for_platform(shortcut, cfg!(target_os = "macos"))
}

struct TooltipView {
    label: SharedString,
    shortcut: Option<SharedString>,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(theme::s(8.0))
            .py(theme::s(4.0))
            .rounded(theme::s(6.0))
            .bg(theme::bg_surface())
            .border_1()
            .border_color(theme::border_widget())
            .shadow(crate::views::ui::elevation_card())
            .flex()
            .items_center()
            .gap(theme::s(8.0))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(theme::st(11.0))
                    .text_color(theme::ink_bright())
                    .child(self.label.clone()),
            )
            .when_some(self.shortcut.clone(), |el, keys| {
                el.child(
                    div()
                        .px(theme::s(4.5))
                        .py(px(1.0))
                        .rounded(theme::s(4.0))
                        .bg(theme::bg_canvas())
                        .border_1()
                        .border_color(theme::border_strong())
                        .whitespace_nowrap()
                        .font_family(theme::mono_font_family())
                        .text_size(theme::st(10.5))
                        .text_color(theme::ink_secondary())
                        .child(keys),
                )
            })
    }
}

/// Builds a GPUI hover tooltip closure with label and optional platform-formatted shortcut badge.
pub fn tip(
    label: impl Into<SharedString>,
    shortcut: Option<&'static str>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    let formatted: Option<SharedString> = shortcut.map(|s| SharedString::from(format_shortcut(s)));
    move |_window, cx| {
        let lbl = label.clone();
        let sc = formatted.clone();
        cx.new(|_| TooltipView {
            label: lbl,
            shortcut: sc,
        })
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_shortcuts_natively_for_macos_and_preserves_non_macos() {
        assert_eq!(format_shortcut_for_platform("Ctrl+Shift+P", true), "⇧⌘P");
        assert_eq!(format_shortcut_for_platform("Ctrl+Shift+N", true), "⌘N");
        assert_eq!(format_shortcut_for_platform("Ctrl+Shift+W", true), "⌘W");
        assert_eq!(format_shortcut_for_platform("Ctrl+Shift+C", true), "⌘C");
        assert_eq!(format_shortcut_for_platform("Cmd+C", true), "⌘C");
        assert_eq!(format_shortcut_for_platform("Control+C", true), "⌃C");
        assert_eq!(format_shortcut_for_platform("⌃C", true), "⌃C");
        assert_eq!(format_shortcut_for_platform("Ctrl+,", true), "⌘,");
        assert_eq!(format_shortcut_for_platform("Ctrl+\\", true), "⌘\\");
        assert_eq!(format_shortcut_for_platform("Ctrl+Tab", true), "⌃Tab");
        assert_eq!(format_shortcut_for_platform("F11", true), "⌃⌘F");
        assert_eq!(format_shortcut_for_platform("⇧⌘P", true), "⇧⌘P");
        assert_eq!(format_shortcut_for_platform("Ctrl+Shift+P", false), "Ctrl+Shift+P");
    }
}
