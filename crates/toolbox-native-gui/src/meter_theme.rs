//! Shared colors and small widgets for the Shinra Meter windows.
//! The palette matches the launcher, so both apps read as one product.
//! The main color, player colors, metric colors and the window background are user settings.
use gpui::{div, prelude::*, px, rgb, rgba, svg};
use std::sync::atomic::{AtomicU32, Ordering};

pub const INK: u32 = 0xf4f6f9;
pub const MUTED: u32 = 0xc3cbd6;
pub const FAINT: u32 = 0x9aa4b1;
pub const GOOD: u32 = 0x6cdda6;
pub const WARN: u32 = 0xefcb91;
pub const BAD: u32 = 0xff9eaa;
/// Opaque surface for windows that are regular dialogs, such as settings.
pub const SURFACE: u32 = 0x121519;

/// The main color, which the player can pick.
static ACCENT: AtomicU32 = AtomicU32::new(0xf4a479);
pub fn accent() -> u32 {
    ACCENT.load(Ordering::Relaxed)
}
/// Text and pictures on top of the main color.
pub fn on_accent() -> u32 {
    const DARK: u32 = 0x2b180d;
    let accent = accent();
    if contrast(accent, DARK) >= contrast(accent, 0xffffff) { DARK } else { 0xffffff }
}
/// Uses this main color (0xAARRGGBB) in every Shinra window from now on.
pub fn use_accent(picked: u32, cx: &mut gpui::App) {
    let accent = readable(picked & 0xffffff);
    if ACCENT.swap(accent, Ordering::Relaxed) != accent {
        cx.refresh_windows();
    }
}
/// Dark colors get lighter until they can be seen on the dark windows.
fn readable(color: u32) -> u32 {
    (0..=20).map(|step| lighter(color, step as f32 / 20.)).find(|color| contrast(*color, SURFACE) >= 4.).unwrap_or(INK)
}
fn channels(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (color >> shift & 0xff) as f32)
}
/// Mixed with this much white.
fn lighter(color: u32, white: f32) -> u32 {
    channels(color).into_iter().fold(0, |all, part| all << 8 | (part + (255. - part) * white).round() as u32)
}
/// How well two colors stand apart, from 1 to 21 (WCAG).
fn contrast(a: u32, b: u32) -> f32 {
    let light = |color| {
        let [r, g, b] = channels(color).map(|part| {
            let part = part / 255.;
            if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// An RGB color (0xRRGGBB) at the given opacity.
pub fn alpha(color: u32, opacity: f32) -> gpui::Rgba {
    rgba(color << 8 | (opacity.clamp(0., 1.) * 255.).round() as u32)
}

/// A line icon from the launcher set (close, chevron-down, warning…).
pub fn glyph(name: &str, size: f32, tint: u32) -> gpui::Svg {
    svg()
        .path(format!("launcher/{name}.svg"))
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(tint))
}

/// The visual part of an on/off switch.
pub fn switch(on: bool, s: f32) -> gpui::Div {
    div()
        .w(px(36. * s))
        .h(px(20. * s))
        .flex_shrink_0()
        .px(px(3. * s))
        .flex()
        .items_center()
        .rounded_full()
        .when(on, |track| track.justify_end())
        .bg(if on { alpha(accent(), 1.) } else { alpha(0xced5df, 0.35) })
        .child(
            div()
                .size(px(14. * s))
                .rounded_full()
                .bg(rgb(if on { on_accent() } else { INK })),
        )
}

/// A square, borderless icon button with a soft hover.
pub fn icon_button(id: impl Into<gpui::ElementId>, s: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(30. * s))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7. * s))
        .cursor_pointer()
        .hover(|style| style.bg(alpha(0xffffff, 0.1)))
}

/// The close button in a window's title bar.
pub fn close_button(id: impl Into<gpui::ElementId>, s: f32) -> gpui::Stateful<gpui::Div> {
    icon_button(id, s).child(glyph("close", 15. * s, MUTED))
}

/// A small rounded label, such as "Upload" or "Enraged · 28 s".
pub fn chip(fill: gpui::Rgba, ink: u32, s: f32) -> gpui::Div {
    div()
        .h(px(22. * s))
        .px(px(8. * s))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(5. * s))
        .rounded_full()
        .bg(fill)
        .text_size(px(12. * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(ink))
}

/// A text button tinted with the accent color.
pub fn accent_button(id: impl Into<gpui::ElementId>, s: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(30. * s))
        .px(px(10. * s))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6. * s))
        .rounded(px(7. * s))
        .cursor_pointer()
        .text_size(px(12.5 * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(accent()))
        .bg(alpha(accent(), 0.12))
        .hover(|style| style.bg(alpha(accent(), 0.22)))
}

/// A quiet text button with a hairline border.
pub fn quiet_button(id: impl Into<gpui::ElementId>, s: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(32. * s))
        .px(px(12. * s))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(7. * s))
        .rounded(px(8. * s))
        .cursor_pointer()
        .border_1()
        .border_color(alpha(0xffffff, 0.12))
        .bg(alpha(0xffffff, 0.06))
        .text_size(px(13. * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(INK))
        .hover(|style| style.bg(alpha(accent(), 0.16)).border_color(alpha(accent(), 0.6)))
}

/// The one filled button of a window, such as Save.
pub fn primary_button(id: impl Into<gpui::ElementId>, s: f32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(34. * s))
        .px(px(16. * s))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(7. * s))
        .rounded(px(8. * s))
        .cursor_pointer()
        .bg(rgb(accent()))
        .text_size(px(13. * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(on_accent()))
        .hover(|style| style.bg(rgb(lighter(accent(), 0.2))))
}

/// One option of a segmented control.
pub fn segment(
    id: impl Into<gpui::ElementId>,
    selected: bool,
    s: f32,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .h(px(28. * s))
        .px(px(10. * s))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6. * s))
        .rounded(px(7. * s))
        .cursor_pointer()
        .text_size(px(12.5 * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(if selected { INK } else { MUTED }))
        .when(selected, |d| d.bg(alpha(accent(), 0.2)))
        .when(!selected, |d| d.hover(|style| style.bg(alpha(0xffffff, 0.06))))
}

/// The frame around a row of segments.
pub fn segments(s: f32) -> gpui::Div {
    div()
        .flex()
        .flex_shrink_0()
        .p(px(3. * s))
        .gap(px(2. * s))
        .rounded(px(10. * s))
        .border_1()
        .border_color(alpha(0xffffff, 0.12))
}

/// A muted section label, such as "Behavior".
pub fn group_label(text: &'static str, s: f32) -> gpui::Div {
    div()
        .text_size(px(12. * s))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(FAINT))
        .child(text)
}

/// The outlined box around a text input.
pub fn field_box(s: f32) -> gpui::Div {
    div()
        .h(px(32. * s))
        .min_w_0()
        .overflow_hidden()
        .px(px(10. * s))
        .flex()
        .items_center()
        .rounded(px(7. * s))
        .border_1()
        .border_color(alpha(0xffffff, 0.12))
        .bg(alpha(0xffffff, 0.03))
}

/// A window's own title bar: drag to move, with a close button on the right.
pub fn title_bar(
    close_id: &'static str,
    title: impl Into<gpui::SharedString>,
    s: f32,
) -> gpui::Div {
    div()
        .h(px(40. * s))
        .flex_shrink_0()
        .pl(px(14. * s))
        .pr(px(6. * s))
        .flex()
        .items_center()
        .gap(px(10. * s))
        .border_b_1()
        .border_color(alpha(0xffffff, 0.08))
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            let _ = crate::meter_window::start_drag(window);
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13. * s))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(INK))
                .child(title.into()),
        )
        .child(
            close_button(close_id, s)
                .size(px(32. * s))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, window, _| window.remove_window()),
        )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_main_color_can_be_seen() {
        assert_eq!(readable(0xf4a479), 0xf4a479, "The usual one stays as it is");
        assert_eq!(readable(0x20b2aa), 0x20b2aa);
        for color in [0, 0xff, 0x800000, 0x222222, 0x4b0082, 0xffffff] {
            assert!(contrast(readable(color), SURFACE) >= 4., "{color:06x}");
        }
    }
}
