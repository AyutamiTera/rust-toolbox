use crate::meter::{color, icon};
use crate::meter_theme as theme;
use gpui::{
    canvas, div, img, point, prelude::*, px, rgb, size, Bounds, Context, MouseButton, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use toolbox_native::{
    frontend::Controller,
    shinra::{
        events::{Notify, Sound},
        preferences::IconShape,
        Preferences,
    },
};
struct ActivePopup(Option<WindowHandle<Popup>>);
impl gpui::Global for ActivePopup {}
pub struct Popup {
    controller: Arc<Mutex<Controller>>,
    meter_id: u64,
    preferences: Preferences,
    /// The settings it took over from the meter last.
    synced: Option<Arc<Preferences>>,
    items: VecDeque<(u64, Notify, Instant)>,
    next_id: u64,
    rendered_size: (f32, f32),
    geometry_dirty: bool,
    _bounds: gpui::Subscription,
    geometry: crate::meter_geometry::Geometry,
}
/// The height of one notification, and of the picture on it.
const CARD: f32 = 50.;
const PICTURE: f32 = 46.;
/// Longer texts end in dots, and longer whispers take a second line.
const LONGEST_TEXT: f32 = 340.;
const LONGEST_WHISPER: f32 = 220.;
/// Between the picture and its text.
const GAP: f32 = 7.;
/// The one line of a notification. The second line of an alert file only stands in
/// for a missing first one.
fn line(notification: &Notify) -> &str {
    let text = if notification.title.is_empty() { &notification.body } else { &notification.title };
    text.lines().next().unwrap_or("").trim()
}
/// The picture of an alert with its border. GPUI only cuts pictures to rounded boxes, so a rhomb
/// is made of rows, each as wide as the rhomb is there.
fn picture(name: &str, shape: IconShape, side: f32) -> gpui::Div {
    const EDGE: u32 = 0xffe6eaf0;
    let line = (side / 24.).max(1.5);
    let file = gpui::SharedString::from(format!("shinra/icons/{name}.png"));
    let empty = || icon("Svg.Events", side * 0.5, 0xff000000 | theme::accent());
    let tile = div().relative().flex_shrink_0().size(px(side));
    let corner = match shape {
        IconShape::Square => px(side / 12.),
        IconShape::Circle => px(side / 2.),
        IconShape::Rhomb => {
            const ROWS: usize = 32;
            let points = move |bounds: Bounds<gpui::Pixels>, inset: f32| {
                let (c, reach) = (bounds.center(), px(side / 2. - inset));
                [point(c.x, c.y - reach), point(c.x + reach, c.y), point(c.x, c.y + reach), point(c.x - reach, c.y)]
            };
            let paint = move |mut path: gpui::PathBuilder, points: [gpui::Point<gpui::Pixels>; 4], tint: gpui::Rgba, window: &mut Window| {
                path.add_polygon(&points, true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint);
                }
            };
            let layer = |stroke: Option<f32>, tint: gpui::Rgba| {
                canvas(|_, _, _| (), move |bounds, _, window, _| match stroke {
                    Some(line) => paint(gpui::PathBuilder::stroke(px(line)), points(bounds, line * 0.7), tint, window),
                    None => paint(gpui::PathBuilder::fill(), points(bounds, 0.), tint, window),
                })
                .absolute()
                .inset_0()
            };
            let rows = (0..if name.is_empty() { 0 } else { ROWS }).map(|row| {
                let (top, height) = (side * row as f32 / ROWS as f32, side / ROWS as f32);
                let width = side * (1. - (2. * (row as f32 + 0.5) / ROWS as f32 - 1.).abs());
                let left = (side - width) / 2.;
                div().absolute().top(px(top)).left(px(left)).w(px(width)).h(px(height + 0.35)).overflow_hidden()
                    .child(img(file.clone()).absolute().top(px(-top)).left(px(-left)).size(px(side)))
            });
            return tile
                .child(layer(None, rgb(theme::SURFACE)))
                .children(rows)
                .when(name.is_empty(), |tile| {
                    tile.child(div().absolute().inset_0().flex().items_center().justify_center().child(empty()))
                })
                .child(layer(Some(line), color(EDGE, 1.)));
        }
    };
    tile.rounded(corner)
        .overflow_hidden()
        .bg(rgb(theme::SURFACE))
        .flex()
        .items_center()
        .justify_center()
        .when(name.is_empty(), |tile| tile.child(empty()))
        .when(!name.is_empty(), |tile| tile.child(img(file).size(px(side)).rounded(corner)))
        // On top of the picture.
        .child(div().absolute().inset_0().rounded(corner).border(px(line)).border_color(color(EDGE, 1.)))
}
/// Where the text of an alert goes, before the size the player picked. The bar behind it comes
/// out from behind the picture and ends in the same shape.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bar {
    /// As wide as the text needs.
    text: f32,
    /// From the middle of the picture to the tip.
    width: f32,
    /// Below the middle of the picture, or above it when negative.
    top: f32,
    bottom: f32,
    shape: IconShape,
}
impl Bar {
    fn new(shape: IconShape, text: f32, whisper: Option<f32>) -> Self {
        let mut bar = match whisper {
            // A bit below the middle.
            None => Self { text: text.min(LONGEST_TEXT), width: 0., top: -8., bottom: 16., shape },
            Some(whisper) => {
                let half = if whisper > LONGEST_WHISPER { 28. } else { 20. };
                Self { text: text.min(LONGEST_TEXT).max(whisper.min(LONGEST_WHISPER)), width: 0., top: -half, bottom: half, shape }
            }
        };
        bar.width = PICTURE / 2. + GAP + bar.text + bar.end();
        bar
    }
    /// How much narrower the bar is than at its tip, this far below the middle of the picture.
    fn cut(&self, y: f32) -> f32 {
        let reach = (PICTURE / 2.).max(-self.top).max(self.bottom);
        let edge = |y: f32| match self.shape {
            IconShape::Square => 0.,
            IconShape::Rhomb => y.abs(),
            IconShape::Circle => reach - (reach * reach - y * y).max(0.).sqrt(),
        };
        // The end of a tall bar is not longer than that of a usual one.
        edge(y) * (16. / edge(self.bottom).max(16.))
    }
    /// The part right of the text.
    fn end(&self) -> f32 {
        match self.shape {
            IconShape::Square => 10.,
            _ => self.cut(self.bottom).max(self.cut(self.top)) + 4.,
        }
    }
    /// The outline, from the middle of the picture.
    fn outline(&self) -> Vec<(f32, f32)> {
        const STEPS: usize = 24;
        let mut points = vec![(0., self.top)];
        let mut ys: Vec<f32> = match self.shape {
            IconShape::Square => vec![self.top, self.bottom],
            IconShape::Rhomb => vec![self.top, 0., self.bottom],
            IconShape::Circle => (0..=STEPS).map(|step| self.top + (self.bottom - self.top) * step as f32 / STEPS as f32).collect(),
        };
        points.extend(ys.drain(..).map(|y| (self.width - self.cut(y), y)));
        points.push((0., self.bottom));
        points
    }
}
/// The sizes of all alerts of the window.
struct Layout {
    bars: Vec<Option<Bar>>,
    scale: f32,
}
impl Layout {
    fn new<'a>(cards: impl Iterator<Item = &'a Notify>, preferences: &Preferences, text: &Arc<gpui::TextSystem>) -> Self {
        let measure = gpui::WindowTextSystem::new(text.clone());
        let width = |text: &str, size: f32, weight: gpui::FontWeight| {
            let text = gpui::SharedString::from(text.replace(['\r', '\n'], " "));
            let mut font = gpui::font("Segoe UI");
            font.weight = weight;
            let run = gpui::TextRun {
                len: text.len(),
                font,
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            // Rounded up, so that the last letter always fits.
            f32::from(measure.shape_line(text, px(size), &[run], None).width).ceil() + 1.
        };
        let bars = cards
            .map(|card| {
                let title = line(card);
                // Only a text needs something behind it to be readable. The picture stands on its own.
                if title.is_empty() && card.whisper.is_empty() {
                    return None;
                }
                let sound = if card.sound.is_some() { 19. } else { 0. };
                Some(Bar::new(
                    preferences.advanced.popup_icon_shape,
                    width(title, 13.5, gpui::FontWeight::SEMIBOLD) + sound,
                    (!card.whisper.is_empty()).then(|| width(&card.whisper, 12.5, gpui::FontWeight::NORMAL)),
                ))
            })
            .collect();
        Self { bars, scale: popup_scale(preferences) }
    }
    fn height(bar: &Option<Bar>) -> f32 {
        bar.map_or(CARD, |bar| CARD.max(bar.bottom - bar.top + 2.))
    }
    fn size(&self) -> (f32, f32) {
        let widest = self.bars.iter().flatten().map(|bar| PICTURE / 2. + bar.width).fold(PICTURE, f32::max);
        let gaps = self.bars.len().saturating_sub(1) as f32 * 6.;
        let height = self.bars.iter().map(Self::height).sum::<f32>() + gaps;
        (widest * self.scale, height.max(CARD) * self.scale)
    }
}
fn popup_scale(preferences: &Preferences) -> f32 {
    preferences.advanced.popup_notification.scale.max(0.5)
}
impl Popup {
    /// Takes over the place the player drags the popup to. Saved when the popup is let go,
    /// or when it closes, so the next one opens there. The place is that of the picture.
    fn remember_place(&mut self, window: &Window) {
        let place = &mut self.preferences.advanced.popup_notification;
        place.x = self.geometry.picture_x(window) as f64;
        place.y = f32::from(window.bounds().origin.y) as f64;
        self.geometry_dirty = true;
    }
    fn flush_geometry(&mut self) -> bool {
        if !self.geometry_dirty {
            return true;
        }
        let x = self.preferences.advanced.popup_notification.x;
        let y = self.preferences.advanced.popup_notification.y;
        if let Ok(ctrl) = self.controller.lock() {
            if let Ok(mut latest) = ctrl.meter_preferences() {
                latest.advanced.popup_notification.x = x;
                latest.advanced.popup_notification.y = y;
                if ctrl.set_meter_preferences(self.meter_id, latest).is_ok() {
                    self.geometry_dirty = false;
                    return true;
                }
            }
        }
        false
    }
    pub fn clear(cx: &mut gpui::App) {
        if let Some(handle) = cx.try_global::<ActivePopup>().and_then(|g| g.0.clone()) {
            let _ = handle.update(cx, |popup, window, _| {
                popup.flush_geometry();
                popup.items.clear();
                window.remove_window();
            });
        }
        cx.set_global(ActivePopup(None));
    }
    pub fn sync_preferences(preferences: &Arc<Preferences>, cx: &mut gpui::App) {
        let Some(handle) = cx.try_global::<ActivePopup>().and_then(|g| g.0.clone()) else {
            return;
        };
        if handle
            .update(cx, |popup, _, cx| {
                if popup.synced.as_ref().is_some_and(|synced| Arc::ptr_eq(synced, preferences)) {
                    return;
                }
                popup.synced = Some(preferences.clone());
                let saved_x = popup.preferences.advanced.popup_notification.x;
                let saved_y = popup.preferences.advanced.popup_notification.y;
                let dirty = popup.geometry_dirty;
                popup.preferences = (**preferences).clone();
                if dirty || saved_x != 0. || saved_y != 0. {
                    popup.preferences.advanced.popup_notification.x = saved_x;
                    popup.preferences.advanced.popup_notification.y = saved_y;
                }
                cx.notify();
            })
            .is_err()
        {
            cx.set_global(ActivePopup(None));
        }
    }
    fn push_batch(&mut self, notifications: Vec<Notify>) {
        let now = Instant::now();
        for notification in notifications {
            if !notification.is_shown() {
                continue;
            }
            let same_alert = |item: &Notify| notification.identity.is_some() && item.identity == notification.identity;
            let same_look = |item: &Notify| {
                let text = line(&notification);
                // Two timers that show the same second are still two alerts.
                !item.shows_countdown()
                    && !notification.shows_countdown()
                    && line(item) == text
                    && item.whisper == notification.whisper
                    // Without a text, the picture tells them apart.
                    && (!text.is_empty() || item.icon == notification.icon)
            };
            let existing = self
                .items
                .iter()
                .position(|(_, item, _)| same_alert(item))
                .or_else(|| self.items.iter().position(|(_, item, _)| same_look(item)));
            if let Some(existing) = existing.and_then(|index| self.items.get_mut(index)) {
                existing.1 = notification;
                existing.2 = now;
            } else {
                let id = self.next_id;
                self.next_id += 1;
                self.items.push_back((id, notification, now));
            }
        }
        while self.items.len() > 6 {
            self.items.pop_front();
        }
    }
    /// Lets the times on the alerts run. Says whether another text is on the screen now.
    fn count_down(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for (_, item, _) in self.items.iter_mut().filter(|(_, item, _)| item.countdown.is_some()) {
            let before = line(item).to_owned();
            item.count_down(now);
            changed |= line(item) != before;
        }
        changed
    }
    pub fn show(
        controller: Arc<Mutex<Controller>>,
        meter_id: u64,
        preferences: &Preferences,
        notifications: Vec<Notify>,
        cx: &mut gpui::App,
    ) -> anyhow::Result<()> {
        let notifications: Vec<Notify> = notifications
            .into_iter()
            .filter(Notify::is_shown)
            .collect();
        if notifications.is_empty() {
            return Ok(());
        }
        if let Some(handle) = cx.try_global::<ActivePopup>().and_then(|g| g.0.clone()) {
            let next = preferences.clone();
            let mut pending = Some(notifications);
            if handle
                .update(cx, |popup, _, cx| {
                    popup.meter_id = meter_id;
                    let saved_x = popup.preferences.advanced.popup_notification.x;
                    let saved_y = popup.preferences.advanced.popup_notification.y;
                    if !popup.geometry_dirty {
                        popup.preferences = next;
                        popup.synced = None;
                        if saved_x != 0. || saved_y != 0. {
                            popup.preferences.advanced.popup_notification.x = saved_x;
                            popup.preferences.advanced.popup_notification.y = saved_y;
                        }
                    }
                    if let Some(batch) = pending.take() {
                        popup.push_batch(batch);
                    }
                    cx.notify();
                })
                .is_ok()
            {
                return Ok(());
            }
            cx.set_global(ActivePopup(None));
            let notifications = pending.unwrap_or_default();
            if notifications.is_empty() {
                return Ok(());
            }
            return Self::open_window(controller, meter_id, preferences, notifications, cx);
        }
        Self::open_window(controller, meter_id, preferences, notifications, cx)
    }
    fn open_window(
        controller: Arc<Mutex<Controller>>,
        meter_id: u64,
        preferences: &Preferences,
        notifications: Vec<Notify>,
        cx: &mut gpui::App,
    ) -> anyhow::Result<()> {
        Self::open_visible(controller, meter_id, preferences, notifications, true, cx)?;
        Ok(())
    }
    #[cfg(feature = "ui-verify")]
    pub fn render_fixture(
        controller: Arc<Mutex<Controller>>,
        cx: &mut gpui::App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let preferences = controller.lock().unwrap().meter_preferences()?;
        Self::open_visible(
            controller,
            0,
            &preferences,
            vec![Notify {
                title: "Debilitate".into(),
                body: String::new(),
                duration: 10000,
                sound: None,
                icon: "icon_skills.armorbreak_tex".into(),
                priority: 0,
                message: true,
                whisper: String::new(),
                identity: None,
                countdown: None,
            }, Notify {
                title: String::new(),
                body: String::new(),
                duration: 10000,
                sound: None,
                icon: "icon_skills.fightingwill_tex".into(),
                priority: 0,
                message: true,
                whisper: String::new(),
                identity: None,
                countdown: None,
            }, Notify {
                title: "Whisper: Player".into(),
                body: String::new(),
                duration: 10000,
                sound: None,
                icon: String::new(),
                priority: 0,
                message: true,
                whisper: "Hey, do you want to run Harrowhold with us tonight?".into(),
                identity: None,
                countdown: None,
            }],
            false,
            cx,
        )
    }
    fn open_visible(
        controller: Arc<Mutex<Controller>>,
        meter_id: u64,
        preferences: &Preferences,
        notifications: Vec<Notify>,
        visible: bool,
        cx: &mut gpui::App,
    ) -> anyhow::Result<WindowHandle<Self>> {
        let effective_prefs = controller
            .lock()
            .ok()
            .and_then(|c| c.meter_preferences().ok())
            .unwrap_or_else(|| preferences.clone());
        let status = &effective_prefs.advanced.popup_notification;
        let picture = PICTURE * popup_scale(&effective_prefs);
        let skipped = notifications.len().saturating_sub(6);
        let opened = Layout::new(notifications.iter().skip(skipped), &effective_prefs, cx.text_system()).size();
        let saved_origin = point(px(status.x as f32), px(status.y as f32));
        let place = if (status.x != 0. || status.y != 0.)
            && (cx
                .displays()
                .iter()
                .any(|display| display.bounds().contains(&saved_origin))
                || crate::meter_window::is_point_on_monitor(status.x as i32, status.y as i32))
        {
            saved_origin
        } else {
            point(px(30.), px(90.))
        };
        let center = place + point(px(picture / 2.), px(picture / 2.));
        let text_left = cx
            .displays()
            .iter()
            .map(|display| display.bounds())
            .find(|display| display.contains(&center))
            .is_some_and(|display| center.x > display.center().x);
        let origin = if text_left { place + point(px(picture - opened.0), px(0.)) } else { place };
        let bounds = Bounds::new(origin, size(px(opened.0), px(opened.1)));
        let prefs_init = effective_prefs;
        let handle = cx.open_window(
            WindowOptions {
                display_id: crate::meter_window::display_for(bounds, cx),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                kind: WindowKind::PopUp,
                titlebar: None,
                focus: false,
                show: visible,
                is_resizable: false,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Shinra notification");
                if visible {
                    crate::meter_geometry::settle(window, origin, cx.foreground_executor());
                }
                // A window that was never shown is not at its place yet.
                #[cfg(feature = "ui-verify")]
                if !visible {
                    crate::meter_geometry::put(window, bounds, cx.foreground_executor());
                }
                cx.new(|cx| {
                    cx.on_release(|popup: &mut Self, _| {
                        popup.flush_geometry();
                    })
                    .detach();
                    let bounds_sub =
                        cx.observe_window_bounds(window, |view: &mut Self, window, _| {
                            if crate::meter_geometry::is_moving(window) {
                                view.geometry.note_move();
                                view.remember_place(window);
                            }
                        });
                    cx.spawn(async move |view, cx| loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        if view
                            .update_in(cx, |popup, window, cx| {
                                let now = Instant::now();
                                let counted = popup.count_down(now);
                                let scale = popup_scale(&popup.preferences);
                                let placed = popup.geometry.tick(
                                    window,
                                    popup.rendered_size,
                                    false,
                                    scale,
                                    cx.foreground_executor(),
                                );
                                if placed.moving {
                                    // It stays open while the player holds it.
                                    cx.notify();
                                    return;
                                }
                                if placed.user_moved {
                                    popup.remember_place(window);
                                }
                                if placed.changed || counted {
                                    cx.notify();
                                }
                                popup.flush_geometry();
                                let shown = popup.items.len();
                                popup.items.retain(|(_, n, started)| {
                                    started.elapsed() < Duration::from_millis(n.duration.max(1000))
                                        && !n.has_run_out(now)
                                });
                                if popup.items.is_empty() {
                                    popup.flush_geometry();
                                    window.remove_window();
                                } else if popup.items.len() != shown {
                                    // Nothing but the times on it changes, so it is not drawn again over the game.
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    })
                    .detach();
                    let mut popup = Self {
                        controller,
                        meter_id,
                        preferences: prefs_init,
                        synced: None,
                        items: VecDeque::new(),
                        next_id: 1,
                        rendered_size: opened,
                        geometry_dirty: false,
                        _bounds: bounds_sub,
                        geometry: crate::meter_geometry::Geometry::around_picture(picture, text_left, opened.0),
                    };
                    popup.push_batch(notifications);
                    popup
                })
            },
        )?;
        cx.set_global(ActivePopup(Some(handle)));
        Ok(handle)
    }
}
impl Render for Popup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let click_through = self.preferences.advanced.popup_click_through;
        let opacity = 1. - self.preferences.advanced.popup_transparency;
        let _ = crate::meter_window::apply_overlay(window, click_through);
        crate::meter_window::register(window, self.preferences.topmost);
        let layout = Layout::new(self.items.iter().map(|(_, item, _)| item), &self.preferences, cx.text_system());
        let scale = layout.scale;
        let picture_side = PICTURE * scale;
        self.rendered_size = layout.size();
        self.geometry.set_picture(picture_side);
        let text_left = self.geometry.text_left;
        let background = color(self.preferences.appearance.background, opacity);
        let mut root = div()
            .id("shinra-popup-notifications")
            .size_full()
            .flex()
            .flex_col()
            .when(text_left, |root| root.items_end())
            .gap(px(6. * scale))
            .font_family("Segoe UI")
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                let _ = crate::meter_window::start_drag(window);
            });
        let shape = self.preferences.advanced.popup_icon_shape;
        for ((_, notification, _), bar) in self.items.iter().zip(&layout.bars) {
            let middle = Layout::height(bar) / 2.;
            // Counted from the side of the picture.
            let from_side = |element: gpui::Div, at: f32| if text_left { element.right(px(at * scale)) } else { element.left(px(at * scale)) };
            let label = bar.map(|bar| {
                let outline = canvas(|_, _, _| (), move |bounds, _, window, _| {
                    let points: Vec<_> = bar.outline().into_iter().map(|(x, y)| {
                        let x = px(x * scale);
                        point(
                            if text_left { bounds.right() - x } else { bounds.left() + x },
                            bounds.top() + px((y - bar.top) * scale),
                        )
                    }).collect();
                    let mut path = gpui::PathBuilder::fill();
                    path.add_polygon(&points, true);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, background);
                    }
                });
                let text = div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .w(px(bar.text * scale))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .text_color(rgb(theme::INK))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6. * scale))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(px(13.5 * scale))
                                    .line_height(px(18. * scale))
                                    .child(line(notification).to_owned()),
                            )
                            .when(notification.sound.is_some(), |title| {
                                title.child(icon("Svg.Sound", 13. * scale, 0xff000000 | theme::FAINT))
                            }),
                    )
                    .when(!notification.whisper.is_empty(), |label| {
                        label.child(
                            div()
                                .line_clamp(2)
                                .text_size(px(12.5 * scale))
                                .line_height(px(16. * scale))
                                .text_color(rgb(theme::MUTED))
                                .child(notification.whisper.clone()),
                        )
                    });
                from_side(div().absolute(), PICTURE / 2.)
                    .top(px((middle + bar.top) * scale))
                    .w(px(bar.width * scale))
                    .h(px((bar.bottom - bar.top) * scale))
                    .child(outline.absolute().inset_0())
                    .child(from_side(text, PICTURE / 2. + GAP))
            });
            root = root.child(
                div()
                    .relative()
                    .w(px(bar.map_or(PICTURE, |bar| PICTURE / 2. + bar.width) * scale))
                    .h(px(middle * 2. * scale))
                    .flex_shrink_0()
                    // The picture is on top of the start of the bar.
                    .children(label)
                    .child(
                        from_side(div().absolute(), 0.)
                            .top(px((middle - PICTURE / 2.) * scale))
                            .child(picture(&notification.icon, shape, picture_side)),
                    ),
            );
        }
        gpui::image_cache(gpui::retain_all("popup-images"))
            .size_full()
            .child(root)
    }
}
/// Plays an alert on a thread of its own. Speech and music need a thread that no other
/// part of the app has set up for its own use, so the shared workers can't play them.
pub fn play_in_background(
    sound: Sound,
    resources: PathBuf,
    preferences: Preferences,
    controller: Arc<Mutex<Controller>>,
) -> async_channel::Receiver<Result<(), String>> {
    let (done, result) = async_channel::bounded(1);
    if preferences.advanced.mute_sound {
        return result;
    }
    let finish = move |played: anyhow::Result<()>| {
        let played = played.map_err(|error| format!("{error:#}"));
        if let Err(error) = &played {
            if let Ok(controller) = controller.lock() {
                controller.note("ERROR", format!("[Shinra] Alert sound: {error}"));
            }
        }
        let _ = done.try_send(played);
    };
    let on_thread = finish.clone();
    let started = std::thread::Builder::new()
        .name("shinra-sound".into())
        .spawn(move || {
            on_thread(com_thread().and_then(|_com| play(sound, resources, preferences)))
        });
    if let Err(error) = started {
        finish(Err(error.into()));
    }
    result
}
/// Sets the current thread up for speech and music until the value is dropped.
fn com_thread() -> anyhow::Result<impl Drop> {
    use windows::Win32::System::Com::*;
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    Ok(Com)
}
/// Lists the app as "Rust Toolbox" in the Windows volume mixer from now on, so that its
/// volume can be set before the first alert. The stream that keeps it there never plays.
pub fn show_in_volume_mixer() {
    use windows::{
        core::w,
        Win32::{Media::Audio::*, System::Com::*},
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    fn open() -> windows::core::Result<()> {
        unsafe {
            CoIncrementMTAUsage()?;
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let stream: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = stream.GetMixFormat()?;
            let opened = stream.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 0, 0, format, None);
            CoTaskMemFree(Some(format.cast()));
            opened?;
            let session: IAudioSessionControl = stream.GetService()?;
            session.SetDisplayName(w!("Rust Toolbox"), std::ptr::null())?;
            // Kept open for as long as the app runs.
            std::mem::forget((stream, session));
        }
        Ok(())
    }
    ONCE.call_once(|| {
        // Without a sound device there is nothing to list.
        let _ = std::thread::Builder::new()
            .name("shinra-mixer".into())
            .spawn(open);
    });
}
/// The alert behind the "Test alert" button.
pub fn test_alert() -> Notify {
    Notify {
        title: "Test alert".into(),
        body: String::new(),
        duration: 4000,
        sound: Some(Sound::Speech {
            text: "Test alert".into(),
            gender: "Female".into(),
            age: "Adult".into(),
            culture: "en-US".into(),
            position: 0,
            volume: 80,
            rate: 0,
        }),
        // Adrenaline Rush, so that the sample has a picture like a real alert.
        icon: "icon_skills.fightingwill_tex".into(),
        priority: 0,
        message: true,
        whisper: String::new(),
        identity: None,
        countdown: None,
    }
}
fn play(sound: Sound, resources: PathBuf, preferences: Preferences) -> anyhow::Result<()> {
    #[cfg(windows)]
    match sound {
        Sound::Beeps(beeps) => {
            for (frequency, duration) in beeps {
                // A beep without a pitch is a pause.
                if frequency == 0 {
                    std::thread::sleep(Duration::from_millis(duration.into()));
                    continue;
                }
                unsafe {
                    windows_sys::Win32::System::Diagnostics::Debug::Beep(
                        frequency.clamp(37, 32767),
                        duration,
                    );
                }
            }
        }
        Sound::Music {
            file,
            volume,
            duration,
        } => {
            let path = if std::path::Path::new(&file).exists() {
                PathBuf::from(file)
            } else {
                resources.join("sound").join(file)
            };
            let alias = format!(
                "shinra_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
            );
            let command = |text: String| -> anyhow::Result<()> {
                let text: Vec<_> = text.encode_utf16().chain(Some(0)).collect();
                let code = unsafe {
                    windows_sys::Win32::Media::Multimedia::mciSendStringW(
                        text.as_ptr(),
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                    )
                };
                anyhow::ensure!(code == 0, "Playing notification music failed: {code}");
                Ok(())
            };
            anyhow::ensure!(
                !path.to_string_lossy().contains('"'),
                "Invalid music filename"
            );
            command(format!(
                "open \"{}\" type mpegvideo alias {alias}",
                path.display()
            ))?;
            let result = (|| {
                command(format!(
                    "setaudio {alias} volume to {}",
                    u32::from(volume.min(100)) * 10
                ))?;
                command(format!("play {alias}"))?;
                std::thread::sleep(Duration::from_millis(duration.max(1)));
                Ok::<_, anyhow::Error>(())
            })();
            let _ = command(format!("close {alias}"));
            result?;
        }
        Sound::Speech {
            text,
            gender,
            age,
            culture,
            position: _,
            volume,
            rate,
        } => unsafe {
            use windows::{
                core::PCWSTR,
                Win32::{Globalization::LocaleNameToLCID, Media::Speech::*, System::Com::*},
            };
            let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
            let category: ISpObjectTokenCategory =
                CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            category.SetId(SPCAT_VOICES, false)?;
            let locale: Vec<u16> = culture.encode_utf16().chain(Some(0)).collect();
            let lcid = LocaleNameToLCID(PCWSTR(locale.as_ptr()), 0);
            let attributes: Vec<u16> = format!("Gender={gender};Age={age};Language={lcid:X}")
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let tokens = category.EnumTokens(PCWSTR::null(), PCWSTR(attributes.as_ptr()))?;
            if let Ok(token) = tokens.Item(0) {
                voice.SetVoice(&token)?;
            }
            voice.SetVolume(volume.min(100))?;
            voice.SetRate(rate.clamp(-10, 10))?;
            let text = if text.chars().count() > preferences.advanced.tts_max_size {
                if preferences.advanced.tts_truncate {
                    text.chars()
                        .take(preferences.advanced.tts_max_size)
                        .collect()
                } else {
                    return Ok(());
                }
            } else {
                text
            };
            let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            voice.Speak(PCWSTR(text.as_ptr()), 0, None)?;
        },
    }
    Ok(())
}
/// Moves a popup to both halves of every monitor and opens it again, the way the player does.
/// Its picture has to stay where it was let go, with the text on the free side. Nothing is shown.
#[cfg(feature = "ui-verify")]
pub(super) async fn exercise_places(
    controller: Arc<Mutex<Controller>>,
    cx: &mut gpui::AsyncApp,
) -> anyhow::Result<Vec<String>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::{
            GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
        },
    };
    let timers = cx.background_executor().clone();
    let wait = |ms| timers.timer(Duration::from_millis(ms));
    let shown = |cx: &mut gpui::AsyncApp| {
        cx.update(|cx| {
            let preferences = controller.lock().unwrap().meter_preferences()?;
            let handle = Popup::open_visible(controller.clone(), 0, &preferences, vec![test_alert()], false, cx)?;
            let hwnd = handle.update(cx, |_, window, _| {
                let raw = HasWindowHandle::window_handle(window).unwrap().as_raw();
                let RawWindowHandle::Win32(raw) = raw else { unreachable!() };
                raw.hwnd.get()
            })?;
            anyhow::Ok((handle, hwnd))
        })
    };
    // The left edge of the picture and the top, and whether the text is left of it.
    let place = |handle: &WindowHandle<Popup>, hwnd: isize, cx: &mut gpui::AsyncApp| {
        let (side, left) = handle.update(cx, |popup, window, _| {
            ((PICTURE * popup_scale(&popup.preferences) * window.scale_factor()).round() as i32, popup.geometry.text_left)
        })?;
        let (mut client, mut corner): (RECT, POINT) = unsafe { std::mem::zeroed() };
        unsafe {
            GetClientRect(hwnd as _, &mut client);
            ClientToScreen(hwnd as _, &mut corner);
        }
        anyhow::Ok((if left { corner.x + client.right - side } else { corner.x }, corner.y, left))
    };
    wait(500).await;
    cx.update(Popup::clear);
    let displays = cx.update(|cx| {
        cx.displays().iter().map(|display| display.bounds()).collect::<Vec<_>>()
    });
    let mut log = Vec::new();
    for display in displays {
        for (right_half, closes_by_itself) in [(false, false), (true, false), (true, true), (false, true)] {
            let (handle, hwnd) = shown(cx)?;
            wait(300).await;
            let middle = f32::from(display.center().x) as i32;
            let x = middle + if right_half { 300 } else { -500 } + 60 * i32::from(closes_by_itself);
            let before = place(&handle, hwnd, cx)?;
            let mut rect: RECT = unsafe { std::mem::zeroed() };
            unsafe { GetWindowRect(hwnd as _, &mut rect) };
            let y = f32::from(display.origin.y) as i32 + 400;
            unsafe {
                SetWindowPos(
                    hwnd as _,
                    std::ptr::null_mut(),
                    x - (before.0 - rect.left),
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
            handle.update(cx, |popup, window, _| {
                popup.geometry.note_move();
                popup.remember_place(window);
                popup.geometry_dirty = true;
                if closes_by_itself {
                    popup.items.clear();
                }
            })?;
            wait(500).await;
            if !closes_by_itself {
                let now = place(&handle, hwnd, cx)?;
                anyhow::ensure!((now.0 - x).abs() <= 1 && now.2 == right_half, "{x} became {now:?}: {log:?}");
                cx.update(Popup::clear);
            }
            wait(100).await;
            let (handle, hwnd) = shown(cx)?;
            wait(500).await;
            let now = place(&handle, hwnd, cx)?;
            log.push(format!("moved to {x},{y}, next one at {now:?}"));
            anyhow::ensure!(
                (now.0 - x).abs() <= 1 && (now.1 - y).abs() <= 1 && now.2 == right_half,
                "Not remembered: {log:?}"
            );
            cx.update(Popup::clear);
            wait(100).await;
        }
    }
    Ok(log)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_bar_is_as_wide_as_its_text_and_ends_like_the_picture() {
        for shape in IconShape::ALL {
            let bar = |text, whisper| Bar::new(shape, text, whisper);
            assert!((bar(120., None).width - bar(40., None).width - 80.).abs() < 0.01);
            assert_eq!(bar(9000., None).text, LONGEST_TEXT);
            for bar in [bar(40., None), bar(80., Some(120.)), bar(80., Some(900.))] {
                let points = bar.outline();
                let tip = points.iter().map(|point| point.0).fold(0., f32::max);
                assert!((tip - bar.width).abs() < 0.2, "{bar:?}");
                // The text never runs over the end.
                let text = PICTURE / 2. + GAP + bar.text;
                assert!(points[1..points.len() - 1].iter().all(|point| point.0 >= text), "{bar:?} {points:?}");
            }
        }
        assert!(Bar::new(IconShape::Rhomb, 80., Some(900.)).text >= LONGEST_WHISPER);
    }
    #[cfg(feature = "ui-verify")]
    #[test]
    fn an_alert_is_drawn_again_only_when_the_settings_change() {
        let root = std::env::temp_dir().join(format!("toolbox-alert-sync-{}", std::process::id()));
        toolbox_native::profile::init_demo(&root).unwrap();
        let controller = Arc::new(Mutex::new(Controller::open(&root).unwrap()));
        let app = gpui::TestAppContext::single();
        let mut preferences = Arc::new(Preferences::default());
        let popup = app.update(|cx| {
            Popup::open_visible(controller, 0, &preferences, vec![test_alert()], false, cx).unwrap().entity(cx).unwrap()
        });
        let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = drawn.clone();
        app.update(|cx| cx.observe(&popup, move |_, _| count.set(count.get() + 1)).detach());
        let polls = |preferences: &Arc<Preferences>| {
            for _ in 0..60 {
                app.update(|cx| Popup::sync_preferences(preferences, cx));
            }
            drawn.take()
        };
        assert_eq!(polls(&preferences), 1);
        assert_eq!(polls(&preferences), 0);
        Arc::make_mut(&mut preferences).advanced.popup_notification.scale = 1.5;
        assert_eq!(polls(&preferences), 1);
        assert_eq!(app.read(|cx| popup.read(cx).preferences.advanced.popup_notification.scale), 1.5);
        drop(popup);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
    /// An alert the way the meter sends it, `ms` before the time in its text is over.
    #[cfg(feature = "ui-verify")]
    fn timed(target: u64, ms: u64) -> Notify {
        use toolbox_native::shinra::events::{Countdown, Identity};
        let now = Instant::now();
        let mut alert = test_alert();
        alert.duration = 60_000;
        alert.identity = Some(Identity { rule: 1, action: 0, target, id: 5 });
        alert.countdown = Some(Countdown {
            title: "Buff {time_left}".into(),
            body: String::new(),
            ends: now + Duration::from_millis(ms),
        });
        alert.count_down(now);
        alert
    }
    #[cfg(feature = "ui-verify")]
    #[test]
    fn a_timer_stays_on_one_card_and_is_drawn_once_a_second() {
        let root = std::env::temp_dir().join(format!("toolbox-alert-timer-{}", std::process::id()));
        toolbox_native::profile::init_demo(&root).unwrap();
        let controller = Arc::new(Mutex::new(Controller::open(&root).unwrap()));
        let app = gpui::TestAppContext::single();
        let batch = vec![timed(2, 3_599_900), test_alert(), timed(3, 3_599_900)];
        let popup = app.update(|cx| {
            Popup::open_visible(controller, 0, &Preferences::default(), batch, false, cx).unwrap().entity(cx).unwrap()
        });
        let lines = || app.read(|cx| popup.read(cx).items.iter().map(|(_, item, _)| line(item).to_owned()).collect::<Vec<_>>());
        // The same second on two players' cards does not make them one.
        assert_eq!(lines(), ["Buff 01:00:00", "Test alert", "Buff 01:00:00"]);
        let before = app.read(|cx| popup.read(cx).items[0].2);
        let ids = || app.read(|cx| popup.read(cx).items.iter().map(|(id, ..)| *id).collect::<Vec<_>>());
        let order = ids();
        let next = timed(2, 1_799_900);
        app.update(|cx| popup.update(cx, |popup, _| popup.push_batch(vec![next, test_alert()])));
        assert_eq!(lines(), ["Buff 00:30:00", "Test alert", "Buff 01:00:00"]);
        assert_eq!(ids(), order);
        assert!(app.read(|cx| popup.read(cx).items[0].2) > before, "It is shown for its whole time again");

        // Without a time in them, alerts and whispers are told apart by what they say.
        let whisper = |text: &str| {
            let mut alert = test_alert();
            alert.title = "Whisper: Player".into();
            alert.whisper = text.into();
            alert
        };
        app.update(|cx| popup.update(cx, |popup, _| popup.push_batch(vec![whisper("hi"), whisper("hello"), whisper("hi")])));
        assert_eq!(lines()[3..], ["Whisper: Player", "Whisper: Player"]);
        // So are those with a time that is not on the screen.
        let hidden = |target| {
            let mut alert = timed(target, 3_599_900);
            let countdown = alert.countdown.as_mut().unwrap();
            countdown.body = std::mem::replace(&mut countdown.title, "Food".into());
            alert.count_down(Instant::now());
            alert
        };
        app.update(|cx| popup.update(cx, |popup, _| popup.push_batch(vec![hidden(4), hidden(5)])));
        assert_eq!(lines()[5..], ["Food"]);

        // Driven by the clock of the popup itself.
        let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = drawn.clone();
        app.update(|cx| cx.observe(&popup, move |_, _| count.set(count.get() + 1)).detach());
        let ticks = |times| {
            for _ in 0..times {
                app.executor().advance_clock(Duration::from_millis(100));
                app.run_until_parked();
            }
            drawn.take()
        };
        ticks(3);
        let sooner = |ms| {
            app.update(|cx| popup.update(cx, |popup, _| {
                // Far from the next second, so that a slow machine does not get there by itself.
                let ends = Instant::now() + Duration::from_millis(ms);
                popup.items[0].1.countdown.as_mut().unwrap().ends = ends;
                popup.items[2].1.countdown.as_mut().unwrap().ends = ends;
            }));
        };
        sooner(59_950);
        assert_eq!(ticks(1), 1);
        assert_eq!(lines()[..3], ["Buff 00:01:00", "Test alert", "Buff 00:01:00"]);
        assert_eq!(ticks(3), 0);
        sooner(58_950);
        assert_eq!(ticks(1), 1);
        assert_eq!(lines()[0], "Buff 00:00:59");
        // It is gone once the time is over, and the others stay.
        let others = lines()[3..].to_vec();
        sooner(0);
        ticks(1);
        assert_eq!(lines()[0], "Test alert");
        assert_eq!(lines()[1..], others);
        assert_eq!(ticks(5), 0);
        drop(popup);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
    /// Silent: speech at no volume. The machine needs a sound device to run it.
    #[test]
    #[ignore = "opens the sound device"]
    fn alerts_play_when_the_calling_thread_was_set_up_by_someone_else() {
        use windows::Win32::System::Com::*;
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
            let mut sound = test_alert().sound.unwrap();
            if let Sound::Speech { volume, .. } = &mut sound {
                *volume = 0;
            }
            show_in_volume_mixer();
            let root = std::env::temp_dir().join(format!("toolbox-meter-sound-{}", std::process::id()));
            let defaults = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/defaults");
            std::fs::create_dir(&root).unwrap();
            for file in ["profile.json", "camera-control.json", "module-catalog.json", "desktop-ui.json"] {
                std::fs::copy(defaults.join(file), root.join(file)).unwrap();
            }
            let controller = Arc::new(Mutex::new(Controller::open(&root).unwrap()));
            let music = std::env::var("SHINRA_MUSIC").ok();
            let music = music.map(|file| Sound::Music { file, volume: 0, duration: 400 });
            for sound in [Some(sound), Some(Sound::Beeps(vec![(0, 300)])), music].into_iter().flatten() {
                let started = Instant::now();
                let name = format!("{sound:?}");
                let result = play_in_background(sound, PathBuf::new(), Preferences::default(), controller.clone());
                assert_eq!(result.recv_blocking().unwrap(), Ok(()), "{name}");
                assert!(started.elapsed() >= Duration::from_millis(300), "{name}");
            }
            if std::env::var_os("SHINRA_HOLD").is_some() { std::thread::sleep(Duration::from_secs(12)); }
        })
        .join()
        .unwrap();
    }
}
