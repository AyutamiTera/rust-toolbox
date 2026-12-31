//! The guide of a mod: its README, in a window over My Mods.
use crate::settings::macro_page::step;
use crate::settings::scrollbar::{scroll_offset, thumb_top, THUMB};
use crate::slate;
use gpui::{
    anchored, canvas, deferred, div, fill, point, prelude::*, px, relative, rgb, rgba, size, AnyElement, App, Bounds,
    BoxShadow, Context, DismissEvent, EventEmitter, FocusHandle, FontWeight, HighlightStyle, InteractiveText,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, ScrollHandle, SharedString,
    StyledText, UnderlineStyle, Window,
};
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    Code,
    Bold,
    Link(String),
}
/// Text without its signs, and which parts look different.
#[derive(Clone, Debug, Default, PartialEq)]
struct Line {
    text: String,
    marks: Vec<(Range<usize>, Mark)>,
}
#[derive(Clone, Debug, PartialEq)]
enum Block {
    Heading(String),
    Text(Line),
    /// What stands before it: a dot or a number.
    Item(Option<String>, Line),
    /// The names of the columns, then the rows.
    Table(Vec<Vec<Line>>),
}

/// Reads `code`, **bold**, [words](link) and <link>.
fn line(source: &str) -> Line {
    let mut out = Line::default();
    let mut rest = source;
    while let Some(sign) = rest.chars().next() {
        let whole = |open: &str, close: &str| {
            let inside = rest.strip_prefix(open)?;
            let end = inside.find(close).filter(|end| *end > 0)?;
            Some((&inside[..end], &inside[end + close.len()..]))
        };
        let start = out.text.len();
        let after = if let Some((code, after)) = whole("`", "`") {
            out.text.push_str(code);
            out.marks.push((start..out.text.len(), Mark::Code));
            Some(after)
        } else if let Some((bold, after)) = whole("**", "**") {
            // Commands in it lose their own look: parts may not overlap.
            out.text.push_str(&line(bold).text);
            out.marks.push((start..out.text.len(), Mark::Bold));
            Some(after)
        } else if let Some((url, after)) = whole("<", ">").filter(|(url, _)| url.starts_with("https://")) {
            out.text.push_str(url.trim_start_matches("https://"));
            out.marks.push((start..out.text.len(), Mark::Link(url.into())));
            Some(after)
        } else if let Some((words, after)) = whole("[", "](") {
            after.split_once(')').map(|(url, after)| {
                out.text.push_str(words);
                // A file of the mod can't be opened from here.
                if url.starts_with("https://") {
                    out.marks.push((start..out.text.len(), Mark::Link(url.into())));
                }
                after
            })
        } else {
            None
        };
        rest = after.unwrap_or_else(|| {
            out.text.push(sign);
            &rest[sign.len_utf8()..]
        });
    }
    out
}
/// Everything below the title.
fn blocks(source: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut open = false;
    for row in source.lines() {
        let row = row.trim();
        let number = row.split_once(". ").filter(|(number, _)| number.parse::<u32>().is_ok());
        if row.is_empty() || row.starts_with("# ") {
            open = false;
        } else if let Some(text) = row.strip_prefix("## ") {
            out.push(Block::Heading(text.into()));
            open = false;
        } else if let Some(text) = row.strip_prefix("- ") {
            out.push(Block::Item(None, line(text)));
            open = false;
        } else if let Some((number, text)) = number {
            out.push(Block::Item(Some(number.into()), line(text)));
            open = false;
        } else if let Some(cells) = row.strip_prefix('|') {
            let cells: Vec<&str> = cells.trim_end_matches('|').split('|').map(str::trim).collect();
            if cells.iter().all(|cell| cell.starts_with("---")) {
                continue;
            }
            let cells = cells.into_iter().map(line).collect();
            match out.last_mut() {
                Some(Block::Table(rows)) if open => rows.push(cells),
                _ => out.push(Block::Table(vec![cells])),
            }
            open = true;
        } else if let Some(Block::Text(before)) = out.last_mut().filter(|_| open) {
            let more = line(row);
            let at = before.text.len() + 1;
            before.text = format!("{} {}", before.text, more.text);
            before.marks.extend(more.marks.into_iter().map(|(part, mark)| (part.start + at..part.end + at, mark)));
        } else {
            out.push(Block::Text(line(row)));
            open = true;
        }
    }
    out
}
fn words(id: impl Into<SharedString>, line: &Line) -> InteractiveText {
    let marks: Vec<_> = line
        .marks
        .iter()
        .map(|(part, mark)| {
            let look = match mark {
                Mark::Code => HighlightStyle {
                    color: Some(rgb(slate::ink()).into()),
                    background_color: Some(slate::alpha(slate::ink(), 0.08)),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                },
                Mark::Bold => HighlightStyle {
                    color: Some(rgb(slate::ink()).into()),
                    font_weight: Some(FontWeight::BOLD),
                    ..Default::default()
                },
                Mark::Link(_) => HighlightStyle {
                    color: Some(rgb(slate::rust()).into()),
                    underline: Some(UnderlineStyle { thickness: px(1.), ..Default::default() }),
                    ..Default::default()
                },
            };
            (part.clone(), look)
        })
        .collect();
    let (parts, links): (Vec<_>, Vec<_>) = line
        .marks
        .iter()
        .filter_map(|(part, mark)| if let Mark::Link(url) = mark { Some((part.clone(), url.clone())) } else { None })
        .unzip();
    let text = StyledText::new(line.text.clone()).with_highlights(marks);
    InteractiveText::new(id.into(), text).on_click(parts, move |at, _, cx: &mut App| cx.open_url(&links[at]))
}

pub(super) struct Guide {
    title: String,
    focus: FocusHandle,
    /// What had the keyboard before; none until the window is drawn.
    before: Option<Option<FocusHandle>>,
    blocks: Vec<Block>,
    scroll: ScrollHandle,
    /// Where on the scroll button the mouse holds it.
    grab: Option<Pixels>,
}
impl Guide {
    #[cfg(all(test, feature = "ui-verify"))]
    pub(super) fn title(&self) -> &str {
        &self.title
    }
    #[cfg(all(test, feature = "ui-verify"))]
    pub(super) fn scrolled(&self) -> (Pixels, Pixels) {
        (-self.scroll.offset().y, self.scroll.max_offset().y)
    }
    /// Nothing if the mod has no guide.
    pub(super) fn of(id: &str, title: &str, cx: &App) -> Option<Self> {
        Some(Self {
            title: title.into(),
            focus: cx.focus_handle(),
            before: None,
            blocks: blocks(toolbox_native::mod_store::guide(id)?),
            scroll: ScrollHandle::new(),
            grab: None,
        })
    }
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take().flatten() {
            before.focus(window, cx);
        }
        cx.emit(DismissEvent);
    }
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.scroll.bounds().size.height;
        let down = match event.keystroke.key.as_str() {
            "escape" => {
                self.close(window, cx);
                px(0.)
            }
            "tab" => {
                step(&self.focus, event.keystroke.modifiers.shift, window, cx);
                px(0.)
            }
            "down" => px(60.),
            "up" => px(-60.),
            "pagedown" => page,
            "pageup" => -page,
            "end" => self.scroll.max_offset().y,
            "home" => -self.scroll.max_offset().y,
            _ => return,
        };
        let to = (self.scroll.offset().y - down).clamp(-self.scroll.max_offset().y, px(0.));
        self.scroll.set_offset(point(px(0.), to));
        cx.stop_propagation();
        cx.notify();
    }
    fn drag(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some(grab) = self.grab else { return };
        let bounds = self.scroll.bounds();
        let top = (y - bounds.top() - grab).into();
        let offset = scroll_offset(bounds.size.height.into(), top, self.scroll.max_offset().y.into());
        self.scroll.set_offset(point(px(0.), px(offset)));
        cx.notify();
    }
    fn page(&self) -> Vec<AnyElement> {
        let small = || div().text_size(px(13.)).line_height(px(19.)).text_color(rgb(slate::muted()));
        let mut page = Vec::new();
        for (at, block) in self.blocks.iter().enumerate() {
            let id = |part: usize| format!("guide-{at}-{part}");
            page.push(match block {
                Block::Heading(text) => {
                    let hint = text == "Commands" && matches!(self.blocks.get(at + 1), Some(Block::Table(_)));
                    div()
                        .mt(px(26.))
                        .mb(px(4.))
                        .child(
                            div().text_size(px(19.)).line_height(px(27.)).font_weight(FontWeight::BOLD).text_color(rgb(slate::ink())).child(text.clone()),
                        )
                        .when(hint, |d| d.child(small().child("Type these in the game's chat. Nobody else sees them.")))
                        .into_any_element()
                }
                Block::Text(line) => div().mt(px(10.)).child(words(id(0), line)).into_any_element(),
                Block::Item(number, line) => div()
                    .mt(px(8.))
                    .flex()
                    .gap(px(10.))
                    .child(match number {
                        Some(number) => div()
                            .w(px(22.))
                            .flex_shrink_0()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(slate::rust()))
                            .child(format!("{number}.")),
                        None => div().w(px(22.)).flex_shrink_0().text_center().text_color(rgb(slate::rust())).child("•"),
                    })
                    .child(div().flex_1().min_w_0().child(words(id(0), line)))
                    .into_any_element(),
                Block::Table(rows) => {
                    let mut table = div()
                        .mt(px(12.))
                        .rounded(px(13.))
                        .border_1()
                        .border_color(rgb(slate::rule()))
                        .overflow_hidden();
                    for (row, cells) in rows.iter().enumerate() {
                        let mut across = div()
                            .px(px(16.))
                            .py(px(if row == 0 { 8. } else { 10. }))
                            .flex()
                            .gap(px(18.))
                            .when(row == 0, |d| {
                                d.bg(slate::alpha(slate::ink(), 0.05))
                                    .text_size(px(13.))
                                    .line_height(px(19.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(slate::muted()))
                            })
                            .when(row > 0, |d| d.border_t_1().border_color(slate::hairline()));
                        for (column, cell) in cells.iter().enumerate() {
                            across = across.child(
                                div()
                                    .min_w_0()
                                    .when(column == 0, |d| d.w(relative(0.36)).flex_shrink_0())
                                    .when(column > 0, |d| d.flex_1())
                                    .child(words(id(row * 10 + column), cell)),
                            );
                        }
                        table = table.child(across);
                    }
                    table.into_any_element()
                }
            });
        }
        page
    }
}
impl EventEmitter<DismissEvent> for Guide {}
impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.before.is_none() {
            self.before = Some(window.focused(cx));
            self.focus.focus(window, cx);
        }
        let screen = window.viewport_size();
        let scroll = self.scroll.clone();
        // Only there when the guide is longer than the page.
        let rail = div()
            .debug_selector(|| "guide-scrollbar".into())
            .id("guide-scrollbar")
            .w(px(16.))
            .flex_shrink_0()
            .cursor_pointer()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let (max, height) = (f32::from(scroll.max_offset().y), f32::from(bounds.size.height));
                        if max <= 0. || height <= THUMB {
                            return;
                        }
                        let top = thumb_top(height, scroll.offset().y.into(), max);
                        let x = bounds.center().x;
                        let track = Bounds::new(point(x - px(1.), bounds.top()), size(px(2.), bounds.size.height));
                        let thumb = Bounds::new(point(x - px(4.), bounds.top() + px(top)), size(px(8.), px(THUMB)));
                        window.paint_quad(fill(track, slate::hairline()).corner_radii(px(1.)));
                        window.paint_quad(fill(thumb, rgb(slate::off())).corner_radii(px(4.)));
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    let bounds = view.scroll.bounds();
                    let max = f32::from(view.scroll.max_offset().y);
                    if max <= 0. || bounds.size.height <= px(THUMB) {
                        return;
                    }
                    let top = thumb_top(bounds.size.height.into(), view.scroll.offset().y.into(), max);
                    let grab = event.position.y - bounds.top() - px(top);
                    let held = (px(0.)..=px(THUMB)).contains(&grab);
                    view.grab = Some(if held { grab } else { px(THUMB / 2.) });
                    view.drag(event.position.y, cx);
                    cx.stop_propagation();
                }),
            );
        let head = div()
            .flex()
            .flex_shrink_0()
            .items_start()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(24.))
                            .line_height(px(32.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(slate::ink()))
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .text_color(rgb(slate::muted()))
                            .child("Guide and commands"),
                    ),
            )
            .child(
                slate::icon_button("guide-close", "close", 17., slate::wash())
                    .tooltip(crate::meter_tooltip::text("Close"))
                    .on_click(cx.listener(|view, _, window, cx| view.close(window, cx))),
            );
        let body = div()
            .min_h_0()
            .flex()
            .gap(px(8.))
            // The scroll button is in the edge of the card.
            .mr(px(-16.))
            .child(
                div()
                    .id("guide-scroll")
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    // The button beside it has to follow the wheel.
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(
                        div()
                            .w_full()
                            .pb(px(4.))
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .text_color(rgb(slate::copy()))
                            .children(self.page()),
                    ),
            )
            .child(rail);
        // Held, the scroll button follows the mouse over the card and beside it.
        let follow = |view: &mut Self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>| {
            if event.dragging() {
                view.drag(event.position.y, cx);
            }
        };
        let card = div()
            .debug_selector(|| "guide-dialog".into())
            .occlude()
            .w(px(720.).min(screen.width - px(32.)))
            .max_h(screen.height - px(64.))
            .p(px(28.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(20.))
            .bg(rgb(slate::ivory()))
            .shadow(vec![BoxShadow {
                color: rgba(0x15131250).into(),
                offset: point(px(0.), px(24.)),
                blur_radius: px(90.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(head)
            .child(body)
            .on_mouse_move(cx.listener(follow))
            .on_mouse_up(MouseButton::Left, cx.listener(|view, _, _, _| view.grab = None))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|view, _, _, _| view.grab = None));
        let scrim = div()
            .id("guide-scrim")
            .track_focus(&self.focus)
            .occlude()
            .w(screen.width)
            .h(screen.height)
            .rounded(px(if window.is_maximized() { 0. } else { 14. }))
            .bg(rgba(slate::scrim()))
            .flex()
            .items_center()
            .justify_center()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(follow))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    view.close(window, cx);
                    window.prevent_default();
                }),
            )
            .child(card);
        deferred(anchored().position(point(px(0.), px(0.))).child(scrim)).with_priority(1)
    }
}

#[cfg(test)]

mod tests {
    use super::*;

    #[test]
    fn signs_become_looks_and_loose_signs_stay() {
        let read = line("Type `/8 ab`, **not `x`** <https://a.b/c> or [him](https://d.e). See [LICENSE](LICENSE), 1 < 2 [item link]");
        assert_eq!(read.text, "Type /8 ab, not x a.b/c or him. See LICENSE, 1 < 2 [item link]");
        let parts: Vec<_> = read.marks.iter().map(|(part, mark)| (&read.text[part.clone()], mark.clone())).collect();
        assert_eq!(parts, [
            ("/8 ab", Mark::Code),
            ("not x", Mark::Bold),
            ("a.b/c", Mark::Link("https://a.b/c".into())),
            ("him", Mark::Link("https://d.e".into())),
        ]);
    }
    #[test]
    fn every_mod_has_a_guide_that_reads_well() {
        for id in toolbox_native::mod_store::mod_ids() {
            let source = toolbox_native::mod_store::guide(id).unwrap_or_else(|| panic!("{id} has no guide"));
            assert!(source.starts_with("# "), "{id}");
            let blocks = blocks(source);
            assert!(matches!(blocks[0], Block::Text(_)), "{id} starts with what it does");
            assert!(source.contains("ommands\n") || source.contains("| Type this |"), "{id} says which commands it has");
            for block in &blocks {
                let lines: Vec<&Line> = match block {
                    Block::Heading(_) => continue,
                    Block::Text(line) | Block::Item(_, line) => vec![line],
                    Block::Table(rows) => {
                        assert!(rows.len() > 1 && rows.iter().all(|row| row.len() == 2), "{id}: {rows:?}");
                        rows.iter().flatten().collect()
                    }
                };
                for line in lines {
                    assert!(!line.text.is_empty() && !line.text.contains("**") && !line.text.contains('`'), "{id}: {}", line.text);
                    assert!(!line.text.starts_with('#') && !line.text.contains("]("), "{id}: {}", line.text);
                }
            }
        }
    }
}
