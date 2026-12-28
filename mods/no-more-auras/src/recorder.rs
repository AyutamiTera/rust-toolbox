//! `auras debug`: writes down for a minute what happens to the glows. Only what is listed here is
//! saved, so no names, chat, places or numbers of other players.
use crate::{
    engine::{Mod, GEAR, STANCE},
    lookup::{nodes, whole, DRUMS, HYMN, STANCES, STANCE_EFFECTS},
};
use anyhow::Result;
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{atomic::Ordering, Arc},
};
use toolbox_plugin::{game_model::Container, query::Ticket, Dispatch, HookFilter, HookOptions};

const LENGTH_MS: u64 = 60_000;
const MAX_EVENTS: usize = 3000;
/// Going in and out of a defensive stance.
const STANCE_SKILLS: [u32; 4] = [90100, 90150, 90200, 90250];
/// Only that they came.
const MARKERS: [&str; 9] = [
    "C_EQUIP_ITEM",
    "C_UNEQUIP_ITEM",
    "C_CHANGE_EQUIP_PRESET",
    "S_EQUIP_ITEM",
    "S_UNEQUIP_ITEM",
    "S_ABNORMALITY_EXTRA",
    "S_GROUND_EFFECT",
    "C_LOAD_TOPO_FIN",
    "S_SPAWN_ME",
];
/// (packet, whose it is, what is saved if it is yours)
const FIELDS: [(&str, &str, &[&str]); 9] = [
    ("S_ABNORMALITY_BEGIN", "target", &["target", "id", "duration", "stacks", "hitCylinderId"]),
    ("S_ABNORMALITY_REFRESH", "target", &["target", "id", "duration", "stacks"]),
    ("S_ABNORMALITY_END", "target", &["target", "id"]),
    ("S_PLAY_EFFECT", "gameId", &["gameId", "id"]),
    ("S_REMOVE_EFFECT", "gameId", &["gameId", "name"]),
    ("S_USER_EFFECT", "target", &["target", "circle", "operation"]),
    ("S_USER_APPEARANCE_CHANGE", "id", &["id", "field", "value"]),
    ("S_USER_EXTERNAL_CHANGE", "gameId", &["gameId", "weapon", "weaponEnchant", "body", "hand", "feet", "styleWeapon"]),
    ("S_USER_WEAPON_APPEARANCE_CHANGE", "gameId", &["gameId", "weapon", "weaponEnchant", "styleWeapon", "abnormalityEffect"]),
];

enum Question {
    /// Rows that are saved as they are, with the table's name.
    Table(&'static str),
    StanceSkills,
    Effects,
}
pub struct Session {
    start: u64,
    report: Map<String, Value>,
    events: Vec<Value>,
    catalog: Vec<Value>,
    missing: Vec<String>,
    asked: Vec<(Question, Ticket)>,
    hooks: Vec<u64>,
    listeners: Vec<u64>,
    timer: Option<u64>,
    /// The gear's auras when the recording began.
    gear: BTreeSet<u32>,
    buffs: BTreeSet<u32>,
    effects: BTreeSet<u32>,
    lines: BTreeSet<u32>,
    equipment: Value,
    /// Others only get a number that counts up in this recording.
    players: HashMap<u64, usize>,
}
impl Session {
    pub fn waits(&self) -> bool {
        !self.asked.is_empty()
    }
    fn player(&mut self, id: u64) -> usize {
        let next = self.players.len() + 1;
        *self.players.entry(id).or_insert(next)
    }
}

/// A guess for reading by hand. It never decides what is hidden.
fn may_be_stance(effect: &Value) -> bool {
    let points = |key: &str| whole(&effect[key]).is_some_and(|id| STANCES.contains(&id));
    let name = effect["resource"].as_str().unwrap_or("").to_lowercase();
    let korean = name.split("강철의").skip(1).any(|rest| rest.starts_with("결의") || rest.chars().skip(1).collect::<String>().starts_with("결의"));
    points("abnormalityId")
        || points("abnormalId")
        || korean
        || ["ironwill", "iron_will", "stance", "twinsword", "twin_sword", "dualsword", "dual_sword", "warrior", "100200", "100201", "100202", "100203"]
            .iter()
            .any(|part| name.contains(part))
}

impl Mod {
    pub fn record(self: &Arc<Self>, event: &str, data: Value) {
        self.write_event(None, event, |_| data);
    }
    fn write_event(self: &Arc<Self>, dispatch: Option<&mut Dispatch>, event: &str, data: impl FnOnce(&mut Session) -> Value) {
        let full = {
            let mut state = self.state.lock().unwrap();
            let Some(session) = &mut state.session else { return };
            let data = data(session);
            let mut row = json!({"ms":(self.clock)().saturating_sub(session.start),"event":event});
            row.as_object_mut().unwrap().extend(data.as_object().cloned().unwrap_or_default());
            session.events.push(row);
            session.events.len() >= MAX_EVENTS
        };
        if let Some(dispatch) = dispatch.filter(|_| full) {
            self.stop_recording(dispatch, true);
        }
    }
    fn ask(&self, session: &mut Session, table: &'static str, ids: Vec<u32>, children: bool) {
        let Some(asker) = self.asker.as_ref().filter(|_| !ids.is_empty()) else { return };
        match asker.rows(table, &ids, children) {
            Ok(ticket) => {
                session.asked.push((Question::Table(table), ticket));
                self.waiting.store(true, Ordering::Release);
            }
            Err(_) => session.missing.push(table.into()),
        }
    }

    pub fn start_recording(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        if self.state.lock().unwrap().session.is_some() {
            return self.say(dispatch, "Already recording. Type \"auras stop\" to finish.");
        }
        if self.me() == 0 {
            return self.say(dispatch, "Enter the game before you record.");
        }
        let gear: BTreeSet<u32> = self.state.lock().unwrap().auras.ids.keys().copied().collect();
        let mut buffs: BTreeSet<u32> = HYMN.into_iter().chain(DRUMS).chain(STANCES).chain(STANCE_EFFECTS).collect();
        buffs.extend(&gear);
        let mut session = Session {
            start: (self.clock)(),
            report: Map::new(),
            events: Vec::new(),
            catalog: Vec::new(),
            missing: Vec::new(),
            asked: Vec::new(),
            hooks: Vec::new(),
            listeners: Vec::new(),
            timer: None,
            gear,
            buffs: buffs.clone(),
            effects: BTreeSet::new(),
            lines: BTreeSet::new(),
            equipment: Value::Null,
            players: HashMap::new(),
        };
        for (key, value) in [
            ("start", json!(session.start)),
            ("mode", json!(self.setting("mode"))),
            ("stance", json!(self.setting("stance"))),
            ("patch", json!(dispatch.major_patch_version())),
            ("protocol", json!(dispatch.protocol_version())),
            ("active", json!(self.model.me.abnormality_ids())),
        ] {
            session.report.insert(key.into(), value);
        }
        self.watch_packets(dispatch, &mut session);

        let mut runtime = self.runtime.clone();
        let this = self.clone();
        session.timer = Some(runtime.timer(&self.owner, LENGTH_MS, None, move |_, dispatch, _| {
            this.stop_recording(dispatch, true);
            Ok(())
        })?);
        let this = self.clone();
        session.listeners.push(runtime.on(&self.owner, "game.inventory.update", false, move |_, dispatch, _| {
            this.record_equipment(dispatch);
            Ok(())
        })?);

        self.ask(&mut session, "Abnormality/Abnormal", buffs.into_iter().collect(), true);
        self.ask_about_stances(&mut session);
        self.state.lock().unwrap().session = Some(session);
        self.record_equipment(dispatch);
        self.say(dispatch, "Recording for 60 seconds. Change your stance or put your gear on again, then type \"auras stop\".")
    }
    fn ask_about_stances(&self, session: &mut Session) {
        let Some(asker) = &self.asker else { return };
        let template = self.model.me.snapshot()["templateId"].as_u64().unwrap_or(0);
        if template != 0 {
            let query = "/SkillData@huntingZoneId=?/Skill@templateId=?&id=?";
            match asker.ask(query, json!([0, template, STANCE_SKILLS]), true, Value::Null) {
                Ok(ticket) => session.asked.push((Question::StanceSkills, ticket)),
                Err(_) => session.missing.push("SkillData/Skill".into()),
            }
        }
        match asker.ask("/EffectData/Effect/", json!([]), false, json!(["id", "resource", "abnormalityId", "abnormalId"])) {
            Ok(ticket) => session.asked.push((Question::Effects, ticket)),
            Err(_) => session.missing.push("EffectData/Effect".into()),
        }
        self.waiting.store(true, Ordering::Release);
    }
    fn watch_packets(self: &Arc<Self>, dispatch: &mut Dispatch, session: &mut Session) {
        let options = || HookOptions {
            order: -9000.,
            filter: HookFilter { fake: None, silenced: None, ..HookFilter::default() },
            once: false,
        };
        let mut runtime = self.runtime.clone();
        for name in MARKERS {
            let this = self.clone();
            let hook = runtime.hook_event(&self.owner, dispatch, name, options(), move |dispatch, _| {
                this.write_event(Some(dispatch), name, |_| json!({}));
                None
            });
            keep(session, name, hook);
        }
        type Row = fn(&Mod, &mut Session, &Value, bool) -> Option<Value>;
        let others: [(&'static str, Option<u32>, Row); 5] = [
            ("S_LOAD_TOPO", Some(3), |_, _, packet, _| Some(json!({"quick":packet["quick"]}))),
            ("S_SPAWN_USER", Some(16), |_, session, packet, fake| {
                let known = |id: &&Value| whole(id).is_some_and(|id| STANCES.contains(&id) || session.gear.contains(&id));
                let icons: Vec<_> = packet["icons"].as_array().into_iter().flatten().filter(known).cloned().collect();
                let warrior = packet["templateId"].as_i64().is_some_and(|template| template % 100 == 1);
                Some(json!({"player":session.player(packet["gameId"].as_u64()?),"fake":fake,"auraIcons":icons,"warrior":warrior}))
            }),
            ("S_DESPAWN_USER", None, |_, session, packet, fake| Some(json!({"player":session.player(packet["gameId"].as_u64()?),"fake":fake}))),
            ("S_INSTANT_MOVE", None, |this, _, packet, _| (packet["gameId"] == this.me()).then(|| json!({}))),
            ("S_ACTION_STAGE", None, |this, _, packet, fake| {
                let skill = whole(&packet["skill"]["id"])?;
                (packet["gameId"] == this.me() && STANCE_SKILLS.contains(&skill)).then(|| json!({"skill":skill,"stage":packet["stage"],"fake":fake}))
            }),
        ];
        for (name, version, row) in others {
            let this = self.clone();
            let run = move |dispatch: &mut Dispatch, packet: &Value, fake: bool| {
                let row = this.state.lock().unwrap().session.as_mut().and_then(|session| row(&this, session, packet, fake));
                if let Some(row) = row {
                    this.write_event(Some(dispatch), name, |_| row);
                }
            };
            keep(session, name, self.watch(dispatch, name, version, options(), run));
        }
        for (name, owner, keys) in FIELDS {
            let this = self.clone();
            let run = move |dispatch: &mut Dispatch, packet: &Value, fake: bool| this.record_fields(dispatch, name, owner, keys, packet, fake);
            keep(session, name, self.watch(dispatch, name, None, options(), run));
        }
    }
    fn watch(
        &self,
        dispatch: &mut Dispatch,
        name: &str,
        version: Option<u32>,
        options: HookOptions,
        run: impl Fn(&mut Dispatch, &Value, bool) + Send + Sync + 'static,
    ) -> Result<u64> {
        let version = match version {
            Some(version) => version,
            None => dispatch.latest_version(name)?,
        };
        self.runtime.clone().hook_parsed_readonly(&self.owner, dispatch, name, version, options, move |dispatch, packet, fake, _| {
            run(dispatch, &Value::Object(toolbox_plugin::game_model::packet(packet)), fake);
            None
        })
    }
    fn record_fields(self: &Arc<Self>, dispatch: &mut Dispatch, name: &str, owner: &str, keys: &[&str], packet: &Value, fake: bool) {
        let me = self.me();
        let id = whole(&packet["id"]).unwrap_or(0);
        let target = packet[owner].as_u64().unwrap_or(0);
        let row = {
            let state = &mut *self.state.lock().unwrap();
            let found = |test: &dyn Fn(&crate::lookup::Found) -> bool| state.visuals.iter().filter_map(|visual| visual.found.as_ref()).any(test);
            let about_glow = match name {
                "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_REFRESH" | "S_ABNORMALITY_END" => STANCES.contains(&id) || state.auras.ids.contains_key(&id),
                "S_PLAY_EFFECT" => found(&|found| found.effect == id),
                "S_REMOVE_EFFECT" => fake && found(&|found| found.names.values().any(|known| packet["name"] == *known)),
                _ => false,
            };
            let Some(session) = &mut state.session else { return };
            if target != me {
                if !about_glow {
                    return;
                }
                let what = if name == "S_REMOVE_EFFECT" { "name" } else { "id" };
                let player = session.player(target);
                json!({"player":player,what:packet[what],"fake":fake})
            } else {
                let mut row = json!({"fake":fake});
                for key in keys.iter().filter(|key| **key != owner) {
                    if let Some(value) = packet.get(*key) {
                        row[*key] = value.clone();
                    }
                }
                if let Some(source) = packet.get("source") {
                    row["fromSelf"] = json!(*source == json!(me));
                }
                if name == "S_PLAY_EFFECT" && session.effects.len() < 32 && session.effects.insert(id) {
                    self.ask(session, "EffectData/Effect", vec![id], true);
                }
                if name == "S_ABNORMALITY_BEGIN" && session.buffs.len() < 64 && session.buffs.insert(id) {
                    self.ask(session, "Abnormality/Abnormal", vec![id], true);
                }
                row
            }
        };
        self.write_event(Some(dispatch), name, |_| row);
    }
    fn record_equipment(self: &Arc<Self>, dispatch: &mut Dispatch) {
        let items = self.model.inventory.items(Container::Equipment).unwrap_or_default();
        let mut slots: Vec<_> = items
            .iter()
            .map(|item| {
                let item = &item.lock().unwrap().fields;
                let get = |key: &str| item.get(key).cloned().unwrap_or(Value::Null);
                let sets = get("passivitySets");
                let sets = sets.as_array().map_or(&[][..], Vec::as_slice);
                let index = get("passivitySet");
                let set = sets
                    .iter()
                    .find(|set| set["index"] == index && !index.is_null())
                    .or_else(|| sets.get(index.as_u64()? as usize))
                    .or(sets.first());
                let merged = get("mergedPassivities");
                let own = set.and_then(|set| set["passivities"].as_array()).into_iter().flatten();
                let lines: Vec<_> = own.chain(merged.as_array().into_iter().flatten()).filter_map(whole).filter(|id| *id > 0).collect();
                json!({"slot":get("slot"),"item":get("id"),"enchant":get("enchant"),"passives":lines})
            })
            .collect();
        slots.sort_by_key(|item| item["slot"].as_u64());
        let slots = Value::Array(slots);
        {
            let mut state = self.state.lock().unwrap();
            let Some(session) = state.session.as_mut().filter(|session| session.equipment != slots) else { return };
            session.equipment = slots.clone();
            let all = slots.as_array().into_iter().flatten().flat_map(|item| item["passives"].as_array().into_iter().flatten()).filter_map(whole);
            let new: BTreeSet<_> = all.filter(|id| !session.lines.contains(id)).collect();
            session.lines.extend(&new);
            for table in ["Passivity/Passive", "StrSheet_Passivity/String"] {
                self.ask(session, table, new.iter().copied().collect(), false);
            }
        }
        self.write_event(Some(dispatch), "equipment", |_| json!({"slots":slots}));
    }
    /// The answers that came in.
    pub fn go_on_recording(&self) {
        let mut state = self.state.lock().unwrap();
        let Some(session) = &mut state.session else { return };
        for (question, ticket) in std::mem::take(&mut session.asked) {
            let table = match question {
                Question::Table(table) => table,
                Question::StanceSkills => "SkillData/Skill",
                Question::Effects => "EffectData/Effect",
            };
            match (ticket.poll(), &question) {
                (None, _) => session.asked.push((question, ticket)),
                (Some(Err(_)), _) => session.missing.push(table.into()),
                (Some(Ok(reply)), Question::Table(_)) => session.catalog.push(json!({"table":table,"nodes":nodes(reply)})),
                (Some(Ok(reply)), Question::StanceSkills) => {
                    session.report.insert("stanceSkills".into(), json!(nodes(reply)));
                }
                (Some(Ok(reply)), Question::Effects) => {
                    let rows: Vec<_> = nodes(reply).into_iter().map(|mut node| node["attributes"].take()).filter(|row| row.is_object()).collect();
                    session.report.insert("effectCount".into(), json!(rows.len()));
                    let candidates: Vec<_> = rows.into_iter().filter(may_be_stance).take(160).collect();
                    session.report.insert("effectCandidates".into(), json!(candidates));
                }
            }
        }
    }

    /// Ends and saves the recording. With `announce` it says so in chat.
    pub fn stop_recording(&self, dispatch: &mut Dispatch, announce: bool) {
        let session = self.state.lock().unwrap().session.take();
        let text = match session {
            None => "Nothing is being recorded.".into(),
            Some(session) => {
                for hook in &session.hooks {
                    dispatch.unhook(*hook);
                }
                self.finish(session)
            }
        };
        if announce {
            let _ = self.say(dispatch, &text);
        }
    }
    /// The same when the mod stops, where the game can't be reached any more.
    pub fn save_recording(&self) {
        let session = self.state.lock().unwrap().session.take();
        if let Some(session) = session {
            self.finish(session);
        }
    }
    fn finish(&self, session: Session) -> String {
        let mut runtime = self.runtime.clone();
        for listener in &session.listeners {
            runtime.off(*listener);
        }
        if let Some(timer) = session.timer {
            runtime.cancel_timer(timer);
        }
        let mut report = session.report;
        {
            let state = self.state.lock().unwrap();
            let rest = json!({
                "events": session.events,
                "catalog": session.catalog,
                "missing": session.missing,
                "duration": (self.clock)().saturating_sub(session.start),
                "auras": state.auras.ids,
                "passives": state.auras.lines,
                "catalogError": state.auras_error,
                "stanceVisual": state.visuals[STANCE].report(self.status(&state, STANCE)),
                "gearVisual": state.visuals[GEAR].report(self.status(&state, GEAR)),
            });
            report.extend(rest.as_object().cloned().unwrap_or_default());
        }
        let file = format!("auras-{}.json", session.start);
        let saved = serde_json::to_vec_pretty(&report).map_err(anyhow::Error::from).and_then(|bytes| {
            std::fs::create_dir_all(&self.folder)?;
            Ok(std::fs::write(self.folder.join(&file), bytes)?)
        });
        match saved {
            Ok(()) => format!("Saved as modules/no-more-auras/logs/{file}"),
            Err(error) => {
                self.log(&format!("The recording can't be saved: {error:#}"));
                "The recording can't be saved. The log says why.".into()
            }
        }
    }
}
fn keep(session: &mut Session, name: &str, hook: Result<u64>) {
    match hook {
        Ok(hook) => session.hooks.push(hook),
        Err(_) => session.missing.push(name.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stance_effects_are_guessed_by_name_or_link() {
        for (effect, may) in [
            (json!({"resource":"FX.Twin_Sword_A"}), true),
            (json!({"resource":"X.강철의 결의"}), true),
            (json!({"resource":"X.강철의결의"}), true),
            (json!({"resource":"Test.Other","abnormalId":"100202"}), true),
            (json!({"resource":"Test.Other"}), false),
            (json!({}), false),
        ] {
            assert_eq!(may_be_stance(&effect), may, "{effect}");
        }
    }
}
