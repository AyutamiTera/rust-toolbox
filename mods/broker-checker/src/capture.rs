//! `bc start`: writes the broker's packets into a file for three minutes, to look into problems.
use crate::engine::Mod;
use anyhow::Result;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use toolbox_plugin::{
    query::{Request, Ticket},
    Dispatch, HookFilter, HookOptions, RawHookOutcome,
};

pub const SEARCH: &str = "C_TRADE_BROKER_WAITING_ITEM_LIST_NEW";
pub const LIST: &str = "S_TRADE_BROKER_WAITING_ITEM_LIST";
pub const LOBBY: &str = "S_RETURN_TO_LOBBY";
const CLOSE: &str = "C_TRADE_BROKER_CLOSE";
const REQUESTS: [&str; 4] = ["C_SHOW_ITEM_TOOLTIP_EX", "C_SHOW_ITEM_TOOLTIP", "C_REQUEST_NONDB_MYTHICITEM_TOOLTIP", "C_REQUEST_NONDB_ITEM_INFO"];
const ANSWERS: [&str; 2] = ["S_SHOW_ITEM_TOOLTIP", "S_REPLY_NONDB_ITEM_INFO"];
const REST: [&str; 6] = [SEARCH, "C_TRADE_BROKER_WAITING_ITEM_LIST_PAGE", "C_TRADE_BROKER_WAITING_ITEM_LIST_SORT", LIST, CLOSE, LOBBY];
const MOST_PACKETS: u32 = 120;
const LENGTH_MS: u64 = 180_000;
/// How long the texts for what was seen may take at the end.
const TEXTS_MS: u64 = 6000;
const LOOKUP: usize = 320;
/// The texts of options, wherever this version of the game keeps them.
const TEXTS: [&str; 4] = ["StrSheet_Passivity/String", "StrSheet_Passive/String", "StrSheet_ItemPassive/String", "StrSheet_ItemOption/String"];

pub struct Capture {
    folder: PathBuf,
    language: String,
    session: Mutex<Option<Session>>,
}
impl Capture {
    pub fn new(folder: PathBuf, language: String) -> Self {
        Self { folder, language, session: Mutex::default() }
    }
}
struct Tip {
    dbid: u64,
    options: Vec<u32>,
    bytes: Vec<u8>,
}
/// One table that is asked for in parts at the end.
struct Table {
    name: &'static str,
    ids: VecDeque<u32>,
    children: bool,
    fields: Value,
    found: Vec<Value>,
}
struct Session {
    name: String,
    file: File,
    started: u64,
    lists: u32,
    requests: u32,
    answers: u32,
    packets: u32,
    searches: u32,
    /// The packet with the page and the question that the next ones belong to.
    page: Option<u32>,
    last_request: Option<u32>,
    at_broker: bool,
    items: BTreeSet<u32>,
    tips: Vec<Tip>,
    hooks: Vec<u64>,
    timer: Option<u64>,
    /// Why it ended, while the texts are still read.
    closing: Option<String>,
    tables: VecDeque<Table>,
    asked: Option<Ticket>,
    /// Options that were seen for sure, and the numbers in the tooltips that may be options.
    declared: Vec<u32>,
    candidates: Vec<u32>,
    errors: Vec<Value>,
}
impl Session {
    fn write(&mut self, now: u64, record: Value) -> Result<()> {
        let mut line = json!({"ms":now.saturating_sub(self.started)});
        line.as_object_mut().unwrap().extend(record.as_object().cloned().unwrap_or_default());
        Ok(writeln!(self.file, "{line}")?)
    }
    fn summary(&self) -> String {
        format!("Pages: {}, tooltips asked for: {}, tooltips received: {}.", self.lists, self.requests, self.answers)
    }
    /// The texts are asked for one table after the other.
    fn plan(&mut self) {
        let mut declared = BTreeSet::new();
        let mut possible = BTreeSet::new();
        for tip in &self.tips {
            declared.extend(&tip.options);
            possible.extend(tip.bytes.windows(4).skip(4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]])).filter(|id| (100..=100_000_000).contains(id)));
        }
        self.declared = declared.iter().copied().collect();
        self.candidates = declared.iter().copied().chain(possible.into_iter().filter(|id| !declared.contains(id))).take(1600).collect();
        let items: VecDeque<_> = self.items.iter().copied().take(80).collect();
        let table = |name, ids: &VecDeque<u32>, children, fields| Table { name, ids: ids.clone(), children, fields, found: Vec::new() };
        let ids = self.candidates.iter().copied().collect();
        self.tables = VecDeque::from([
            table("StrSheet_Item/String", &items, false, json!(["id", "string"])),
            table("ItemData/Item", &items, false, json!(["id", "combatItemType", "rareGrade", "category", "linkEquipmentExpId", "equipmentType"])),
            table("Passivity/Passive", &ids, true, Value::Null),
        ]);
    }
    /// After the options themselves: their texts can have other numbers.
    fn plan_texts(&mut self, options: &[Value]) {
        let mut ids = self.declared.clone();
        for (key, value) in options.iter().filter_map(|node| node["attributes"].as_object()).flatten() {
            let named = ["id", "stringid", "tooltipid", "nameid", "passivityid"].contains(&key.to_lowercase().as_str());
            let id = value.as_u64().or_else(|| value.as_str()?.parse().ok()).and_then(|id| u32::try_from(id).ok());
            ids.extend(id.filter(|id| named && *id > 0));
        }
        ids.extend(&self.candidates);
        let mut seen = BTreeSet::new();
        ids.retain(|id| seen.insert(*id));
        self.tables = TEXTS.iter().map(|name| Table { name, ids: ids.iter().copied().collect(), children: false, fields: Value::Null, found: Vec::new() }).collect();
    }
}

impl Mod {
    pub fn tell_capture(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let text = match &*self.capture.session.lock().unwrap() {
            None => "Not recording. bc start: begin, bc status: numbers, bc stop: save.".into(),
            Some(session) => {
                let left = (session.started + LENGTH_MS).saturating_sub((self.clock)()).div_ceil(1000);
                let time = if session.closing.is_some() { "Finishing. ".into() } else { format!("{left} s left. ") };
                time + &session.summary()
            }
        };
        self.say(dispatch, &text)
    }
    pub fn start_capture(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        if self.capture.session.lock().unwrap().is_some() {
            return self.tell_capture(dispatch);
        }
        if let Err(error) = self.try_start(dispatch) {
            self.failed(dispatch, &error);
        }
        Ok(())
    }
    fn try_start(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        if dispatch.opcode_for_name(LIST).is_none() {
            return self.say(dispatch, &format!("Toolbox doesn't know {LIST} in this version of the game. Nothing is recorded."));
        }
        fs::create_dir_all(&self.capture.folder)?;
        let now = chrono::Utc::now();
        let name = format!("broker-{}.jsonl", now.format("%Y-%m-%dT%H-%M-%S-%3fZ"));
        let file = OpenOptions::new().create_new(true).write(true).open(self.capture.folder.join(&name))?;
        let mut session = Session {
            name,
            file,
            started: (self.clock)(),
            lists: 0,
            requests: 0,
            answers: 0,
            packets: 0,
            searches: 0,
            page: None,
            last_request: None,
            at_broker: false,
            items: BTreeSet::new(),
            tips: Vec::new(),
            hooks: Vec::new(),
            timer: None,
            closing: None,
            tables: VecDeque::new(),
            asked: None,
            declared: Vec::new(),
            candidates: Vec::new(),
            errors: Vec::new(),
        };
        let mut mappings = Map::new();
        for name in REST.into_iter().chain(REQUESTS).chain(ANSWERS) {
            let Some(code) = dispatch.opcode_for_name(name) else { continue };
            let options = HookOptions {
                order: -100.,
                filter: HookFilter { fake: Some(false), modified: None, silenced: None, ..HookFilter::default() },
                once: false,
            };
            let this = self.clone();
            let hook = self.runtime.clone().hook_raw(&self.owner, dispatch, name, options, move |dispatch, _, bytes, _, _, _| {
                this.captured(dispatch, name, bytes);
                RawHookOutcome::Pass
            });
            let Ok(hook) = hook else { continue };
            session.hooks.push(hook);
            mappings.insert(name.into(), json!({"code":code,"padding":dispatch.has_packet_padding(name),"version":dispatch.latest_version(name).ok()}));
        }
        let header = json!({
            "kind":"header","format":1,"started":now.to_rfc3339(),"protocol":dispatch.protocol_version(),
            "patch":dispatch.major_patch_version(),"minor":dispatch.minor_patch_version(),"language":self.capture.language,"mappings":mappings,
        });
        writeln!(session.file, "{header}")?;
        let this = self.clone();
        session.timer = Some(self.runtime.clone().timer(&self.owner, LENGTH_MS, None, move |_, dispatch, _| {
            this.stop_capture(dispatch, "timeout");
            Ok(())
        })?);
        *self.capture.session.lock().unwrap() = Some(session);
        self.say(dispatch, "Recording for 3 minutes. Search, point at 3 items one after the other, and change the page. Then type \"bc stop\".")
    }
    fn captured(self: &Arc<Self>, dispatch: &mut Dispatch, name: &'static str, bytes: &[u8]) {
        if name == LOBBY || name == CLOSE {
            self.stop_capture(dispatch, name);
            return;
        }
        match self.write_packet(dispatch, name, bytes) {
            Ok((news, full)) => {
                if let Some(news) = news {
                    let _ = self.say(dispatch, &news);
                }
                if full {
                    self.stop_capture(dispatch, "limit");
                }
            }
            Err(error) => self.failed(dispatch, &error),
        }
    }
    /// What to say, and whether that was the last one.
    fn write_packet(&self, dispatch: &mut Dispatch, name: &str, bytes: &[u8]) -> Result<(Option<String>, bool)> {
        let (request, answer) = (REQUESTS.contains(&name), ANSWERS.contains(&name));
        let mut session = self.capture.session.lock().unwrap();
        let Some(session) = session.as_mut().filter(|session| session.closing.is_none()) else { return Ok((None, false)) };
        if (request || answer) && !session.at_broker {
            return Ok((None, false));
        }
        if name == SEARCH {
            session.searches += 1;
            session.page = None;
            session.at_broker = false;
        }
        session.packets += 1;
        let number = session.packets;
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut row = json!({"kind":"packet","seq":number,"name":name,"search":session.searches,"hex":hex});
        // Without a layout, or with an old one, there are still the bytes.
        let parsed = dispatch.latest_version(name).and_then(|version| dispatch.parse_packet(name, Some(version), bytes));
        let event = match parsed {
            Ok(packet) => {
                row["event"] = Value::Object(toolbox_plugin::game_model::packet(&packet));
                row["event"].clone()
            }
            Err(error) => {
                row["parseError"] = json!(format!("{error:#}").chars().take(250).collect::<String>());
                Value::Null
            }
        };
        let id = |value: &Value| value.as_u64().and_then(|id| u32::try_from(id).ok()).filter(|id| *id > 0);
        if name == LIST {
            session.at_broker = true;
            session.page = Some(number);
            session.last_request = None;
            session.lists += 1;
            session.items.extend(event["listings"].as_array().into_iter().flatten().filter_map(|lot| id(&lot["item"])));
        }
        if request {
            session.last_request = Some(number);
            session.requests += 1;
        }
        if answer {
            session.answers += 1;
            // Only what came before it: one question can have several answers.
            row["previousRequest"] = json!(session.last_request);
            session.items.extend(id(&event["id"]));
            let dbid = event["dbid"].as_u64().unwrap_or(0);
            if session.tips.len() < 48 && (dbid == 0 || !session.tips.iter().any(|tip| tip.dbid == dbid)) {
                let sets = event["passivitySets"].as_array().into_iter().flatten().filter_map(|set| set["passivities"].as_array());
                let options = event["mergedPassivities"].as_array().into_iter().chain(sets).flatten().filter_map(id).collect();
                session.tips.push(Tip { dbid, options, bytes: bytes.to_vec() });
            }
        }
        row["listPacket"] = json!(session.page);
        session.write((self.clock)(), row)?;
        let news = (name == LIST || answer && session.answers <= 3).then(|| session.summary());
        Ok((news, session.packets >= MOST_PACKETS))
    }
    fn detach(&self, dispatch: &mut Dispatch, session: &mut Session) {
        if let Some(timer) = session.timer.take() {
            self.runtime.clone().cancel_timer(timer);
        }
        for hook in session.hooks.drain(..) {
            dispatch.unhook(hook);
        }
    }
    /// Ends the recording. False if there was none.
    pub fn stop_capture(self: &Arc<Self>, dispatch: &mut Dispatch, reason: &str) -> bool {
        {
            let mut session = self.capture.session.lock().unwrap();
            let Some(session) = session.as_mut() else { return false };
            if session.closing.is_some() {
                return true;
            }
            session.closing = Some(reason.into());
            self.detach(dispatch, session);
            if reason != LOBBY && self.queries.is_some() {
                session.plan();
                let references = json!({"kind":"references","declared":session.declared,"candidates":session.candidates.len(),"items":session.items.iter().take(80).collect::<Vec<_>>()});
                let _ = session.write((self.clock)(), references);
                let this = self.clone();
                let late = self.runtime.clone().timer(&self.owner, TEXTS_MS, None, move |_, dispatch, _| {
                    this.finish_capture(dispatch, Some("metadata timeout"));
                    Ok(())
                });
                session.timer = late.ok();
            }
        }
        self.go_on_capturing(dispatch);
        true
    }
    /// Asks for the texts, table by table, and ends the file after the last one.
    pub fn go_on_capturing(self: &Arc<Self>, dispatch: &mut Dispatch) {
        loop {
            let mut guard = self.capture.session.lock().unwrap();
            let Some(session) = guard.as_mut().filter(|session| session.closing.is_some()) else { return };
            if let Some(ticket) = &session.asked {
                let Some(reply) = ticket.poll() else { return };
                session.asked = None;
                let Some(table) = session.tables.front_mut() else { return };
                match reply {
                    Ok(Value::Array(nodes)) => table.found.extend(nodes),
                    Ok(Value::Null) => {}
                    Ok(node) => table.found.push(node),
                    Err(error) => {
                        table.ids.clear();
                        session.errors.push(json!({"table":table.name,"error":error.chars().take(150).collect::<String>()}));
                    }
                }
            }
            let Some(table) = session.tables.front_mut() else {
                drop(guard);
                return self.finish_capture(dispatch, None);
            };
            if table.ids.is_empty() {
                let table = session.tables.pop_front().unwrap();
                if table.name == "Passivity/Passive" {
                    session.plan_texts(&table.found);
                }
                if !table.found.is_empty() {
                    let _ = session.write((self.clock)(), json!({"kind":"catalog","table":table.name,"nodes":table.found}));
                }
                continue;
            }
            let ids: Vec<_> = table.ids.drain(..table.ids.len().min(LOOKUP)).collect();
            let Some((queries, client)) = &self.queries else { return };
            let request = Request { query: format!("/{}@id=?", table.name), arguments: json!([ids]), find_all: true, children: table.children, attribute_filter: table.fields.clone() };
            match queries.request(*client, &self.owner, request, TEXTS_MS) {
                Ok(ticket) => session.asked = Some(ticket),
                Err(error) => {
                    table.ids.clear();
                    session.errors.push(json!({"table":table.name,"error":format!("{error:#}")}));
                }
            }
        }
    }
    fn finish_capture(&self, dispatch: &mut Dispatch, warning: Option<&str>) {
        let Some(mut session) = self.capture.session.lock().unwrap().take() else { return };
        self.detach(dispatch, &mut session);
        match self.end(&mut session, warning) {
            Ok(()) => {
                let _ = self.say(dispatch, &session.summary());
                let _ = self.say(dispatch, &format!("Saved as modules/broker-checker/logs/{}", session.name));
                if session.lists == 0 {
                    let _ = self.say(dispatch, "No listings came. Type \"bc start\" before you press the search button at the broker.");
                }
            }
            Err(error) => self.failed(dispatch, &error),
        }
    }
    fn end(&self, session: &mut Session, warning: Option<&str>) -> Result<()> {
        let now = (self.clock)();
        if !session.errors.is_empty() {
            let errors = std::mem::take(&mut session.errors);
            session.write(now, json!({"kind":"catalogErrors","errors":errors}))?;
        }
        let end = json!({"kind":"end","reason":session.closing.clone().unwrap_or_else(|| "unload".into()),"lists":session.lists,"requests":session.requests,"responses":session.answers,"warning":warning});
        session.write(now, end)
    }
    /// The mod stops, and the game can't be reached any more.
    pub fn end_capture(&self) {
        if let Some(mut session) = self.capture.session.lock().unwrap().take() {
            let _ = self.end(&mut session, None);
        }
    }
    fn failed(&self, dispatch: &mut Dispatch, error: &anyhow::Error) {
        if let Some(mut session) = self.capture.session.lock().unwrap().take() {
            self.detach(dispatch, &mut session);
        }
        self.log(&format!("{error:#}"));
        let _ = self.say(dispatch, "The recording failed. The log says why.");
    }
}
