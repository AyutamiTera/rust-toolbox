//! The mod in a game: follows the search at the broker, and asks for the options of each listing
//! one after the other. It only ever asks for pages and tooltips, and never buys anything.
use crate::{
    capture::{Capture, LIST, LOBBY, SEARCH},
    names, Order, Row, Status, View, ID,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use toolbox_plugin::{
    api::{Desk, Packet},
    chat::Chat,
    game_model::Model,
    packet,
    ports::{Millis, Port, Services},
    query::{Broker as Queries, Request, Ticket},
    runtime::{Owner, Runtime},
    settings::Bank,
    Dispatch, FieldValue, HookFilter, HookOptions, ParsedHookOutcome, RawHookOutcome,
};

/// The only version of the game whose broker is known.
const PROTOCOL: u32 = 376012;
const PAGE: &str = "C_TRADE_BROKER_WAITING_ITEM_LIST_PAGE";
const SORT: &str = "C_TRADE_BROKER_WAITING_ITEM_LIST_SORT";
const CLOSE: &str = "C_TRADE_BROKER_CLOSE";
const TOOLTIP: &str = "C_SHOW_ITEM_TOOLTIP_EX";
const ANSWER: &str = "S_SHOW_ITEM_TOOLTIP";
/// Tooltips of listings.
const FROM_BROKER: u64 = 13;
/// Between an answer and the next question.
const PAUSE_MS: u64 = 250;
const TIMEOUT_MS: u64 = 3500;
const MOST_FAILURES: u32 = 3;
const STOPPED: &str = "Stopped.";

struct Lot {
    row: Row,
    dbid: u64,
    item: u32,
    /// The three support options, once they were seen.
    ids: Option<[u32; 3]>,
}
/// One search at the broker.
struct Search {
    key: String,
    pages: BTreeMap<i32, Vec<Lot>>,
    page: i32,
    count: i32,
}
/// What the broker was asked for.
enum Asked {
    Lot { listing: u32, dbid: u64, /** The player looks at it too. */ manual: bool },
    Page(i32),
}
/// Going through all pages.
struct Run {
    player: String,
    seen: HashSet<u32>,
    visited: BTreeSet<i32>,
    failures: u32,
}
/// The names of some options that are still being looked up.
struct Lookup {
    ids: [u32; 3],
    asked: Vec<(bool, Ticket)>,
}
#[derive(Default)]
struct State {
    open: bool,
    times: u64,
    message: String,
    /// The last search of every list, and the one that is open.
    searches: BTreeMap<u64, Search>,
    /// Which searches are shown, the latest last.
    shown: Vec<u64>,
    active: Option<u64>,
    number: u64,
    run: Option<Run>,
    asked: Option<Asked>,
    timer: Option<u64>,
    /// Tells a timer that fires late that it was stopped.
    ticket: u64,
    texts: HashMap<u32, Value>,
    values: HashMap<u32, Value>,
    lookups: Vec<Lookup>,
}
impl State {
    fn active(&mut self) -> Option<&mut Search> {
        self.searches.get_mut(&self.active?)
    }
    fn running(&self) -> bool {
        self.run.is_some()
    }
    fn can_scan(&self) -> bool {
        let search = self.active.and_then(|id| self.searches.get(&id));
        search.is_some_and(|search| search.count > 0 && search.pages.get(&search.page).is_some_and(|lots| lots.iter().any(|lot| !lot.row.group.is_empty())))
    }
    fn forget_unseen(&mut self) {
        let (shown, active) = (&self.shown, self.active);
        self.searches.retain(|id, _| shown.contains(id) || Some(*id) == active);
    }
}

pub struct Mod {
    state: Mutex<State>,
    pub capture: Capture,
    desk: Arc<dyn Desk>,
    pub model: Arc<Model>,
    bank: Arc<Bank>,
    chat: Arc<Chat>,
    prefix: String,
    pub owner: Owner,
    pub clock: Millis,
    pub runtime: Runtime,
    pub queries: Option<(Arc<Queries>, u64)>,
    compatible: AtomicBool,
    looking_up: AtomicBool,
}

fn number(packet: &Packet, name: &str) -> u64 {
    packet.get(name).and_then(FieldValue::as_u64).unwrap_or(0)
}
/// The list at the broker, like "dual", from the raw search.
fn category(bytes: &[u8]) -> String {
    let at = |place: usize| bytes.get(place..place + 2).map(|two| usize::from(u16::from_le_bytes([two[0], two[1]])));
    let (Some(begin), Some(end)) = (at(14), at(16)) else { return String::new() };
    if bytes.len() < 20 || begin < 20 || end <= begin + 2 || end > bytes.len() || end - begin > 120 {
        return String::new();
    }
    let letters: Vec<_> = bytes[begin..end - 2].chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
    let text = String::from_utf16_lossy(&letters);
    if text.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '_') { text } else { String::new() }
}
/// The first three options are random rolls. Only the next three are for support.
fn support(tooltip: &Value) -> Option<[u32; 3]> {
    let sets = tooltip["passivitySets"].as_array()?;
    let index = &tooltip["passivitySet"];
    let set = sets.iter().find(|set| set["index"] == *index).or_else(|| sets.get(index.as_u64()? as usize)).or(sets.first())?;
    let ids = set["passivities"].as_array()?.get(3..6)?;
    let id = |at: usize| ids[at].as_u64().unwrap_or(0) as u32;
    Some([id(0), id(1), id(2)])
}
/// A listing's number as the tooltips have it, from its two halves.
fn dbid(lot: &Value) -> u64 {
    let half = |name: &str| lot[name].as_i64().unwrap_or(0) as u32;
    u64::from(half("unk3")) << 32 | u64::from(half("unk2"))
}

impl Mod {
    pub fn say(&self, dispatch: &mut Dispatch, text: &str) -> Result<()> {
        self.chat.message(dispatch, Some(&self.prefix), text)
    }
    pub fn log(&self, text: &str) {
        self.chat.log(&format!("[{ID}] {text}"));
    }
    fn show(&self, state: &State) {
        let mut rows: Vec<&Row> = Vec::new();
        let mut places = HashMap::new();
        for lot in state.shown.iter().filter_map(|id| state.searches.get(id)).flat_map(|search| search.pages.values().flatten()) {
            if lot.row.group.is_empty() {
                continue;
            }
            // A listing that moved to another page is only shown where it was seen last.
            match places.entry(lot.row.listing) {
                std::collections::hash_map::Entry::Occupied(place) => rows[*place.get()] = &lot.row,
                std::collections::hash_map::Entry::Vacant(place) => {
                    place.insert(rows.len());
                    rows.push(&lot.row);
                }
            }
        }
        let compatible = self.compatible.load(Ordering::Acquire);
        self.desk.show(json!(View {
            open: state.open,
            times: state.times,
            rows: rows.into_iter().cloned().collect(),
            message: if compatible { state.message.clone() } else { format!("This mod only knows the broker of protocol {PROTOCOL}.") },
            search: state.active.unwrap_or(0),
            running: state.running(),
            can_scan: compatible && state.can_scan(),
        }));
    }

    /// Nothing is waited for any more.
    fn release(&self, state: &mut State) {
        if let Some(timer) = state.timer.take() {
            self.runtime.clone().cancel_timer(timer);
        }
        state.ticket += 1;
        state.asked = None;
    }
    fn cancel(&self, state: &mut State, message: &str) {
        self.release(state);
        if state.run.take().is_some() && !message.is_empty() {
            state.message = message.into();
        }
    }
    fn after(self: &Arc<Self>, state: &mut State, delay: u64, then: fn(&Arc<Self>, &mut Dispatch)) {
        state.ticket += 1;
        let (this, ticket) = (self.clone(), state.ticket);
        let timer = self.runtime.clone().timer(&self.owner, delay, None, move |_, dispatch, _| {
            {
                let mut state = this.state.lock().unwrap();
                if state.ticket != ticket {
                    return Ok(());
                }
                state.timer = None;
            }
            then(&this, dispatch);
            Ok(())
        });
        state.timer = timer.ok();
    }

    fn begin(&self, key: Option<String>) {
        let state = &mut *self.state.lock().unwrap();
        self.cancel(state, "");
        state.number += 1;
        let key = key.filter(|key| !key.is_empty()).unwrap_or_else(|| "other".into());
        state.active = Some(state.number);
        state.searches.insert(state.number, Search { key, pages: BTreeMap::new(), page: -1, count: 0 });
        state.forget_unseen();
        state.message = "Waiting for the listings…".into();
        self.show(state);
    }
    fn close(&self, state: &mut State) {
        self.cancel(state, "");
        state.active = None;
        state.message = "The broker is closed. These are the last results.".into();
    }
    fn clear(&self, state: &mut State) {
        self.cancel(state, "");
        (state.active, state.shown) = (None, Vec::new());
        state.message = "The list is empty. Search again at the broker.".into();
        state.forget_unseen();
    }

    fn list(self: &Arc<Self>, packet: &Value) {
        let state = &mut *self.state.lock().unwrap();
        let Some(id) = state.active else { return };
        let (page, count) = (packet["page"].as_i64().unwrap_or(-1) as i32, packet["pageCount"].as_i64().unwrap_or(-1) as i32);
        let listings = packet["listings"].as_array().filter(|_| page >= 0 && count >= 0 && page < count.max(1));
        let Some(listings) = listings else {
            self.cancel(state, "The page couldn't be read.");
            return self.show(state);
        };
        let expected = matches!(state.asked, Some(Asked::Page(asked)) if asked == page);
        if state.running() && !expected {
            self.cancel(state, "");
        }
        if expected {
            self.release(state);
        }
        let search = state.searches.get_mut(&id).expect("the open search is always there");
        let mut known: HashMap<_, _> = search.pages.remove(&page).unwrap_or_default().into_iter().map(|lot| (lot.row.listing, lot)).collect();
        (search.page, search.count) = (page, count);
        search.pages.retain(|page, _| *page < count);
        let data = self.model.me.data();
        let lots: Vec<_> = listings
            .iter()
            .enumerate()
            .map(|(at, listed)| {
                let (listing, item, dbid) = (listed["listing"].as_u64().unwrap_or(0) as u32, listed["item"].as_u64().unwrap_or(0) as u32, dbid(listed));
                let info = data.get("items", item.into());
                let get = |key: &str| info.as_ref().and_then(|info| info.lock().unwrap().get(key)?.as_str().map(str::to_owned)).unwrap_or_default();
                let name = Some(get("name")).filter(|name| !name.is_empty()).unwrap_or_else(|| format!("#{item}"));
                // What is known about a listing stays when its page comes again.
                let old = known.remove(&listing).filter(|lot| lot.dbid == dbid && lot.item == item);
                let (old, ids) = old.map_or((Row::default(), None), |lot| (lot.row, lot.ids));
                let row = Row {
                    search: id,
                    page,
                    place: at + 1,
                    listing,
                    group: names::group(&name, &get("combatItemType")).into(),
                    kind: names::kind(&name, &search.key),
                    variant: names::variant(&name).into(),
                    seller: listed["name"].as_str().unwrap_or("").into(),
                    price: listed["price"].as_i64().unwrap_or(0),
                    buyout: listed["buyout"].as_i64().unwrap_or(0),
                    name,
                    ..old
                };
                Lot { row, dbid, item, ids }
            })
            .collect();
        let (none, gear) = (lots.is_empty(), lots.iter().any(|lot| !lot.row.group.is_empty()));
        search.pages.insert(page, lots);
        let searches = &state.searches;
        let key = &searches[&id].key;
        state.shown.retain(|other| *other != id && searches[other].key != *key);
        state.shown.push(id);
        state.forget_unseen();
        if state.running() {
            self.after(state, PAUSE_MS, Self::next);
        } else {
            state.message = if none {
                "No listings."
            } else if gear {
                "Read all pages, or point at the items in the broker one by one."
            } else {
                "No weapons or armor here. Pick another list at the broker, or wait until the item names are loaded."
            }
            .into();
        }
        self.show(state);
    }
    /// The options of a listing came. True if only this mod asked for them.
    fn tooltip(self: &Arc<Self>, packet: &Packet) -> bool {
        if number(packet, "type") != FROM_BROKER {
            return false;
        }
        let state = &mut *self.state.lock().unwrap();
        let (dbid, item) = (number(packet, "dbid"), number(packet, "id") as u32);
        let Some(search) = state.active() else { return false };
        let lots = search.pages.get_mut(&search.page);
        let Some(lot) = lots.and_then(|lots| lots.iter_mut().find(|lot| lot.dbid == dbid && lot.item == item)).filter(|lot| !lot.row.group.is_empty()) else {
            return false;
        };
        let ids = support(&Value::Object(toolbox_plugin::game_model::packet(packet)));
        let row = &mut lot.row;
        (lot.ids, row.checked) = (ids, ids.is_some());
        (row.stats, row.effect, row.effect_color) = (Vec::new(), String::new(), String::new());
        row.status = match ids {
            Some([0, 0, 0]) => Status::None,
            Some(ids) if !ids.contains(&0) => Status::Loading,
            _ => Status::Unknown,
        };
        let (listing, wanted) = (row.listing, (row.status == Status::Loading).then_some(ids).flatten());
        let (own, silent) = match state.asked {
            Some(Asked::Lot { listing: asked, manual, .. }) if asked == listing => (true, !manual),
            _ => (false, false),
        };
        if own {
            self.release(state);
        }
        if let Some(ids) = wanted {
            self.look_up(state, ids);
        }
        if own && state.running() {
            self.after(state, PAUSE_MS, Self::next);
        }
        self.show(state);
        silent
    }

    /// Asks the game's files for the texts and values that aren't known yet.
    fn look_up(&self, state: &mut State, ids: [u32; 3]) {
        if state.lookups.iter().any(|lookup| lookup.ids == ids) {
            return;
        }
        let mut asked = Vec::new();
        for (texts, table, ids, fields) in [
            (true, "StrSheet_Passivity/String", &ids[..], json!(["id", "name", "tooltip"])),
            (false, "Passivity/Passive", &ids[1..], json!(["id", "value", "method", "type"])),
        ] {
            let cache = if texts { &state.texts } else { &state.values };
            let missing: BTreeSet<_> = ids.iter().filter(|id| !cache.contains_key(id)).collect();
            let Some((queries, client)) = self.queries.as_ref().filter(|_| !missing.is_empty()) else { continue };
            let request = Request { query: format!("/{table}@id=?"), arguments: json!([missing]), find_all: true, children: false, attribute_filter: fields };
            if let Ok(ticket) = queries.request(*client, &self.owner, request, TIMEOUT_MS) {
                asked.push((texts, ticket));
            }
        }
        state.lookups.push(Lookup { ids, asked });
        self.looking_up.store(true, Ordering::Release);
    }
    fn go_on_looking_up(&self) {
        let state = &mut *self.state.lock().unwrap();
        let mut news = false;
        for mut lookup in std::mem::take(&mut state.lookups) {
            let mut failed = false;
            lookup.asked.retain(|(texts, ticket)| {
                let Some(reply) = ticket.poll() else { return true };
                let cache = if *texts { &mut state.texts } else { &mut state.values };
                let nodes = match reply {
                    Ok(Value::Array(nodes)) => nodes,
                    Ok(node) => vec![node],
                    Err(_) => {
                        failed = true;
                        Vec::new()
                    }
                };
                for mut node in nodes {
                    let row = node["attributes"].take();
                    let id = row["id"].as_u64().or_else(|| row["id"].as_str()?.parse().ok()).unwrap_or(0);
                    if id > 0 {
                        cache.insert(id as u32, row);
                    }
                }
                false
            });
            if !lookup.asked.is_empty() && !failed {
                state.lookups.push(lookup);
                continue;
            }
            news = true;
            let ids = lookup.ids;
            let empty = Value::Null;
            let text = |id: u32| state.texts.get(&id).unwrap_or(&empty);
            let effect = names::effect(text(ids[0]));
            let color = names::rank_color(text(ids[0]));
            let stats: Vec<_> = ids[1..].iter().map(|id| names::stat(text(*id), state.values.get(id).unwrap_or(&empty))).collect();
            let status = if !failed && !effect.is_empty() && stats.iter().all(Option::is_some) { Status::Ok } else { Status::Unknown };
            for lot in state.searches.values_mut().flat_map(|search| search.pages.values_mut().flatten()) {
                if lot.ids == Some(ids) && lot.row.status == Status::Loading {
                    lot.row.status = status;
                    if !failed {
                        (lot.row.effect, lot.row.effect_color, lot.row.stats) = (effect.clone(), color.clone(), stats.clone());
                    }
                }
            }
        }
        self.looking_up.store(!state.lookups.is_empty(), Ordering::Release);
        if news {
            self.show(state);
        }
    }

    fn scan(self: &Arc<Self>) {
        let state = &mut *self.state.lock().unwrap();
        if state.running() {
            return;
        }
        let player = self.model.me.snapshot()["name"].as_str().unwrap_or("").to_owned();
        if !self.compatible.load(Ordering::Acquire) || !state.can_scan() {
            state.message = "First open a list of weapons or armor at the broker.".into();
        } else if player.is_empty() {
            state.message = "Your character's name isn't known. Log in again.".into();
        } else {
            state.run = Some(Run { player, seen: HashSet::new(), visited: BTreeSet::new(), failures: 0 });
            state.message = "Reading…".into();
            self.after(state, PAUSE_MS, Self::next);
        }
        self.show(state);
    }
    /// The next listing without options, or the next page, or the end.
    fn next(self: &Arc<Self>, dispatch: &mut Dispatch) {
        let (name, version, data) = {
            let state = &mut *self.state.lock().unwrap();
            let Some((id, run)) = state.active.zip(state.run.as_mut()) else { return };
            let search = &state.searches[&id];
            run.visited.insert(search.page);
            let empty = Vec::new();
            let lots = search.pages.get(&search.page).unwrap_or(&empty);
            state.message = format!("Reading page {} of {}", search.page + 1, search.count);
            let open = |lot: &&Lot| {
                !lot.row.group.is_empty() && !run.seen.contains(&lot.row.listing) && !matches!(lot.row.status, Status::Ok | Status::None | Status::Loading)
            };
            let what = if let Some(lot) = lots.iter().find(open) {
                run.seen.insert(lot.row.listing);
                state.message += &format!(", listing {} of {}", lot.row.place, lots.len());
                state.asked = Some(Asked::Lot { listing: lot.row.listing, dbid: lot.dbid, manual: false });
                let owner = json!({"serverId":0,"playerId":0xffff_ffff_u32,"name":run.player});
                (TOOLTIP, 4, json!({"type":FROM_BROKER,"dbid":lot.dbid,"extraValue":lot.row.listing,"compareWith":0,"owner":owner}))
            } else if let Some(page) = (0..search.count).find(|page| !run.visited.contains(page)) {
                state.asked = Some(Asked::Page(page));
                (PAGE, 1, json!({"page":page}))
            } else {
                let pages = run.visited.len();
                self.cancel(state, &format!("Done. Pages read: {pages}."));
                return self.show(state);
            };
            self.after(state, TIMEOUT_MS, Self::no_answer);
            self.show(state);
            what
        };
        if !matches!(packet::send(dispatch, name, version, data), Ok(true)) {
            let state = &mut *self.state.lock().unwrap();
            self.cancel(state, &format!("{name} couldn't be sent."));
            self.show(state);
        }
    }
    fn no_answer(self: &Arc<Self>, _: &mut Dispatch) {
        let state = &mut *self.state.lock().unwrap();
        let asked = state.asked.take();
        self.release(state);
        if let (Some(Asked::Lot { listing, .. }), Some(run)) = (asked, &mut state.run) {
            run.failures += 1;
            let again = run.failures < MOST_FAILURES;
            let lots = state.active().into_iter().flat_map(|search| search.pages.values_mut().flatten());
            for lot in lots.filter(|lot| lot.row.listing == listing) {
                lot.row.status = Status::Timeout;
            }
            if again {
                self.after(state, PAUSE_MS, Self::next);
                return self.show(state);
            }
        }
        self.cancel(state, "The broker doesn't answer. Search again, or point at the items one by one.");
        self.show(state);
    }
    fn go(&self, dispatch: &mut Dispatch, search: u64, page: i32) {
        let able = {
            let state = self.state.lock().unwrap();
            let known = state.searches.get(&search).is_some_and(|search| search.pages.contains_key(&page));
            !state.running() && self.compatible.load(Ordering::Acquire) && state.active == Some(search) && known
        };
        if able {
            if let Err(error) = packet::send(dispatch, PAGE, 1, json!({"page":page})) {
                self.log(&format!("{error:#}"));
            }
        }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let news = {
            let state = &mut *self.state.lock().unwrap();
            let before = (state.open, state.times);
            change(state);
            self.show(state);
            before != (state.open, state.times)
        };
        if news {
            self.bank.wake_windows();
        }
    }
    fn open(&self) {
        self.change(|state| {
            state.open = true;
            state.times += 1;
        });
    }
    fn obey(self: &Arc<Self>, dispatch: &mut Dispatch, order: Order) {
        match order {
            Order::Open => self.open(),
            Order::Scan => self.scan(),
            Order::Stop => self.change(|state| self.cancel(state, STOPPED)),
            Order::Clear => self.change(|state| self.clear(state)),
            Order::Go(search, page) => self.go(dispatch, search, page),
            Order::Closed(times) => self.change(|state| {
                if state.times == times {
                    state.open = false;
                    self.cancel(state, STOPPED);
                }
            }),
        }
    }
    fn poll(self: &Arc<Self>, dispatch: &mut Dispatch) {
        for order in self.desk.orders() {
            match serde_json::from_value(order) {
                Ok(order) => self.obey(dispatch, order),
                Err(error) => self.log(&format!("{error}")),
            }
        }
        if self.looking_up.load(Ordering::Acquire) {
            self.go_on_looking_up();
        }
        self.go_on_capturing(dispatch);
    }
    fn command(self: &Arc<Self>, dispatch: &mut Dispatch, args: &[String]) -> Result<()> {
        match args.first().map(|arg| arg.to_lowercase()).unwrap_or_default().as_str() {
            "" | "open" => self.open(),
            "scan" => {
                self.scan();
                let message = self.state.lock().unwrap().message.clone();
                self.say(dispatch, &message)?;
            }
            "clear" => self.obey(dispatch, Order::Clear),
            "stop" | "off" => {
                self.obey(dispatch, Order::Stop);
                if !self.stop_capture(dispatch, "command") {
                    self.say(dispatch, STOPPED)?;
                }
            }
            "start" | "sample" | "on" => self.start_capture(dispatch)?,
            _ => self.tell_capture(dispatch)?,
        }
        Ok(())
    }
    /// Listens at the broker. False if this version of the game has something else there.
    fn listen(self: &Arc<Self>, dispatch: &mut Dispatch) -> bool {
        let mut runtime = self.runtime.clone();
        let owner = &self.owner;
        let options = || HookOptions { order: 10., filter: HookFilter::default(), once: false };
        let mut hooks = Vec::new();
        let this = self.clone();
        hooks.push(runtime.hook_raw(owner, dispatch, SEARCH, options(), move |_, _, bytes, _, _, _| {
            this.begin(Some(category(bytes)));
            RawHookOutcome::Pass
        }));
        let this = self.clone();
        hooks.push(runtime.hook_event(owner, dispatch, SORT, options(), move |_, _| {
            let key = this.state.lock().unwrap().active().map(|search| search.key.clone());
            this.begin(key);
            None
        }));
        let this = self.clone();
        hooks.push(runtime.hook_event(owner, dispatch, PAGE, options(), move |_, _| {
            this.change(|state| this.cancel(state, "You changed the page yourself."));
            None
        }));
        let this = self.clone();
        hooks.push(runtime.hook_parsed_readonly(owner, dispatch, LIST, 1, options(), move |_, packet, _, _| {
            this.list(&Value::Object(toolbox_plugin::game_model::packet(packet)));
            None
        }));
        let this = self.clone();
        hooks.push(runtime.hook_parsed_readonly(owner, dispatch, TOOLTIP, 4, options(), move |_, packet, _, _| {
            if number(packet, "type") == FROM_BROKER {
                if let Some(Asked::Lot { dbid, manual, .. }) = &mut this.state.lock().unwrap().asked {
                    *manual |= *dbid == number(packet, "dbid");
                }
            }
            None
        }));
        let this = self.clone();
        hooks.push(runtime.hook_parsed(owner, dispatch, ANSWER, 14, options(), move |_, packet, _, _| {
            if this.tooltip(packet) { ParsedHookOutcome::Silenced } else { ParsedHookOutcome::Pass }
        }));
        let this = self.clone();
        hooks.push(runtime.hook_event(owner, dispatch, CLOSE, options(), move |_, _| {
            this.change(|state| this.close(state));
            None
        }));
        let this = self.clone();
        hooks.push(runtime.hook_event(owner, dispatch, LOBBY, options(), move |_, _| {
            this.change(|state| {
                this.close(state);
                state.shown.clear();
                state.forget_unseen();
                state.open = false;
            });
            None
        }));
        hooks.iter().all(Result::is_ok) && dispatch.protocol_version() == PROTOCOL
    }
}

pub fn install(
    root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    clock: Millis,
    services: &Services,
) -> Result<Port> {
    start(root, runtime, owner, dispatch, chat, clock, services).map(|(port, _)| port)
}
fn start(
    root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    clock: Millis,
    services: &Services,
) -> Result<(Port, Arc<Mod>)> {
    let model = services.model.clone().context("Broker Checker requires native game state")?;
    let settings = services.settings.get(ID)?;
    let client = services.client.as_ref();
    let wake = client.map(|client| client.queries.bind_waker(owner, services.wake.clone())).transpose()?;
    let this = Arc::new(Mod {
        state: Mutex::new(State { message: "Search for weapons or armor at the broker.".into(), ..State::default() }),
        capture: Capture::new(root.join("modules").join(ID).join("logs"), client.map_or(String::new(), |client| client.language.clone())),
        desk: services.settings.open_desk(ID, client.map_or(0, |client| client.game_pid.into())),
        model,
        bank: services.settings.clone(),
        chat,
        prefix: services.label(ID, "Broker Checker"),
        owner: owner.clone(),
        clock,
        runtime: runtime.clone(),
        queries: client.map(|client| (client.queries.clone(), client.client_id)),
        compatible: AtomicBool::new(false),
        looking_up: AtomicBool::new(false),
    });
    let known = this.listen(dispatch);
    this.compatible.store(known, Ordering::Release);
    this.change(|_| ());
    let asked = this.clone();
    runtime.register_command(owner, &["bc", "brokercheck"], move |_, dispatch, args| {
        asked.command(dispatch, args)?;
        Ok(json!(null))
    })?;

    let mut port = Port::new(owner);
    let poll = this.clone();
    port.poll = Some(Arc::new(move |dispatch| {
        poll.poll(dispatch);
        Ok(())
    }));
    let end = this.clone();
    port.cleanup = Some(Arc::new(move || {
        let _keep = &wake;
        end.end_capture();
    }));
    port.settings = Some(settings);
    Ok((port, this))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
