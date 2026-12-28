//! Broker Checker's window: what is wanted at the top, and the listings that fit below it.
use crate::{
    overlay::{native, Handle},
    slate,
    text_field::{TextEvent, TextField},
};
use gpui::{prelude::*, *};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
    time::Duration,
};
use toolbox_native::broker_checker::{amount, gold, minimum, saved_filters, Filter, Order, Row, Screen, Status, View, GROUPS, VARIANTS};

/// How high a listing is. All are the same, so that only the ones in view are drawn.
const ROW: f32 = 66.;
const LIST_WIDTH: f32 = 330.;
/// The columns: page, item, effect, stats, price.
const COLUMNS: [(&str, f32); 5] = [("PAGE / ROW", 0.), ("ITEM AND SELLER", 1.15), ("EFFECT", 0.8), ("STATS", 1.25), ("BID / BUYOUT", 0.)];
const PAGE_WIDTH: f32 = 96.;
const PRICE_WIDTH: f32 = 130.;
const SORTS: [(&str, &str, &str); 3] = [("", "By page", "sort-page"), ("cheap", "Cheapest", "sort-cheap"), ("dear", "Dearest", "sort-dear")];
const GROUP_IDS: [&str; 4] = ["group-weapon", "group-chest", "group-hands", "group-feet"];

/// The boxes that open a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Kind,
    Variant,
    Effect,
    /// The first stat, or the second.
    Stat(usize),
}
impl Pick {
    const ALL: [Self; 5] = [Self::Kind, Self::Variant, Self::Effect, Self::Stat(0), Self::Stat(1)];

    fn id(self) -> &'static str {
        match self {
            Self::Kind => "pick-type",
            Self::Variant => "pick-variant",
            Self::Effect => "pick-effect",
            Self::Stat(0) => "pick-stat-1",
            Self::Stat(_) => "pick-stat-2",
        }
    }
    /// The choice that takes everything.
    fn any(self) -> &'static str {
        match self {
            Self::Kind => "All types",
            Self::Variant => "Any variant",
            Self::Effect => "Any effect",
            Self::Stat(_) => "Any stat",
        }
    }
    fn of(self, filter: &Filter) -> &String {
        match self {
            Self::Kind => &filter.kind,
            Self::Variant => &filter.variant,
            Self::Effect => &filter.effect,
            Self::Stat(0) => &filter.a,
            Self::Stat(_) => &filter.b,
        }
    }
    fn set(self, filter: &mut Filter, value: String) {
        match self {
            Self::Kind => filter.kind = value,
            Self::Variant => filter.variant = value,
            Self::Effect => filter.effect = value,
            // Another stat has other numbers.
            Self::Stat(0) => (filter.a, filter.min_a) = (value, String::new()),
            Self::Stat(_) => (filter.b, filter.min_b) = (value, String::new()),
        }
    }
}
/// What was seen in one of the four lists since it was last cleared, with the game's colors.
#[derive(Default)]
struct Seen {
    effects: BTreeMap<String, String>,
    /// Name, then value (as bits, which sort like the values because none is negative) to color.
    stats: BTreeMap<String, BTreeMap<u64, String>>,
}
impl Seen {
    fn color(&self, pick: Pick, name: &str) -> Option<&str> {
        match pick {
            Pick::Effect => self.effects.get(name).map(String::as_str),
            Pick::Stat(_) => {
                let colors: BTreeSet<_> = self.stats.get(name)?.values().collect();
                (colors.len() == 1).then(|| colors.into_iter().next().map(String::as_str)).flatten()
            }
            _ => None,
        }
    }
}
struct Menu {
    of: Pick,
    /// The first is empty and takes everything.
    choices: Vec<String>,
    active: usize,
}

pub struct BrokerWindow {
    screen: Arc<Screen>,
    native: Option<Handle>,
    view: Arc<View>,
    group: usize,
    filters: [Filter; 4],
    seen: [Seen; 4],
    /// The search the list was last changed for.
    shown_search: u64,
    /// The `bc` that was last answered.
    times: u64,
    pinned: bool,
    minimums: [Entity<TextField>; 2],
    menu: Option<Menu>,
    menu_focus: FocusHandle,
    menu_scroll: ScrollHandle,
    /// Where the box of the open list is.
    menu_box: Bounds<Pixels>,
    box_focus: [FocusHandle; 5],
    focus: FocusHandle,
    list: UniformListScrollHandle,
    save_failed: Option<String>,
    unsaved: bool,
    save_soon: Task<()>,
    _watching: Vec<Subscription>,
}

/// A color of the game that can be read on the window. The game shows them on black.
fn readable(color: &str) -> Option<Hsla> {
    let color = u32::from_str_radix(color.strip_prefix('#')?, 16).ok()?;
    let light = |color: u32| {
        let part = |shift: u32| {
            let part = (color >> shift & 0xff) as f32 / 255.;
            if part <= 0.03928 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let back = light(slate::ivory());
    let end = if slate::is_dark() { 255. } else { 0. };
    let mixed = |step: u32| {
        let part = |shift: u32| {
            let part = (color >> shift & 0xff) as f32;
            ((part + (end - part) * step as f32 / 20.) as u32) << shift
        };
        part(16) | part(8) | part(0)
    };
    let clear = |color: &u32| {
        let (a, b) = (light(*color), back);
        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5
    };
    let color = (0..=20).map(mixed).find(clear).unwrap_or_else(slate::ink);
    Some(rgb(color).into())
}

impl BrokerWindow {
    pub fn open(screen: Arc<Screen>, over_game: bool, cx: &mut App) -> anyhow::Result<WindowHandle<Self>> {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1130.), px(670.)), cx))),
            titlebar: None,
            window_min_size: Some(size(px(870.), px(490.))),
            show: false,
            focus: false,
            ..Default::default()
        };
        let handle = cx.open_window(options, |window, cx| {
            window.set_window_title("Broker Checker");
            let native = native::handle(window).filter(|_| over_game);
            cx.new(|cx| Self::new(screen, native, window, cx))
        })?;
        if over_game {
            // The keyboard stays with the game.
            handle.update(cx, |view, _, _| view.native.iter().for_each(|native| native.show(true, false)))?;
        }
        Ok(handle)
    }
    fn new(screen: Arc<Screen>, native: Option<Handle>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (group, filters) = saved_filters(&screen.settings.data_shared());
        let minimums = [0, 1].map(|_| cx.new(|cx| TextField::new("0", cx).at_most(12)));
        let menu_focus = cx.focus_handle();
        let mut watching: Vec<_> = minimums
            .iter()
            .enumerate()
            .map(|(at, field)| {
                cx.subscribe_in(field, window, move |this, _, event, window, cx| match event {
                    TextEvent::Changed(text) => this.set_minimum(at, text, cx),
                    TextEvent::Submit | TextEvent::Cancel => this.focus.focus(window, cx),
                })
            })
            .collect();
        watching.push(cx.on_blur(&menu_focus, window, |this, _, cx| this.close_menu(cx)));
        watching.push(cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.close_menu(cx);
            }
        }));
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = view.update(cx, |this, _| {
                this.save();
                this.screen.close();
            });
            true
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            screen,
            native,
            view: Arc::default(),
            group,
            filters,
            seen: Default::default(),
            shown_search: 0,
            times: 0,
            pinned: false,
            minimums,
            menu: None,
            menu_focus,
            menu_scroll: ScrollHandle::new(),
            menu_box: Bounds::default(),
            box_focus: Pick::ALL.map(|_| cx.focus_handle()),
            focus,
            list: UniformListScrollHandle::new(),
            save_failed: None,
            unsaved: false,
            save_soon: Task::ready(()),
            _watching: watching,
        };
        this.show_minimums(cx);
        this.refresh(window, cx);
        this
    }
    fn filter(&self) -> &Filter {
        &self.filters[self.group]
    }
    /// The mod has news.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.screen.view();
        if !Arc::ptr_eq(&view, &self.view) {
            self.learn(&view);
            self.view = view;
            self.show_new_search(cx);
        }
        if self.view.times != self.times {
            // `bc` brings it to the front, also when it was put behind the game.
            let again = self.times != 0;
            self.times = self.view.times;
            self.pin(true);
            if let Some(native) = self.native.filter(|_| again) {
                if native.rect().is_none_or(|rect| rect.w <= 0) {
                    window.activate_window();
                }
                native.show(true, false);
            }
        }
        cx.notify();
    }
    fn learn(&mut self, view: &View) {
        for row in &view.rows {
            let Some(group) = GROUPS.iter().position(|group| *group == row.group) else { continue };
            let seen = &mut self.seen[group];
            if !row.effect.is_empty() {
                seen.effects.insert(row.effect.clone(), row.effect_color.clone());
            }
            for stat in row.stats.iter().flatten() {
                seen.stats.entry(stat.name.clone()).or_default().insert(stat.value.max(0.).to_bits(), stat.color.clone());
            }
        }
    }
    /// Shows the list a new search belongs to, once, when its first listings come in.
    fn show_new_search(&mut self, cx: &mut Context<Self>) {
        let search = self.view.search;
        if search == 0 || search == self.shown_search {
            return;
        }
        let group_of = |row: &Row| GROUPS.iter().position(|group| *group == row.group);
        let Some(group) = self.view.rows.iter().filter(|row| row.search == search).find_map(group_of) else { return };
        self.shown_search = search;
        self.group = group;
        let kind = &self.filters[group].kind;
        if !self.view.rows.iter().any(|row| row.search == search && row.kind == *kind) {
            self.filters[group].kind.clear();
        }
        self.show_minimums(cx);
        self.changed(cx);
    }
    fn pin(&mut self, on: bool) {
        self.pinned = on;
        if let Some(native) = self.native {
            native.raise(on);
        }
    }

    // What is wanted.
    fn change(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        change(&mut self.filters[self.group]);
        self.show_minimums(cx);
        self.changed(cx);
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.unsaved = true;
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        // Not for every letter.
        self.save_soon = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = this.update(cx, |this, cx| {
                this.save();
                cx.notify();
            });
        });
        cx.notify();
    }
    fn save(&mut self) {
        if std::mem::take(&mut self.unsaved) {
            self.save_failed = self.screen.save(self.group, &self.filters).err().map(|error| format!("Your choices weren't saved: {error:#}"));
        }
    }
    fn show_minimums(&mut self, cx: &mut Context<Self>) {
        let filter = self.filter();
        let texts = [filter.min_a.clone(), filter.min_b.clone()];
        for (field, text) in self.minimums.iter().zip(texts) {
            if field.read(cx).text != text {
                field.update(cx, |field, cx| field.set_text(text, cx));
            }
        }
    }
    fn set_minimum(&mut self, at: usize, text: &str, cx: &mut Context<Self>) {
        // A text the window put there itself may come from a list that isn't open any more.
        if self.minimums[at].read(cx).text != text {
            return;
        }
        let filter = &mut self.filters[self.group];
        let saved = if at == 0 { &mut filter.min_a } else { &mut filter.min_b };
        if saved != text {
            *saved = text.to_owned();
            self.changed(cx);
        }
    }
    fn show_group(&mut self, group: usize, cx: &mut Context<Self>) {
        self.group = group;
        self.show_minimums(cx);
        self.changed(cx);
    }

    // The lists that open below the boxes.
    fn choices(&self, pick: Pick) -> Vec<String> {
        let (seen, saved) = (&self.seen[self.group], pick.of(self.filter()));
        let mut names: BTreeSet<&str> = match pick {
            Pick::Kind => self.view.rows.iter().filter(|row| row.group == GROUPS[self.group]).map(|row| row.kind.as_str()).collect(),
            Pick::Variant => return ["", VARIANTS[0], VARIANTS[1]].map(str::to_owned).into(),
            Pick::Effect => seen.effects.keys().map(String::as_str).collect(),
            Pick::Stat(_) => seen.stats.keys().map(String::as_str).collect(),
        };
        names.insert(saved);
        // The empty one comes first.
        names.insert("");
        names.into_iter().map(str::to_owned).collect()
    }
    fn toggle_menu(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_some_and(|menu| menu.of == pick) {
            return self.close_menu(cx);
        }
        let choices = self.choices(pick);
        let active = choices.iter().position(|choice| choice == pick.of(self.filter())).unwrap_or(0);
        self.menu = Some(Menu { of: pick, choices, active });
        self.menu_scroll = ScrollHandle::new();
        self.menu_scroll.scroll_to_item(active);
        self.menu_focus.focus(window, cx);
        cx.notify();
    }
    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }
    fn choose(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        self.back_to_box(menu.of, window, cx);
        if let Some(choice) = menu.choices.get(at).filter(|choice| *choice != menu.of.of(self.filter())) {
            self.change(|filter| menu.of.set(filter, choice.clone()), cx);
        }
        cx.notify();
    }
    fn back_to_box(&self, pick: Pick, window: &mut Window, cx: &mut App) {
        if let Some(at) = Pick::ALL.iter().position(|other| *other == pick) {
            self.box_focus[at].focus(window, cx);
        }
    }
    fn menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else { return };
        let last = menu.choices.len() - 1;
        menu.active = match event.keystroke.key.as_str() {
            "up" => menu.active.saturating_sub(1),
            "down" => (menu.active + 1).min(last),
            "home" => 0,
            "end" => last,
            "enter" | "space" => {
                let active = menu.active;
                cx.stop_propagation();
                return self.choose(active, window, cx);
            }
            "escape" | "tab" => {
                let of = menu.of;
                self.menu = None;
                self.back_to_box(of, window, cx);
                cx.stop_propagation();
                return cx.notify();
            }
            _ => return,
        };
        self.menu_scroll.scroll_to_item(menu.active);
        cx.stop_propagation();
        cx.notify();
    }
    fn menu_list(&self, menu: &Menu, cx: &mut Context<Self>) -> impl IntoElement {
        let (pick, saved, seen) = (menu.of, menu.of.of(self.filter()), &self.seen[self.group]);
        let wide = if matches!(pick, Pick::Stat(_)) { 470. } else { LIST_WIDTH };
        let mut list = div()
            .id("choices")
            .debug_selector(|| "choices".into())
            .occlude()
            .track_focus(&self.menu_focus)
            .track_scroll(&self.menu_scroll)
            .on_key_down(cx.listener(Self::menu_key))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                // The box closes its list itself, when it is let go.
                if !this.menu_box.contains(&event.position) {
                    this.close_menu(cx);
                }
            }))
            .w(self.menu_box.size.width.max(px(wide)))
            .max_h(px(340.))
            .overflow_y_scroll()
            .p(px(5.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(slate::input_edge()))
            .bg(rgb(slate::input_bg()))
            .shadow_lg()
            .text_size(px(14.))
            .text_color(rgb(slate::ink()));
        for (at, name) in menu.choices.iter().enumerate() {
            let label = if name.is_empty() { pick.any().to_owned() } else { name.clone() };
            let values = seen.stats.get(name).filter(|_| matches!(pick, Pick::Stat(_)));
            list = list.child(
                div()
                    .id(at)
                    .debug_selector(move || format!("choice-{at}"))
                    .min_h(px(31.))
                    .px(px(10.))
                    .py(px(4.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(at == menu.active, |item| item.bg(slate::wash()))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Some(menu) = this.menu.as_mut().filter(|menu| menu.active != at) {
                            menu.active = at;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.choose(at, window, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(name == saved, |label| label.font_weight(FontWeight::SEMIBOLD))
                            .when_some(seen.color(pick, name).and_then(readable), |label, color| label.text_color(color))
                            .child(label),
                    )
                    .children(values.map(|values| {
                        div().flex().flex_wrap().justify_end().gap(px(8.)).max_w(px(230.)).children(values.iter().map(|(value, color)| {
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .when_some(readable(color), |value, color| value.text_color(color))
                                .child(amount(f64::from_bits(*value)))
                        }))
                    }))
                    .when(name == saved, |item| item.child(slate::icon("check", slate::rust(), 15.))),
            );
        }
        let popup = anchored().snap_to_window_with_margin(px(8.)).child(list);
        div().absolute().top(px(43.)).left_0().child(deferred(popup).with_priority(2))
    }
    /// A box that shows what is chosen and opens the list.
    fn pick_box(&self, pick: Pick, cx: &mut Context<Self>) -> Div {
        let saved = pick.of(self.filter());
        let menu = self.menu.as_ref().filter(|menu| menu.of == pick);
        let open = menu.is_some();
        let at = Pick::ALL.iter().position(|other| *other == pick).unwrap_or(0);
        let entity = cx.entity();
        let label = if saved.is_empty() { pick.any().to_owned() } else { saved.clone() };
        let button = slate::input()
            .id(pick.id())
            .debug_selector(move || pick.id().into())
            .relative()
            .w_full()
            .gap(px(8.))
            .cursor_pointer()
            .track_focus(&self.box_focus[at].clone().tab_index(0).tab_stop(true))
            .focus_visible(slate::ring)
            .when(open, |button| button.border_color(rgb(slate::rust())))
            .when(open, |button| {
                let place = move |bounds, _: &mut Window, cx: &mut App| entity.update(cx, |this, _| this.menu_box = bounds);
                button.child(canvas(place, |_, _, _, _| {}).absolute().inset_0())
            })
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_menu(pick, window, cx)))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "up" | "down") && this.menu.is_none() {
                    this.toggle_menu(pick, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when_some(self.seen[self.group].color(pick, saved).and_then(readable), |label, color| label.text_color(color))
                    .child(label),
            )
            .child(slate::icon(if open { "chevron-up" } else { "chevron-down" }, slate::muted(), 15.));
        div().relative().min_w_0().child(button).children(menu.map(|menu| self.menu_list(menu, cx)))
    }
    fn minimum_box(&self, at: usize, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = self.filter();
        let (stat, wrong) = (Pick::Stat(at).of(filter), filter.minimums()[at].is_none());
        let id = ["minimum-1", "minimum-2"][at];
        let field = &self.minimums[at];
        let text = &field.read(cx).text;
        // A number that was seen gets its color.
        let color = minimum(text)
            .filter(|_| !text.trim().is_empty())
            .and_then(|number| self.seen[self.group].stats.get(stat)?.get(&number.to_bits()))
            .and_then(|color| readable(color));
        let focus = field.read(cx).focus.clone();
        let typing = focus.is_focused(window);
        slate::input()
            .id(id)
            .debug_selector(move || id.into())
            .w(px(88.))
            .flex_shrink_0()
            .when(typing, |field| field.border_color(rgb(slate::rust())))
            .when(wrong, |field| field.border_color(rgb(slate::bad())))
            .when_some(color, |field, color| field.text_color(color).font_weight(FontWeight::SEMIBOLD))
            .map(|input| {
                if stat.is_empty() {
                    return input.opacity(0.45).child("0");
                }
                input
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        focus.focus(window, cx);
                        window.prevent_default();
                    })
                    .child(div().flex_1().min_w_0().child(field.clone()))
            })
    }

    // The parts of the window.
    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pinned = self.pinned;
        let hold = |_: &MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        div()
            .h(px(48.))
            .flex_shrink_0()
            .pl(px(20.))
            .pr(px(9.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_b_1()
            .border_color(slate::hairline())
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                let _ = crate::launcher_window::start_drag(window);
            })
            .child(slate::icon("search", slate::rust(), 19.))
            .child(div().flex_1().text_size(px(17.)).font_weight(FontWeight::BOLD).child("Broker Checker"))
            .child(div().text_size(px(14.)).text_color(rgb(slate::muted())).child("On top of the game"))
            .child(
                slate::switch_button("on-top", pinned, false)
                    .mr(px(8.))
                    .on_mouse_down(MouseButton::Left, hold)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pin(!pinned);
                        cx.notify();
                    })),
            )
            .child(
                slate::icon_button("minimize", "minus", 17., slate::wash())
                    .on_mouse_down(MouseButton::Left, hold)
                    .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                slate::icon_button("close", "close", 17., slate::alpha(slate::rust(), 0.18))
                    .on_mouse_down(MouseButton::Left, hold)
                    .on_click(cx.listener(|this, _, window, _| {
                        this.screen.close();
                        this.close(window);
                    })),
            )
    }
    fn what_to_read(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (running, able) = (self.view.running, self.view.running || self.view.can_scan);
        let mut groups = slate::segments();
        for (at, name) in GROUPS.iter().enumerate() {
            groups = groups.child(
                slate::segment(GROUP_IDS[at], self.group == at)
                    .child(*name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.group != at {
                            this.show_group(at, cx);
                        }
                    })),
            );
        }
        let kind = if running { slate::Kind::Outline } else { slate::Kind::Primary };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .child(groups)
            .child(self.pick_box(Pick::Kind, cx).flex_1().max_w(px(210.)))
            .child(self.pick_box(Pick::Variant, cx).flex_1().max_w(px(190.)))
            .child(div().flex_1())
            .child(
                slate::button("scan", kind, able)
                    .child(slate::icon(if running { "stop" } else { "play" }, if running { slate::ink() } else { slate::on_primary() }, 15.))
                    .child(if running { "Stop" } else { "Scan all pages" })
                    .on_click(cx.listener(|this, _, _, _| match (this.view.running, this.view.can_scan) {
                        (true, _) => this.screen.send(&Order::Stop),
                        (false, true) => this.screen.send(&Order::Scan),
                        (false, false) => {}
                    })),
            )
    }
    fn how_far(&self, rows: &[&Row]) -> impl IntoElement {
        let checked = rows.iter().filter(|row| row.checked).count();
        let incomplete = rows.iter().filter(|row| row.status == Status::Unknown).count();
        let mut text = format!("Checked {checked} of {}", rows.len());
        if incomplete > 0 {
            text += &format!(" · {incomplete} incomplete");
        }
        let failed = self.save_failed.clone();
        div()
            .flex()
            .flex_shrink_0()
            .gap(px(14.))
            .text_size(px(14.))
            .text_color(rgb(slate::muted()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(failed.is_some(), |line| line.text_color(rgb(slate::bad())))
                    .child(failed.unwrap_or_else(|| self.view.message.clone())),
            )
            .child(div().flex_shrink_0().child(text))
    }
    fn wanted(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = |title: &'static str| div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).child(slate::caption(title));
        let stat = |at: usize, title: &'static str, this: &Self, cx: &mut Context<Self>| {
            part(title).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(this.pick_box(Pick::Stat(at), cx).flex_1())
                    .child(div().text_size(px(13.)).text_color(rgb(slate::muted())).child("at least"))
                    .child(this.minimum_box(at, window, cx)),
            )
        };
        let filter = self.filter();
        let clean = *filter == Filter { sort: filter.sort.clone(), ..Filter::default() } && filter.sort.is_empty();
        div()
            .flex_shrink_0()
            .p(px(16.))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(slate::panel_edge()))
            .bg(rgb(slate::panel()))
            .flex()
            .items_end()
            .gap(px(16.))
            .child(part("EFFECT").max_w(px(250.)).child(self.pick_box(Pick::Effect, cx)))
            .child(stat(0, "WITH THIS STAT", self, cx))
            .child(stat(1, "AND THIS STAT", self, cx))
            .child(slate::button("reset", slate::Kind::Outline, !clean).child("Reset").on_click(cx.listener(|this, _, _, cx| {
                if *this.filter() != Filter::default() {
                    this.change(|filter| *filter = Filter::default(), cx);
                }
            })))
    }
    fn results_bar(&self, found: usize, all: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sorts = slate::segments();
        for (value, name, id) in SORTS {
            sorts = sorts.child(
                slate::segment(id, self.filter().sort == value)
                    .child(name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.filter().sort != value {
                            this.change(|filter| filter.sort = value.into(), cx);
                        }
                    })),
            );
        }
        let can_clear = !self.view.running && !self.view.rows.is_empty();
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(12.))
            .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child("Listings"))
            .child(div().text_size(px(14.)).text_color(rgb(slate::muted())).child(format!("{found} of {all}")))
            .child(div().flex_1())
            .child(sorts)
            .child(slate::button("clear", slate::Kind::Outline, can_clear).child("Clear list").on_click(cx.listener(|this, _, _, _| {
                if !this.view.running && !this.view.rows.is_empty() {
                    this.seen = Default::default();
                    this.screen.send(&Order::Clear);
                }
            })))
    }
    /// Puts something in one of the columns.
    fn cell(at: usize) -> Div {
        let cell = div().min_w_0().overflow_hidden();
        match (at, COLUMNS[at].1) {
            (0, _) => cell.flex_shrink_0().w(px(PAGE_WIDTH)),
            (4, _) => cell.flex_shrink_0().w(px(PRICE_WIDTH)).text_right(),
            (_, share) => cell.flex_basis(px(0.)).map(|mut cell| {
                cell.style().flex_grow = Some(share);
                cell
            }),
        }
    }
    fn row(&self, at: usize, row: &Row, cx: &mut Context<Self>) -> impl IntoElement {
        let small = || div().text_size(px(13.)).line_height(px(17.)).text_color(rgb(slate::muted())).truncate();
        let line = || div().text_size(px(14.)).line_height(px(19.)).truncate();
        let place = format!("{} / {}", row.page + 1, row.place);
        let (search, page) = (row.search, row.page);
        let place = if search == self.view.search && !self.view.running {
            div()
                .id(("go", at))
                .debug_selector(move || format!("go-{at}"))
                .h(px(30.))
                .w(px(78.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(rgb(slate::rule()))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .hover(|button| button.bg(slate::wash()))
                .tooltip(crate::meter_tooltip::text("Show this page at the broker"))
                .on_click(cx.listener(move |this, _, _, _| this.screen.send(&Order::Go(search, page))))
                .child(place)
                .into_any_element()
        } else {
            div().w(px(78.)).text_center().text_size(px(14.)).text_color(rgb(slate::muted())).child(place).into_any_element()
        };
        let stats = row.stats.iter().flatten().map(|stat| {
            line()
                .when_some(readable(&stat.color), |line, color| line.text_color(color))
                .child(StyledText::new(format!("{} {}", stat.name, amount(stat.value))).with_highlights([(
                    stat.name.len()..stat.name.len() + 1 + amount(stat.value).len(),
                    HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() },
                )]))
        });
        div()
            .h(px(ROW))
            .w_full()
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(14.))
            .border_b_1()
            .border_color(slate::hairline())
            .child(Self::cell(0).child(place))
            .child(Self::cell(1).child(line().font_weight(FontWeight::SEMIBOLD).child(row.name.clone())).child(small().child(row.seller.clone())))
            .child(
                Self::cell(2).child(
                    line()
                        .when_some(readable(&row.effect_color), |line, color| line.text_color(color))
                        .child(if row.effect.is_empty() { "—".into() } else { row.effect.clone() }),
                ),
            )
            .child(Self::cell(3).children(stats).when(row.status != Status::Ok, |cell| cell.child(small().child(row.status.text()))))
            .child(Self::cell(4).child(small().child(gold(row.price))).child(line().font_weight(FontWeight::SEMIBOLD).child(gold(row.buyout))))
    }
    /// The listings that fit, by their place in the view. `None` if a minimum isn't a number.
    fn found(&self) -> Option<Vec<usize>> {
        self.filter().find(&self.view.rows, GROUPS[self.group])
    }
    fn table(&self, found: Option<Vec<usize>>, all: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let mut head = div().h(px(32.)).flex_shrink_0().px(px(14.)).flex().items_center().gap(px(14.)).border_b_1().border_color(rgb(slate::panel_edge()));
        for (at, (name, _)) in COLUMNS.into_iter().enumerate() {
            head = head.child(Self::cell(at).child(slate::caption(name)));
        }
        let empty = match &found {
            None => Some("A minimum has to be a number, like 5271 or 0.05."),
            Some(_) if all == 0 => Some("Nothing here yet. Search for this kind of gear at the broker, then press \"Scan all pages\"."),
            Some(found) if found.is_empty() => Some("Nothing fits. Ask for less, or wait until all listings are checked."),
            Some(_) => None,
        };
        let found = found.unwrap_or_default();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(slate::panel_edge()))
            .overflow_hidden()
            .child(head)
            .child(match empty {
                Some(text) => slate::nothing(text, None).into_any_element(),
                None => uniform_list(
                    "listings",
                    found.len(),
                    cx.processor(move |this, range: Range<usize>, _, cx| {
                        let view = this.view.clone();
                        range.filter_map(|at| Some(this.row(at, view.rows.get(*found.get(at)?)?, cx))).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.list)
                .flex_1()
                .min_h_0()
                .into_any_element(),
            })
    }
    pub fn close(&mut self, window: &mut Window) {
        self.save();
        window.remove_window();
    }
    /// Opens a list, for a picture.
    #[cfg(all(feature = "ui-verify", feature = "shinra-preview"))]
    pub fn preview(&mut self, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.pinned = true;
        if let Some(pick) = Pick::ALL.into_iter().find(|pick| pick.id() == page) {
            self.toggle_menu(pick, window, cx);
        }
    }
}

impl Render for BrokerWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.view.clone();
        let all: Vec<&Row> = view.rows.iter().filter(|row| row.group == GROUPS[self.group]).collect();
        let found = self.found();
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Segoe UI")
            .bg(rgb(slate::ivory()))
            .text_color(rgb(slate::ink()))
            .border_1()
            .border_color(rgb(slate::panel_edge()))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
                }
            }))
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .gap(px(13.))
                    .child(self.what_to_read(cx))
                    .child(self.how_far(&all))
                    .child(self.wanted(window, cx))
                    .child(self.results_bar(found.as_ref().map_or(0, Vec::len), all.len(), cx))
                    .child(self.table(found, all.len(), cx)),
            )
    }
}

#[cfg(all(test, feature = "ui-verify"))]
mod tests {
    use super::*;
    use crate::mod_overlays::sample_listings;
    // GPUI has one of its own.
    use std::prelude::v1::test;
    use toolbox_native::{broker_checker::ID, settings::Settings};

    struct Test {
        root: std::path::PathBuf,
        screen: Arc<Screen>,
        window: WindowHandle<BrokerWindow>,
        view: VisualTestContext,
        _app: TestAppContext,
    }
    impl Test {
        fn new() -> Self {
            static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("toolbox-broker-window-{}-{nth}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let settings = Settings::load(&root.join("config.json"), ID).unwrap();
            let screen = Screen::sample(settings, &sample_listings());
            let app = TestAppContext::single();
            let window = app.update(|cx| BrokerWindow::open(screen.clone(), false, cx)).unwrap();
            let view = VisualTestContext::from_window(window.into(), &app);
            view.simulate_resize(size(px(1130.), px(900.)));
            Self { root, screen, window, view, _app: app }
        }
        fn shows(&mut self, name: &'static str) -> bool {
            self.view.run_until_parked();
            self.view.update(|window, cx| {
                let _ = window.draw(cx);
            });
            self.view.debug_bounds(name).is_some()
        }
        fn click(&mut self, name: &'static str) -> Vec<Order> {
            assert!(self.shows(name), "no {name}");
            let bounds = self.view.debug_bounds(name).unwrap();
            self.view.simulate_click(bounds.center(), Modifiers::default());
            self.view.run_until_parked();
            self.screen.sample_orders()
        }
        fn see<T>(&mut self, look: impl FnOnce(&mut BrokerWindow) -> T) -> T {
            self.window.update(&mut self.view.cx, |view, _, _| look(view)).unwrap()
        }
        /// The places of the listings that are shown.
        fn found(&mut self) -> Option<Vec<usize>> {
            self.see(|view| view.found())
        }
        fn show(&mut self, change: impl FnOnce(&mut View)) {
            let mut view = (*self.screen.view()).clone();
            change(&mut view);
            self.screen.show_sample(&view);
            self.window.update(&mut self.view.cx, |view, window, cx| view.refresh(window, cx)).unwrap();
        }
        fn saved(&mut self) -> (usize, [Filter; 4]) {
            self.view.executor().advance_clock(Duration::from_millis(400));
            self.view.run_until_parked();
            saved_filters(&self.screen.settings.data_shared())
        }
    }
    impl Drop for Test {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_buttons_ask_the_mod() {
        let mut test = Test::new();
        assert_eq!(test.click("scan"), [Order::Scan]);
        assert_eq!(test.click("go-3"), [Order::Go(1, 1)]);
        test.show(|view| (view.running, view.can_scan) = (true, false));
        assert_eq!(test.click("scan"), [Order::Stop]);
        // The broker shows other pages while it reads.
        assert!(!test.shows("go-3") && test.click("clear").is_empty());
        test.show(|view| view.running = false);
        assert_eq!(test.click("scan"), []);
        test.show(|view| view.search = 2);
        assert!(!test.shows("go-3"));
        assert_eq!(test.click("clear"), [Order::Clear]);
        assert!(test.see(|view| view.pinned));
        test.click("on-top");
        assert!(!test.see(|view| view.pinned));
        // Another `bc` puts it back on top.
        test.show(|view| view.times += 1);
        assert!(test.see(|view| view.pinned));
        assert_eq!(test.click("close"), [Order::Closed(2)]);
        assert!(!test.screen.is_open());
    }

    #[test]
    fn choices_leave_what_fits_and_are_saved() {
        let mut test = Test::new();
        assert_eq!(test.found().unwrap().len(), 6);
        test.click("pick-effect");
        // Any, Magic Storm IV, Volley III
        test.click("choice-1");
        assert!(!test.shows("choices"));
        assert_eq!(test.found(), Some(vec![0, 4]));
        test.click("sort-cheap");
        assert_eq!(test.found(), Some(vec![4, 0]));
        test.click("sort-dear");
        assert_eq!(test.found(), Some(vec![0, 4]));
        test.click("pick-stat-1");
        test.click("choice-3");
        test.click("minimum-1");
        test.view.simulate_input("0,05");
        assert_eq!(test.found(), Some(vec![0]));
        test.view.simulate_input("x");
        assert_eq!(test.found(), None);
        test.view.simulate_keystrokes("backspace");
        let (group, filters) = test.saved();
        assert_eq!((group, filters[0].a.as_str(), filters[0].min_a.as_str()), (0, "Physical Crit Multiplier", "0,05"));
        // Another stat starts without a minimum.
        test.click("pick-stat-1");
        test.click("choice-2");
        let filter = test.saved().1[0].clone();
        assert_eq!((filter.a.as_str(), filter.min_a.as_str()), ("Physical Amplification", ""));
        // Each list has choices of its own.
        test.click("group-chest");
        assert_eq!(test.saved().1[1], Filter::default());
        assert_eq!(test.found(), Some(vec![]));
        test.click("group-weapon");
        test.click("pick-variant");
        test.click("choice-2");
        assert_eq!(test.found(), Some(vec![4]));
        test.click("reset");
        assert_eq!((test.found().unwrap().len(), test.saved().1[0].clone()), (6, Filter::default()));
    }

    #[test]
    fn the_lists_work_with_the_keyboard() {
        let mut test = Test::new();
        test.click("pick-effect");
        test.view.simulate_keystrokes("down down down");
        test.view.simulate_keystrokes("enter");
        assert_eq!(test.see(|view| view.filter().effect.clone()), "Volley III");
        assert!(!test.shows("choices"));
        // The keyboard is back on the box, and an arrow opens the list again.
        test.view.simulate_keystrokes("down");
        assert!(test.shows("choices"));
        test.view.simulate_keystrokes("home escape");
        assert!(!test.shows("choices"));
        assert_eq!(test.see(|view| view.filter().effect.clone()), "Volley III");
        // Clicking the box again closes its list.
        test.click("pick-effect");
        assert!(test.shows("choices"));
        test.click("pick-effect");
        assert!(!test.shows("choices"));
    }

    #[test]
    fn a_new_search_shows_its_list_once() {
        let mut test = Test::new();
        test.click("pick-type");
        test.click("choice-1");
        test.click("group-feet");
        // More of the same search doesn't take the player away from it.
        test.show(|view| view.message = "More".into());
        assert_eq!(test.see(|view| view.group), 3);
        test.show(|view| {
            view.search = 2;
            view.rows[2].search = 2;
            view.rows[2].kind = "Bow".into();
        });
        assert_eq!(test.see(|view| (view.group, view.filter().kind.clone())), (0, String::new()));
    }

    #[test]
    fn colors_of_the_game_can_be_read() {
        assert!(readable("").is_none() && readable("#nothex").is_none());
        for color in ["#FFFFFF", "#000000", "#FFB900", "#00BFFF"] {
            assert!(readable(color).is_some());
        }
    }
}
