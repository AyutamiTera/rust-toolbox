//! Broker Checker 0.4: reads the support options of the weapons and armor in a broker search and
//! shows the ones that are wanted in a window of its own.
//!
//! The mod asks the broker and lays out a `View`. The app draws the window from the `Screen`.
#[cfg(feature = "mod")]
mod capture;
#[cfg(feature = "mod")]
mod engine;
#[cfg(feature = "mod")]
mod names;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use toolbox_plugin::{api, desk::Desk, settings::Settings};

pub const ID: &str = "broker-checker";
pub const SETTINGS: &str = include_str!("../../../release/modules/broker-checker/config.json");
/// The four lists of the window. Each keeps its own filter.
pub const GROUPS: [&str; 4] = ["Weapon", "Chest", "Hands", "Feet"];
pub const VARIANTS: [&str; 2] = ["Магические", "Героические"];

pub fn defaults() -> Value {
    json!({"group":GROUPS[0],"filters":{}})
}

/// How far a listing is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Waiting,
    /// The broker didn't answer.
    Timeout,
    /// The names of the options are being looked up.
    Loading,
    Ok,
    /// It has no support options.
    None,
    /// Some of it couldn't be read.
    Unknown,
}
impl Status {
    pub fn text(self) -> &'static str {
        match self {
            Self::Waiting => "Not checked",
            Self::Timeout => "No answer",
            Self::Loading => "Reading names…",
            Self::Ok => "",
            Self::None => "No support options",
            Self::Unknown => "Incomplete",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stat {
    pub name: String,
    pub value: f64,
    /// The color of its rank in the game, like "#00BFFF".
    pub color: String,
}
/// One listing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    /// The search it came from. Goes up with every search.
    pub search: u64,
    /// From 0.
    pub page: i32,
    /// From 1.
    pub place: usize,
    pub listing: u32,
    pub name: String,
    pub seller: String,
    /// One of `GROUPS`, or empty.
    pub group: String,
    pub kind: String,
    /// One of `VARIANTS`, or empty.
    pub variant: String,
    pub price: i64,
    pub buyout: i64,
    pub status: Status,
    /// The options were seen, even if there are none.
    pub checked: bool,
    pub effect: String,
    pub effect_color: String,
    pub stats: Vec<Option<Stat>>,
}
/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub open: bool,
    /// How often `bc` was typed. The window comes to the front with each.
    pub times: u64,
    pub rows: Vec<Row>,
    pub message: String,
    /// The search that is open at the broker, or 0.
    pub search: u64,
    pub running: bool,
    pub can_scan: bool,
}
/// What the window asks of the mod.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order {
    Open,
    Scan,
    Stop,
    Clear,
    /// Shows a page of a search in the game.
    Go(u64, i32),
    /// The player closed the window that was opened as this one.
    Closed(u64),
}

/// What is wanted in one of the lists. Empty means everything.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filter {
    pub kind: String,
    pub variant: String,
    pub effect: String,
    pub a: String,
    pub min_a: String,
    pub b: String,
    pub min_b: String,
    /// "", "cheap" or "dear".
    pub sort: String,
}
/// What someone typed as a minimum. Nothing means 0; `None` means it isn't a number.
pub fn minimum(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() {
        return Some(0.);
    }
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    let dots = text.bytes().filter(|sign| *sign == b'.').count();
    (digits > 0 && dots <= 1 && digits + dots == text.len()).then(|| text.parse().ok()).flatten().filter(|number: &f64| number.is_finite())
}
impl Filter {
    /// The minimums, or `None` if one of them isn't a number. Without a stat there is none.
    pub fn minimums(&self) -> [Option<f64>; 2] {
        let of = |stat: &str, text: &str| if stat.is_empty() { Some(0.) } else { minimum(text) };
        [of(&self.a, &self.min_a), of(&self.b, &self.min_b)]
    }
    fn wants(&self, row: &Row, [min_a, min_b]: [f64; 2]) -> bool {
        let same = |wanted: &str, has: &str| wanted.is_empty() || wanted == has;
        if !same(&self.kind, &row.kind) || !same(&self.variant, &row.variant) || !same(&self.effect, &row.effect) {
            return false;
        }
        let stat = |at: usize| row.stats.get(at).and_then(Option::as_ref);
        let has = |at: usize, name: &str, min: f64| name.is_empty() || stat(at).is_some_and(|stat| stat.name == name && stat.value >= min);
        // Each option is used for only one of the two, in any order.
        has(0, &self.a, min_a) && has(1, &self.b, min_b) || has(1, &self.a, min_a) && has(0, &self.b, min_b)
    }
    /// Which of the listings of this group fit, sorted. `None` if a minimum isn't a number.
    pub fn find(&self, rows: &[Row], group: &str) -> Option<Vec<usize>> {
        let [Some(a), Some(b)] = self.minimums() else { return None };
        let mut found: Vec<_> = (0..rows.len()).filter(|at| rows[*at].group == group && self.wants(&rows[*at], [a, b])).collect();
        match self.sort.as_str() {
            "cheap" => found.sort_by_key(|at| rows[*at].buyout),
            "dear" => found.sort_by_key(|at| Reverse(rows[*at].buyout)),
            _ => found.sort_by_key(|at| (Reverse(rows[*at].search), rows[*at].page, rows[*at].place)),
        }
        Some(found)
    }
}
/// The filters that were saved, in the order of `GROUPS`, and the list that was open.
pub fn saved_filters(data: &Value) -> (usize, [Filter; 4]) {
    let open = GROUPS.iter().position(|group| data["group"] == *group).unwrap_or(0);
    (open, GROUPS.map(|group| Filter::deserialize(&data["filters"][group]).unwrap_or_default()))
}
/// A price in whole gold, rounded, like "12,345 g".
pub fn gold(copper: i64) -> String {
    format!("{} g", grouped(&((i128::from(copper) + 5000).div_euclid(10_000)).to_string()))
}
/// A value like "5,271" or "0.051".
pub fn amount(value: f64) -> String {
    let text = format!("{value:.6}");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let part = part.trim_end_matches('0');
    let whole = grouped(whole);
    if part.is_empty() { whole } else { format!("{whole}.{part}") }
}
fn grouped(number: &str) -> String {
    let (sign, digits) = number.strip_prefix('-').map_or(("", number), |digits| ("-", digits));
    let mut text = sign.to_owned();
    for (at, digit) in digits.char_indices() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The window's end of the desk.
pub struct Screen {
    /// Its bell rings whenever the view changes.
    pub desk: Arc<Desk>,
    pub settings: Arc<Settings>,
    shown: Mutex<(Arc<Value>, Arc<View>)>,
    /// The last window that was closed. The mod may not know it yet.
    closed: AtomicU64,
    /// The other end, if there is no mod.
    sample: Option<Arc<dyn api::Desk>>,
}
impl Screen {
    pub fn new(desk: Arc<Desk>, settings: Arc<Settings>) -> Arc<Self> {
        Arc::new(Self::over(desk, settings))
    }
    fn over(desk: Arc<Desk>, settings: Arc<Settings>) -> Self {
        Self { desk, settings, shown: Mutex::default(), closed: AtomicU64::new(0), sample: None }
    }
    pub fn view(&self) -> Arc<View> {
        let now = self.desk.view();
        let mut shown = self.shown.lock().unwrap();
        if !Arc::ptr_eq(&shown.0, &now) {
            *shown = (now.clone(), Arc::new(View::deserialize(&*now).unwrap_or_default()));
        }
        shown.1.clone()
    }
    pub fn is_open(&self) -> bool {
        let view = self.view();
        view.open && view.times != self.closed.load(Ordering::Acquire)
    }
    pub fn send(&self, order: &Order) {
        self.desk.send(json!(order));
    }
    /// The window was closed.
    pub fn close(&self) {
        let times = self.view().times;
        self.closed.store(times, Ordering::Release);
        self.send(&Order::Closed(times));
    }
    pub fn save(&self, group: usize, filters: &[Filter; 4]) -> Result<()> {
        let filters: serde_json::Map<_, _> = GROUPS.iter().zip(filters).map(|(group, filter)| ((*group).to_owned(), json!(filter))).collect();
        self.settings.mutate(true, |data| {
            data["group"] = json!(GROUPS[group]);
            data["filters"] = Value::Object(filters.clone());
            Ok(())
        })
    }
    /// A screen without a game, for tests and pictures.
    #[doc(hidden)]
    pub fn sample(settings: Arc<Settings>, view: &View) -> Arc<Self> {
        let desk = Desk::new(ID, 0, Arc::new(|| ()));
        let screen = Self { sample: Some(desk.seat()), ..Self::over(desk, settings) };
        screen.show_sample(view);
        Arc::new(screen)
    }
    #[doc(hidden)]
    pub fn show_sample(&self, view: &View) {
        if let Some(desk) = &self.sample {
            desk.show(json!(view));
        }
    }
    #[doc(hidden)]
    pub fn sample_orders(&self) -> Vec<Order> {
        let orders = self.sample.as_ref().map(|desk| desk.orders()).unwrap_or_default();
        orders.into_iter().map(|order| serde_json::from_value(order).unwrap()).collect()
    }
}

#[cfg(feature = "mod")]
toolbox_plugin::export!("broker-checker", toolbox_plugin_broker_checker, engine::install);

#[cfg(test)]
mod tests {
    use super::*;

    fn row(stats: [(&str, f64); 2]) -> Row {
        let stats = stats.map(|(name, value)| Some(Stat { name: name.into(), value, color: String::new() })).into();
        Row { group: "Weapon".into(), kind: "Парные клинки".into(), effect: "Volley IV".into(), status: Status::Ok, stats, ..Row::default() }
    }

    #[test]
    fn filters_take_the_two_stats_in_any_order_but_once() {
        let rows = [row([("Power", 5271.), ("Crit", 0.051)]), row([("Crit", 0.04), ("Power", 5271.)]), row([("Power", 100.), ("Power", 200.)])];
        let count = |a: &str, min_a: &str, b: &str, min_b: &str| {
            let filter = Filter { a: a.into(), min_a: min_a.into(), b: b.into(), min_b: min_b.into(), ..Filter::default() };
            filter.find(&rows, "Weapon").map(|rows| rows.len())
        };
        assert_eq!(count("", "", "", ""), Some(3));
        assert_eq!(count("Power", "5271", "", ""), Some(2));
        assert_eq!(count("Power", "", "Crit", "0,051"), Some(1));
        assert_eq!(count("Crit", "", "Power", ""), Some(2));
        assert_eq!(count("Power", "", "Power", "150"), Some(1));
        assert_eq!(count("Power", "150", "Power", "150"), Some(0));
        assert_eq!(count("Power", "a lot", "", ""), None);
        // Without a stat, its minimum doesn't count.
        assert_eq!(count("", "a lot", "", ""), Some(3));
        let kind = Filter { kind: "Bow".into(), ..Filter::default() };
        assert_eq!((kind.find(&rows, "Weapon").unwrap().len(), Filter::default().find(&rows, "Feet").unwrap().len()), (0, 0));
    }

    #[test]
    fn listings_are_sorted_by_page_or_price() {
        let row = |search, page, place, buyout| Row { group: "Weapon".into(), search, page, place, buyout, ..Row::default() };
        let rows = [row(1, 0, 1, 30), row(2, 1, 1, 10), row(2, 0, 2, 20)];
        let order = |sort: &str| Filter { sort: sort.into(), ..Filter::default() }.find(&rows, "Weapon").unwrap().iter().map(|at| rows[*at].buyout).collect::<Vec<_>>();
        assert_eq!((order(""), order("cheap"), order("dear")), (vec![20, 10, 30], vec![10, 20, 30], vec![30, 20, 10]));
    }

    #[test]
    fn numbers_read_and_look_like_in_the_window() {
        for (text, number) in [("", Some(0.)), (" 1,5 ", Some(1.5)), (".5", Some(0.5)), ("5.", Some(5.)), ("-1", None), (".", None), ("1e5", None), ("1.2.3", None)] {
            assert_eq!(minimum(text), number, "{text}");
        }
        assert_eq!((gold(123_455_000), gold(4999), gold(12_345_678_900_000)), ("12,346 g".into(), "0 g".into(), "1,234,567,890 g".into()));
        assert_eq!((amount(5271.), amount(0.051), amount(-1234.5)), ("5,271".into(), "0.051".into(), "-1,234.5".into()));
    }

    #[test]
    fn the_window_keeps_its_filters_and_stays_closed_until_the_next_time() {
        let root = tempfile::tempdir().unwrap();
        let settings = toolbox_native::settings::Settings::load(&root.path().join("config.json"), ID).unwrap();
        assert_eq!(serde_json::from_str::<Value>(SETTINGS).unwrap(), defaults());
        assert_eq!(settings.data(), defaults());
        let mut view = View { open: true, times: 1, ..View::default() };
        let screen = Screen::sample(settings.clone(), &view);
        assert!(screen.is_open());
        let (_, mut filters) = saved_filters(&settings.data_shared());
        filters[2].min_a = "7".into();
        screen.save(2, &filters).unwrap();
        assert_eq!(saved_filters(&settings.data_shared()), (2, filters));
        screen.close();
        assert_eq!((screen.is_open(), screen.sample_orders()), (false, vec![Order::Closed(1)]));
        view.times = 2;
        screen.show_sample(&view);
        assert!(screen.is_open());
    }
}
