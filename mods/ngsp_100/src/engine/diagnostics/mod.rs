//! `ngdiag`: keeps the last 15 seconds of a Warrior's fight, and writes them down with what follows
//! when something looks wrong. A second file has everything about potions. It never changes a packet,
//! and nothing listens while it is off.
mod checks;
mod writer;

use super::{warrior::WARRIOR, *};
use std::{collections::VecDeque, fmt::Write as _, path::PathBuf, sync::atomic::AtomicBool};
use writer::Writer;

const HISTORY: usize = 2048;
const HISTORY_MS: u64 = 15_000;
const AFTER_MS: u64 = 3000;
const WINDOW_MS: u64 = 8000;
const MB: u64 = 1024 * 1024;
/// More than this isn't kept until the next time it writes.
const LINES: usize = 8192;
/// How often it writes.
const EVERY: u64 = 250;
const BUFFS: [u32; 9] = [102010, 104100, 104101, 104110, 105100, 105101, 100801, 100200, 100201];
/// The potions of the queue and one that is only watched, what they do as skills, and their effects.
const ITEMS: [u64; 6] = [6553, 6563, 7219, 207462, 213826, 130];
const ITEM_SKILLS: [u64; 4] = [60221413, 60221423, 60060200, 60390100];
const EFFECTS: [u64; 21] = [
    1511, 1530, 1531, 102010, 104100, 104101, 104110, 104120, 105100, 105101, 100801, 100200, 100201, 100299, 100700, 102500,
    102600, 103104, 981109, 981110, 981111,
];
const PET: [&str; 7] = [
    "C_REQUEST_SERVANT_AUTO_POTION_INFO", "S_REQUEST_SERVANT_AUTO_POTION_INFO", "C_CONFIRM_SERVANT_AUTO_POTION_INFO",
    "S_CONFIRM_SERVANT_AUTO_POTION_INFO", "C_SERVANT_ABILITY", "S_SERVANT_ABILITY", "C_START_SERVANT_ACTIVE_SKILL",
];
const PACKETS: [&str; 28] = [
    "C_START_SKILL", "C_START_TARGETED_SKILL", "C_START_COMBO_INSTANT_SKILL", "C_START_INSTANCE_SKILL",
    "C_START_INSTANCE_SKILL_EX", "C_PRESS_SKILL", "C_NOTIMELINE_SKILL", "C_CANCEL_SKILL", "C_NOTIFY_LOCATION_IN_ACTION",
    "C_NOTIFY_LOCATION_IN_DASH", "C_USE_ITEM", "C_USE_PREMIUM_SLOT", "S_ACTION_STAGE", "S_ACTION_END",
    "S_CANNOT_START_SKILL", "S_DEFEND_SUCCESS", "S_EACH_SKILL_RESULT", "S_ABNORMALITY_BEGIN", "S_ABNORMALITY_REFRESH",
    "S_ABNORMALITY_END", "S_START_COOLTIME_SKILL", "S_DECREASE_COOLTIME_SKILL", "S_CREST_MESSAGE", "S_START_COOLTIME_ITEM",
    "S_SYSTEM_MESSAGE", "S_CREATURE_LIFE", "S_INSTANT_MOVE", "S_INSTANT_DASH",
];
/// Only looked at once, after everything.
const RESOURCES: [&str; 3] = ["S_CREATURE_CHANGE_HP", "S_PLAYER_CHANGE_MP", "S_PLAYER_STAT_UPDATE"];
/// Worth writing down even right after another one.
const IMPORTANT: [&str; 4] = ["SERVER_VARIANT_MISMATCH", "LOCAL_END_WITHOUT_OBSERVED_CONFIRMATION", "SERVER_REACTION", "SERVER_INTERRUPT"];

/// A skill and its versions for Deadly Gamble and Defensive Stance.
fn group(skill: u32) -> u32 {
    match skill / 10000 {
        36 => 4,
        37 => 29,
        38 => 30,
        39 => 28,
        group => group,
    }
}

#[derive(Clone)]
struct Act {
    skill: u32,
    id: u64,
    stage: u64,
}
fn act(act: &Option<Act>) -> Value {
    act.as_ref().map_or(Value::Null, |act| json!({"skill":act.skill,"id":act.id,"stage":act.stage}))
}

struct View {
    on: bool,
    here: Option<Act>,
    server: Option<Act>,
    buffs: Vec<u32>,
    attack_speed: f64,
    stamina: f64,
    ping: (f64, f64),
}
impl View {
    fn json(&self) -> Value {
        json!({
            "ngsp":self.on,"local":act(&self.here),"server":act(&self.server),"buffs":self.buffs,"aspd":self.attack_speed,
            "stamina":self.stamina,"ping":{"min":self.ping.0,"jitter":self.ping.1}
        })
    }
}

struct Record {
    t: u64,
    seq: u64,
    /// After every mod had its say.
    after: bool,
    name: Arc<str>,
    fake: bool,
    silenced: bool,
    modified: bool,
    data: Value,
    state: View,
}
impl Record {
    /// The player's own skill in it.
    fn skill(&self) -> Option<u32> {
        let skill = &self.data["skill"];
        (skill["type"] == 1 && skill["npc"] != true).then(|| skill["id"].as_u64().map(|id| id as u32))?
    }
    fn json(&self, capture: u64) -> Value {
        json!({
            "type":"event","capture":capture,"seq":self.seq,"t":self.t,"phase":if self.after { "after" } else { "before" },
            "packet":&*self.name,"fake":self.fake,"silenced":self.silenced,"modified":self.modified,"data":self.data,"state":self.state.json()
        })
    }
}

struct Capture {
    id: u64,
    since: u64,
    until: u64,
}

/// Everything while it is on.
struct Running {
    session: String,
    fights: Writer,
    items: Writer,
    fight_lines: Vec<Value>,
    item_lines: Vec<Value>,
    history: VecDeque<Arc<Record>>,
    seq: u64,
    item_number: u64,
    written: u64,
    captures: u64,
    capture: Option<Capture>,
    last: Option<u64>,
    lost: u64,
    skipped: u64,
    checks: checks::Checks,
    server: Option<Act>,
    /// Skills that were played here, since when, and whether the server answered.
    played: HashMap<u64, (u64, u32, bool)>,
    /// What each kind of packet was before NGSP had it. A packet may be sent while another is handled.
    open: HashMap<Arc<str>, Vec<Arc<Record>>>,
    resources: Value,
    hooks: Vec<u64>,
    timer: Option<u64>,
    missing: Vec<String>,
}

pub(super) struct Diagnostics {
    folder: PathBuf,
    on: AtomicBool,
    running: Mutex<Option<Running>>,
}

impl Diagnostics {
    pub(super) fn new(folder: PathBuf) -> Self {
        Self { folder, on: AtomicBool::new(false), running: Mutex::new(None) }
    }

    fn with(&self, work: impl FnOnce(&mut Running)) {
        if self.on.load(Ordering::Relaxed) {
            if let Some(running) = self.running.lock().unwrap().as_mut() {
                work(running);
            }
        }
    }

    /// A Warrior's skill that wasn't sent, as it has no chain.
    pub(super) fn held_back(&self, now: u64, requested: u32, resolved: u32) {
        self.with(|running| {
            let input = running.open.values().flatten().filter(|record| record.skill() == Some(requested)).map(|record| record.seq).max();
            running.item(now, json!({"type":"guard","reason":"hardcast","requested":requested,"resolved":resolved,"input":input}));
        });
    }

    /// What the queue did with a potion.
    pub(super) fn item(&self, now: u64, what: &str, id: u64, waited: u64, why: &str) {
        self.with(|running| {
            let input = running.open.get("C_USE_ITEM").and_then(|open| open.last()).filter(|record| record.data["id"] == id).map(|record| record.seq);
            running.item(now, json!({"type":"potion-queue","op":what,"id":id,"waitedMs":waited,"reason":why,"input":input}));
        });
    }
}

impl Running {
    fn line(&mut self, mut line: Value) {
        if self.fight_lines.len() >= LINES {
            self.lost += 1;
            return;
        }
        line["session"] = json!(self.session);
        self.fight_lines.push(line);
    }

    fn item(&mut self, now: u64, mut line: Value) {
        // Counted even if it is lost, so that a gap shows.
        self.item_number += 1;
        if self.item_lines.len() >= LINES {
            self.lost += 1;
            return;
        }
        line["session"] = json!(self.session);
        line["n"] = json!(self.item_number);
        line["t"] = json!(now);
        self.item_lines.push(line);
    }

    fn event(&mut self, record: &Record, capture: u64) {
        // Captures share what they have in common.
        if record.seq > self.written {
            self.written = record.seq;
            self.line(record.json(capture));
        }
    }

    fn trigger(&mut self, now: u64, reason: &str, detail: Value, always: bool) {
        if self.capture.is_none() {
            if !always && !IMPORTANT.contains(&reason) && self.last.is_some_and(|last| now < last + WINDOW_MS) {
                self.skipped += 1;
                return;
            }
            if !always {
                self.last = Some(now);
            }
            self.captures += 1;
            let id = self.captures;
            self.capture = Some(Capture { id, since: now, until: now });
            let history: Vec<_> = self.history.iter().filter(|record| now - record.t <= HISTORY_MS).cloned().collect();
            self.line(json!({
                "type":"capture-start","capture":id,"t":now,"reason":reason,"historyFirstSeq":history.first().map(|record| record.seq),
                "historyLastSeq":history.last().map(|record| record.seq),"warning":"Something to look at, not proof of a bug."
            }));
            for record in history {
                self.event(&record, id);
            }
        }
        let Some(capture) = &mut self.capture else { return };
        capture.until = (now + AFTER_MS).min(capture.since + WINDOW_MS);
        let id = capture.id;
        self.line(json!({"type":"trigger","capture":id,"t":now,"reason":reason,"detail":detail}));
    }

    fn finish(&mut self, now: u64, why: &str) {
        if let Some(capture) = self.capture.take() {
            self.line(json!({"type":"capture-end","capture":capture.id,"t":now,"reason":why,"lost":self.lost,"skipped":self.skipped}));
        }
    }

    fn check(&mut self, now: u64) {
        for found in self.checks.found() {
            if found.keep {
                self.trigger(now, found.reason, found.detail, true);
            } else {
                self.line(json!({"type":"warrior-check","t":now,"reason":found.reason,"detail":found.detail}));
            }
        }
    }

    fn tick(&mut self, now: u64) {
        self.checks.tick(now);
        self.check(now);
        if self.capture.as_ref().is_some_and(|capture| now >= capture.until) {
            self.finish(now, "window-complete");
        }
    }

    fn write(&mut self) -> Result<()> {
        for (lines, writer) in [(&mut self.fight_lines, &mut self.fights), (&mut self.item_lines, &mut self.items)] {
            let mut text = String::new();
            for line in lines.drain(..) {
                writeln!(text, "{line}")?;
            }
            writer.write(&text)?;
        }
        Ok(())
    }

    /// Another zone or character: what was before has nothing to do with what follows.
    fn boundary(&mut self, now: u64, name: &str) {
        self.finish(now, name);
        self.checks = checks::Checks::default();
        self.history.clear();
        self.played.clear();
        self.open.clear();
        (self.server, self.last, self.resources) = (None, None, json!({}));
        self.line(json!({"type":"boundary","t":now,"name":name}));
        self.item(now, json!({"type":"boundary","name":name,"lost":self.lost}));
    }

    fn see(&mut self, mut record: Record) {
        self.seq += 1;
        record.seq = self.seq;
        record.state.server = self.server.clone();
        let record = Arc::new(record);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(record.clone());
        if let Some(capture) = self.capture.as_ref().map(|capture| capture.id) {
            self.event(&record, capture);
        }
        let before = if record.after {
            self.open.get_mut(&record.name).and_then(Vec::pop)
        } else {
            self.open.entry(record.name.clone()).or_default().push(record.clone());
            None
        };
        self.see_items(&record, before.as_deref());
        self.checks.see(&record, before.as_ref());
        self.check(record.t);
        if record.after {
            self.follow_server(&record);
        } else {
            self.compare(&record);
        }
    }

    fn follow_server(&mut self, record: &Record) {
        if record.fake {
            return;
        }
        let id = record.data["id"].as_u64().unwrap_or(0);
        match &*record.name {
            "S_ACTION_STAGE" => {
                self.server = record.data["skill"]["id"].as_u64().map(|skill| Act { skill: skill as u32, id, stage: record.data["stage"].as_u64().unwrap_or(0) });
            }
            "S_ACTION_END" if self.server.as_ref().is_some_and(|act| act.id == id) => self.server = None,
            _ => {}
        }
    }

    /// What NGSP played against what the server says.
    fn compare(&mut self, record: &Record) {
        let (t, data) = (record.t, &record.data);
        let id = data["id"].as_u64().unwrap_or(0);
        let here = record.state.here.as_ref();
        match (&*record.name, record.fake) {
            ("S_ACTION_STAGE", true) => {
                if let Some(skill) = record.skill().filter(|_| data["stage"] == 0) {
                    self.played.retain(|_, (since, ..)| t - *since < 60_000);
                    self.played.insert(id, (t, skill, false));
                }
            }
            ("S_ACTION_STAGE", false) => {
                if let Some(detail) = checks::other_version(record) {
                    self.trigger(t, "SERVER_VARIANT_MISMATCH", detail, false);
                }
                // Another version is no answer to this one.
                if let Some(act) = here.filter(|act| record.skill() == Some(act.skill) && data["stage"] == act.stage) {
                    if let Some(played) = self.played.get_mut(&act.id) {
                        played.2 = true;
                    }
                }
            }
            ("S_ACTION_END", true) => {
                if let Some((since, skill, false)) = self.played.remove(&id) {
                    if t - since >= 350 {
                        let detail = json!({"skill":skill,"ageMs":t - since,"endType":data["type"]});
                        self.trigger(t, "LOCAL_END_WITHOUT_OBSERVED_CONFIRMATION", detail, false);
                    }
                }
            }
            ("S_ACTION_END", false) if data["type"] == 9 => {
                let detail = json!({"ended":data,"local":act(&record.state.here)});
                self.trigger(t, "SERVER_INTERRUPT", detail, false);
            }
            ("S_CANNOT_START_SKILL", fake) => {
                let reason = if fake { "LOCAL_START_REJECT" } else { "SERVER_START_REJECT" };
                self.trigger(t, reason, json!({"skill":data["skill"]["id"]}), false);
            }
            ("S_EACH_SKILL_RESULT", _) => self.trigger(t, "SERVER_REACTION", data.clone(), false),
            ("S_CREATURE_LIFE", _) if data["alive"] == false => self.trigger(t, "PLAYER_DEATH", json!({}), false),
            _ => {}
        }
    }

    /// The file about potions: every press, answer, buff and change of HP and MP.
    fn see_items(&mut self, record: &Record, before: Option<&Record>) {
        let data = &record.data;
        let id = data["item"].as_u64().or_else(|| data["id"].as_u64()).unwrap_or(0);
        let buffs = &record.state.buffs;
        let mut line = match &*record.name {
            "S_CREATURE_CHANGE_HP" | "S_PLAYER_CHANGE_MP" | "S_PLAYER_STAT_UPDATE" => json!({"values":data}),
            "C_USE_ITEM" | "C_USE_PREMIUM_SLOT" if ITEMS.contains(&id) => json!({"id":id,"buffs":buffs,"resources":self.resources}),
            "S_SYSTEM_MESSAGE" if !record.after && data["items"].as_array().is_some_and(|items| items.iter().any(|item| item.as_u64().is_some_and(|id| ITEMS.contains(&id)))) => {
                data.clone()
            }
            "S_START_COOLTIME_ITEM" if !record.after && ITEMS.contains(&id) && data["cooldown"] != 0 => json!({"id":id,"cooldown":data["cooldown"]}),
            "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_REFRESH" | "S_ABNORMALITY_END" if EFFECTS.contains(&id) => {
                json!({"id":id,"duration":data["duration"],"stacks":data["stacks"],"buffs":buffs})
            }
            "S_ACTION_STAGE" | "S_ACTION_END" if !record.after => json!({
                "skill":data["skill"]["id"],"skillType":data["skill"]["type"],"action":id,"stage":data["stage"],"endType":data["type"],
                "speed":data["speed"],"local":act(&record.state.here),"buffs":buffs
            }),
            "S_CREATURE_LIFE" if !record.after => json!({"alive":data["alive"]}),
            "S_EACH_SKILL_RESULT" if !record.after => json!({"reaction":data["reaction"]["skill"]["id"],"skill":data["attackerSkill"]["id"]}),
            "S_DEFEND_SUCCESS" | "S_CANNOT_START_SKILL" | "C_CANCEL_SKILL" if !record.after => json!({"skill":data["skill"]["id"],"buffs":buffs}),
            name if name.starts_with("C_START_") || matches!(name, "C_PRESS_SKILL" | "C_NOTIMELINE_SKILL") => json!({
                "skill":data["skill"]["id"],"press":data["press"],"local":act(&record.state.here),"server":act(&record.state.server),"buffs":buffs
            }),
            _ => return,
        };
        line["type"] = json!("packet");
        line["packet"] = json!(&*record.name);
        line["seq"] = json!(record.seq);
        for (key, on) in [("after", record.after), ("fake", record.fake), ("silenced", record.silenced), ("modified", record.modified)] {
            if on {
                line[key] = json!(true);
            }
        }
        if let Some(before) = before {
            line["input"] = json!(before.seq);
        }
        self.item(record.t, line);
    }
}

fn round(place: &Value) -> Value {
    let part = |key: &str| (place[key].as_f64().unwrap_or(0.0) * 100.0).round() / 100.0;
    json!([part("x"), part("y"), part("z")])
}
fn short_skill(skill: &Value) -> Value {
    match skill.as_u64() {
        Some(id) => json!({"id":id,"type":1,"npc":false}),
        None => json!({"id":skill["id"],"type":skill["type"],"npc":skill["npc"]}),
    }
}

/// What is kept of a packet: no names, no chat and nothing about the account.
fn short(name: &str, packet: &Packet) -> Value {
    let get = |key: &str| packet.get(key).map(toolbox_plugin::game_model::value);
    let mut short = json!({});
    for key in [
        "id", "item", "stage", "type", "press", "moving", "continue", "speed", "projectileSpeed", "w", "duration", "stacks", "cooldown",
        "alive", "hp", "mp", "curHp", "currentMp", "maxHp", "maxMp", "diff", "abnormId",
    ] {
        // An action's number and a buff's length are numbers, however long they are.
        if let Some(value) = packet.get(key).and_then(F::as_u64).map(Value::from).or_else(|| get(key)) {
            short[key] = value;
        }
    }
    if let Some(skill) = get("skill") {
        short["skill"] = short_skill(&skill);
    }
    for key in ["loc", "dest"] {
        if let Some(place) = get(key).filter(Value::is_object) {
            short[key] = round(&place);
        }
    }
    if let Some(reaction) = get("reaction").filter(|reaction| reaction["enable"] == true) {
        short["attackerSkill"] = short["skill"].take();
        short["reaction"] = json!({
            "skill":short_skill(&reaction["skill"]),"id":reaction["id"],"stage":reaction["stage"],"push":reaction["push"],
            "air":reaction["air"],"airChain":reaction["airChain"],"loc":round(&reaction["loc"]),"w":reaction["w"]
        });
    }
    if name == "S_SYSTEM_MESSAGE" {
        let text = get("message").and_then(|text| text.as_str().map(str::to_owned)).unwrap_or_default();
        let digits = |text: &str| text.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().ok();
        let items: Vec<u64> = text.split("@item:").skip(1).filter_map(digits).take(8).collect();
        return json!({"messageId":text.strip_prefix('@').and_then(digits),"items":items});
    }
    short
}

impl Ngsp {
    fn view(&self) -> View {
        let session = self.session.lock().unwrap();
        let here = session.play.shown_here().map(|(skill, id, stage)| Act { skill, id: u64::from(id), stage: stage as u64 });
        View {
            on: self.flag("enabled"),
            here,
            server: None,
            buffs: BUFFS.into_iter().filter(|id| self.has(&session.play, *id)).collect(),
            attack_speed: self.library.player_number("attackSpeed") + self.library.player_number("attackSpeedBonus"),
            stamina: self.library.stamina(),
            ping: self.ping.values(),
        }
    }

    fn diagnosed(&self, name: &Arc<str>, after: bool, packet: &Packet, fake: bool, meta: &toolbox_plugin::EventMetadata) {
        if self.library.job() != WARRIOR {
            return;
        }
        let mine = |key: &str| integer(packet, key).is_some_and(|id| self.library.is_me(id));
        let now = (self.clock)();
        if &**name == "S_EACH_SKILL_RESULT" {
            if !mine("target") {
                return;
            }
            if let Some(id) = skill(packet).map(|skill| u64::from(skill.id)).filter(|id| !after && !fake && ITEM_SKILLS.contains(id)) {
                self.diagnostics.with(|running| running.item(now, json!({"type":"item-result","skill":id,"value":packet.get("value").map(toolbox_plugin::game_model::value)})));
            }
            if !packet.get("reaction").and_then(F::as_object).is_some_and(|reaction| reaction.get("enable") == Some(&F::Bool(true))) {
                return;
            }
        }
        let relevant = match &**name {
            "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_REFRESH" | "S_ABNORMALITY_END" | "S_CREATURE_CHANGE_HP" | "S_PLAYER_CHANGE_MP" => mine("target"),
            "S_ACTION_STAGE" | "S_ACTION_END" | "S_CREATURE_LIFE" | "S_INSTANT_MOVE" | "S_INSTANT_DASH" | "S_DEFEND_SUCCESS" => mine("gameId"),
            _ => true,
        };
        if !relevant {
            return;
        }
        let data = short(name, packet);
        if &**name == "S_SYSTEM_MESSAGE" && data["items"].as_array().is_none_or(Vec::is_empty) {
            return;
        }
        let state = self.view();
        self.diagnostics.with(|running| {
            if RESOURCES.contains(&&**name) {
                let mut changed = false;
                for (from, to) in [("hp", "hp"), ("curHp", "hp"), ("mp", "mp"), ("currentMp", "mp"), ("maxHp", "maxHp"), ("maxMp", "maxMp")] {
                    if let Some(value) = data.get(from).filter(|value| !value.is_null()) {
                        changed |= running.resources[to] != *value;
                        running.resources[to] = value.clone();
                    }
                }
                // Stats come all the time. Only new numbers say something.
                if !changed && &**name == "S_PLAYER_STAT_UPDATE" {
                    return;
                }
            }
            running.see(Record { t: now, seq: 0, after, name: name.clone(), fake, silenced: meta.silenced, modified: meta.modified, data, state });
        });
    }

    pub(super) fn start_diagnostics(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        if self.diagnostics.on.load(Ordering::Relaxed) {
            return Ok(());
        }
        let now = (self.clock)();
        let folder = &self.diagnostics.folder;
        let mut running = Running {
            session: format!("{now:x}"),
            fights: Writer::open(folder.clone(), "ngdiag", 32, 32 * MB)?,
            items: Writer::open(folder.join("consumables"), "items", 16, 16 * MB)?,
            fight_lines: vec![],
            item_lines: vec![],
            history: VecDeque::new(),
            seq: 0,
            item_number: 0,
            written: 0,
            captures: 0,
            capture: None,
            last: None,
            lost: 0,
            skipped: 0,
            checks: checks::Checks::default(),
            server: None,
            played: HashMap::default(),
            open: HashMap::default(),
            resources: json!({}),
            hooks: vec![],
            timer: None,
            missing: vec![],
        };
        let mut runtime = self.runtime.clone();
        let options = |order: f64| HookOptions {
            order,
            filter: HookFilter { fake: None, silenced: None, ..HookFilter::default() },
            ..HookOptions::default()
        };
        let both = PACKETS.iter().flat_map(|name| [(*name, false), (*name, true)]);
        for (name, after) in both.chain(RESOURCES.iter().map(|name| (*name, true))) {
            let ngsp = Arc::downgrade(self);
            let label: Arc<str> = name.into();
            // Before every mod, and after NGSP, which is the last one.
            let order = if after { 1_000_001.0 } else { -100_000.0 };
            let hook = self.library.packet_version(name, None).and_then(|version| {
                runtime.hook_lazy_readonly(&self.owner, dispatch, name, version, options(order), move |dispatch, view, fake, meta| {
                    let ngsp = ngsp.upgrade()?;
                    if let Ok(packet) = view.parsed(dispatch) {
                        ngsp.diagnosed(&label, after, packet, fake, meta);
                    }
                    None
                })
            });
            match hook {
                Ok(hook) => running.hooks.push(hook),
                Err(error) if !after || RESOURCES.contains(&name) => running.missing.push(format!("{name}: {error:#}")),
                Err(_) => {}
            }
        }
        for name in PET.into_iter().chain(["S_LOGIN", "S_LOAD_TOPO", "S_RETURN_TO_LOBBY"]) {
            let ngsp = Arc::downgrade(self);
            let mut options = options(1_000_001.0);
            options.filter.fake = Some(false);
            let hook = runtime.hook_event(&self.owner, dispatch, name, options, move |_, _| {
                let ngsp = ngsp.upgrade()?;
                let now = (ngsp.clock)();
                ngsp.diagnostics.with(|running| if PET.contains(&name) {
                    running.item(now, json!({"type":"pet","packet":name}));
                } else {
                    running.boundary(now, name);
                });
                None
            });
            match hook {
                Ok(hook) => running.hooks.push(hook),
                Err(error) => running.missing.push(format!("{name}: {error:#}")),
            }
        }
        let ngsp = Arc::downgrade(self);
        running.timer = Some(runtime.timer(&self.owner, EVERY, Some(EVERY), move |_, dispatch, _| {
            let Some(ngsp) = ngsp.upgrade() else { return Ok(()) };
            let now = (ngsp.clock)();
            let mut written = Ok(());
            ngsp.diagnostics.with(|running| {
                running.tick(now);
                written = running.write();
            });
            if let Err(error) = written {
                ngsp.stop_diagnostics(dispatch);
                ngsp.runtime.record_error(format!("NGSP diagnostics stopped, they could not be written: {error:#}"));
            }
            Ok(())
        })?);
        let session = json!({
            "type":"session","schema":2,"utc":chrono::Utc::now().to_rfc3339(),"mod":env!("CARGO_PKG_VERSION"),"missing":running.missing,
            "settings":&*self.settings.data_shared()
        });
        running.line(session.clone());
        running.item(now, session);
        *self.diagnostics.running.lock().unwrap() = Some(running);
        self.diagnostics.on.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub(super) fn stop_diagnostics(&self, dispatch: &mut Dispatch) {
        self.diagnostics.on.store(false, Ordering::Relaxed);
        let Some(mut running) = self.diagnostics.running.lock().unwrap().take() else { return };
        for hook in running.hooks.drain(..) {
            dispatch.unhook(hook);
        }
        if let Some(timer) = running.timer.take() {
            self.runtime.clone().cancel_timer(timer);
        }
        running.finish((self.clock)(), "off");
        if let Err(error) = running.write() {
            self.runtime.record_error(format!("NGSP diagnostics: {error:#}"));
        }
    }

    pub(super) fn diagnose_command(self: &Arc<Self>, dispatch: &mut Dispatch, args: &[String]) -> Result<String> {
        const FOLDER: &str = "modules/ngsp_100/logs/warrior-diagnostics";
        let word = args.first().map(|word| word.to_lowercase());
        Ok(match word.as_deref() {
            Some("on") => {
                self.start_diagnostics(dispatch)?;
                self.settings.change("warriorDiagnostics", json!(true), true)?;
                "Warrior diagnostics are ON. They can use up to 1.3 GB on your disk. Type ngdiag off when you are done.".into()
            }
            Some("off") => {
                self.stop_diagnostics(dispatch);
                self.settings.change("warriorDiagnostics", json!(false), true)?;
                format!("Warrior diagnostics are OFF. The files are in {FOLDER}.")
            }
            Some("path") => format!("The files are in {FOLDER}."),
            Some("mark" | "save") => {
                if !self.diagnostics.on.load(Ordering::Relaxed) || self.library.job() != WARRIOR {
                    return Ok("This needs a Warrior, and ngdiag on.".into());
                }
                let label: String = args[1..].join(" ").chars().take(80).collect();
                let now = (self.clock)();
                let mut result = Ok(());
                let mut id = 0;
                self.diagnostics.with(|running| {
                    running.trigger(now, "USER_MARK", json!({"label":label}), true);
                    id = running.captures;
                    running.item(now, json!({"type":"mark","label":label,"capture":id}));
                    result = running.write();
                });
                result?;
                format!("Marked as number {id}, with the last 15 seconds and what follows. It is in {FOLDER}.")
            }
            None | Some("status") => match self.diagnostics.running.lock().unwrap().as_ref() {
                None => "Warrior diagnostics are OFF.".into(),
                Some(running) => format!(
                    "Warrior diagnostics are ON. Written down: {}. Skipped as too close: {}. Lost lines: {}. Packets it can't read: {}.",
                    running.captures, running.skipped, running.lost, running.missing.len()
                ),
            },
            _ => "Use ngdiag on, ngdiag off, ngdiag status, ngdiag mark note or ngdiag path.".into(),
        })
    }
}
