//! Looks for known trouble in what is recorded. It only watches.
use super::{group, Record};
use serde_json::{json, Value};
use std::{collections::VecDeque, sync::Arc};

const WALTZ_LOCK: u64 = 104101;
const PARRY: u32 = 320100;
const DEATH_FROM_ABOVE: u32 = 100700;
/// Skills that lead right into a Blade Draw.
const BEFORE_BLADE: [u32; 6] = [3, 16, 17, 19, 28, 39];
/// How long the server's answer to a skill may take.
const ANSWER: u64 = 3000;

/// Something to write down.
pub(super) struct Found {
    pub reason: &'static str,
    pub detail: Value,
    /// It is worth keeping what happened around it.
    pub keep: bool,
}

struct Lock {
    since: u64,
    seq: u64,
    lasts: Value,
    from: Option<u32>,
    server: Option<(Value, u64, bool)>,
    late: bool,
}

struct Parry {
    since: u64,
    seq: u64,
    before: Value,
    sent_again: u32,
    held: Option<u64>,
    server: Option<u64>,
    here: Option<u64>,
    rejected: Option<u64>,
    next_here: Vec<Value>,
    next_server: Vec<Value>,
}

/// A skill that was played here.
struct Played {
    id: u64,
    skill: u32,
    stage: u64,
    since: u64,
    seq: u64,
    /// The server's number and version of it.
    server: Option<(u64, u32)>,
    ambiguous: bool,
    /// For a chained Blade Draw: the skill before it, and why it should be chained.
    before: Option<(u64, u32)>,
    basis: &'static str,
    /// When stopping it would have been considered.
    doubted: Option<u64>,
    done: bool,
}

#[derive(Default)]
pub(super) struct Checks {
    lock: Option<Lock>,
    parry: Option<Parry>,
    parry_ended: Option<u64>,
    defended: Option<u64>,
    without_buff: Option<u64>,
    speed: Option<(u64, u64, u32, u64, f64, f64)>,
    played: VecDeque<Played>,
    /// The press that is being handled.
    pressed: Vec<Arc<Record>>,
    found: Vec<Found>,
}

fn blade(skill: u32) -> bool {
    matches!(skill / 10000, 29 | 37)
}

impl Checks {
    pub(super) fn found(&mut self) -> Vec<Found> {
        std::mem::take(&mut self.found)
    }
    fn say(&mut self, reason: &'static str, keep: bool, detail: Value) {
        self.found.push(Found { reason, detail, keep });
    }

    /// Ends what has gone on for long enough.
    pub(super) fn tick(&mut self, now: u64) {
        if self.parry.as_ref().is_some_and(|parry| now >= parry.since + 1500) {
            self.end_parry(now, "window");
        }
        for at in 0..self.played.len() {
            let played = &mut self.played[at];
            if !played.done && played.doubted.is_some_and(|since| now >= since + ANSWER) {
                played.done = true;
                let detail = json!({"localId":played.id,"predicted":played.skill,"outcome":"NO_UNAMBIGUOUS_SERVER_STAGE"});
                self.say("BD_SHADOW_RESULT", true, detail);
            }
        }
    }

    pub(super) fn see(&mut self, record: &Arc<Record>, before: Option<&Arc<Record>>) {
        let state = &record.state;
        if !state.on || (&*record.name == "S_CREATURE_LIFE" && record.data["alive"] == false) {
            *self = Self { found: std::mem::take(&mut self.found), ..Self::default() };
            return;
        }
        self.tick(record.t);
        self.see_blade(record);
        if record.after {
            if record.data["id"] == WALTZ_LOCK && record.name.starts_with("S_ABNORMALITY_") {
                self.see_lock(record);
            }
            if let ("C_START_SKILL", false, Some(before)) = (record.name.as_ref(), record.fake, before) {
                self.see_press(record, before);
            }
            return;
        }
        let skill = record.skill();
        if !record.fake && &*record.name == "S_DEFEND_SUCCESS" {
            self.defended = Some(record.t);
        }
        self.see_parry(record, skill);
        if &*record.name == "S_ACTION_END" && record.fake && skill == Some(PARRY) {
            self.parry_ended = Some(record.t);
        }
        let Some(skill) = skill.filter(|_| &*record.name == "S_ACTION_STAGE" && record.data["stage"] == 0) else { return };
        let action = record.data["id"].as_u64().unwrap_or(0);
        let speed = record.data["speed"].as_f64().unwrap_or(0.0);
        if record.fake {
            if skill != PARRY {
                self.parry_ended = None;
            }
            self.speed = Some((record.t, record.seq, skill, action, speed, state.attack_speed));
            return;
        }
        let here = state.here.as_ref();
        if matches!(skill, 400119 | 400129 | 410190) {
            let detail = json!({"skill":skill,"local":here.map(|act| act.skill),"buffs":state.buffs});
            self.say("RARE_SERVER_VARIANT", true, detail);
        }
        let Some((since, seq, _, _, expected, attack_speed)) = self.speed.filter(|(since, _, played, action, ..)| {
            *played == skill && here.is_some_and(|act| act.skill == skill && act.id == *action) && record.t - since <= 250
        }) else { return };
        self.speed = None;
        let off = (speed - expected).abs();
        if off > 0.00001 {
            self.say("SKILL_SPEED_DIFFERENCE", off >= 0.04999 || attack_speed == state.attack_speed, json!({
                "skill":skill,"startSeq":seq,"predictedSpeed":expected,"serverSpeed":speed,
                "aspd":attack_speed,"aspdNow":state.attack_speed,"ageMs":record.t - since
            }));
        }
    }

    /// Blade Waltz locks itself for a moment. It should be free again when the server says so.
    fn see_lock(&mut self, record: &Record) {
        if &*record.name == "S_ABNORMALITY_END" {
            if record.silenced { return; }
            let Some(lock) = self.lock.take() else { return };
            let age = record.t - lock.since;
            let server = lock.server.map(|(lasts, seq, silenced)| json!({"serverMs":lasts,"serverSeq":seq,"serverSilenced":silenced}));
            self.say("WALTZ_LOCK_END", record.fake && age >= 450, json!({
                "startSeq":lock.seq,"localMs":lock.lasts,"localSkill":lock.from,"server":server,
                "ageMs":age,"endedBy":if record.fake { "local" } else { "server" }
            }));
        } else if self.lock.as_ref().is_none_or(|_| record.fake) && !record.silenced {
            // NGSP doesn't show its own buffs to the game, so the server's counts from the start.
            self.lock = Some(Lock {
                since: record.t, seq: record.seq, lasts: record.data["duration"].clone(),
                from: record.state.here.as_ref().map(|act| act.skill), server: None, late: false,
            });
        } else if let Some(lock) = self.lock.as_mut().filter(|lock| !record.fake && record.t - lock.since <= 1000) {
            lock.server = Some((record.data["duration"].clone(), record.seq, record.silenced));
        }
    }

    fn see_press(&mut self, record: &Record, press: &Record) {
        let Some(skill) = press.skill() else { return };
        let before = press.state.here.as_ref();
        let buffs = &press.state.buffs;
        let after = record.state.here.as_ref().map(|act| act.skill);
        if matches!(skill, 400100 | 400110 | 400120) {
            let Some(lock) = self.lock.as_mut().filter(|_| buffs.contains(&(WALTZ_LOCK as u32))) else { return };
            let age = press.t.saturating_sub(lock.since);
            if !(450..=2000).contains(&age) || std::mem::replace(&mut lock.late, true) {
                return;
            }
            let detail = json!({
                "startSeq":lock.seq,"inputSeq":press.seq,"ageMs":age,"prior":before.map(|act| act.skill),"requested":skill,
                "silenced":record.silenced,"localAfter":after,"buffs":buffs,"causeProven":false
            });
            self.say("WALTZ_LATE_INPUT", true, detail);
        } else if matches!(skill, 290900 | 370100) {
            let parrying = before.filter(|act| act.skill == PARRY).map(|act| act.id);
            let released = self.parry_ended.map(|ended| press.t.saturating_sub(ended));
            if parrying.is_none() && !(before.is_none() && released.is_some_and(|ms| ms <= 150)) {
                return;
            }
            let chained = buffs.contains(&102010) || buffs.contains(&104110);
            let keep = !chained && parrying.is_some() && self.without_buff != parrying;
            if keep {
                self.without_buff = parrying;
            }
            let defended = self.defended.map(|at| press.t.saturating_sub(at)).filter(|ms| *ms <= 3000);
            self.say("PARRY_BLADE_INPUT", keep, json!({
                "inputSeq":press.seq,"requested":skill,"releaseMs":released.filter(|_| parrying.is_none()),
                "prior":before.map(|act| act.skill),"buffs":buffs,"hasChainBuff":chained,"recentDefendMs":defended,
                "silenced":record.silenced,"localAfter":after
            }));
        }
    }

    fn end_parry(&mut self, now: u64, why: &str) {
        let Some(parry) = self.parry.take() else { return };
        self.say("DFA_PARRY_RESULT", false, json!({
            "inputSeq":parry.seq,"prior":parry.before,"retries":parry.sent_again,"holdMs":parry.held,
            "serverStageSeq":parry.server,"localStageSeq":parry.here,"rejectSeq":parry.rejected,
            "nextLocal":parry.next_here,"nextServer":parry.next_server,"observedMs":now - parry.since,"closedBy":why
        }));
    }

    /// A block pressed during Death From Above.
    fn see_parry(&mut self, record: &Record, skill: Option<u32>) {
        let press = &*record.name == "C_PRESS_SKILL" && skill == Some(PARRY);
        let down = record.data["press"] == true;
        if press && down && !record.fake {
            self.end_parry(record.t, "new-press");
            self.parry_ended = None;
            let Some(before) = record.state.here.as_ref().filter(|act| act.skill == DEATH_FROM_ABOVE) else { return };
            let before = json!({"skill":before.skill,"id":before.id});
            self.say("DFA_PARRY_INPUT", true, json!({"inputSeq":record.seq,"prior":before,"aspd":record.state.attack_speed}));
            self.parry = Some(Parry {
                since: record.t, seq: record.seq, before, sent_again: 0, held: None, server: None, here: None,
                rejected: None, next_here: vec![], next_server: vec![],
            });
            return;
        }
        let Some(parry) = &mut self.parry else { return };
        let age = record.t - parry.since;
        if press && down {
            parry.sent_again += 1;
        } else if press && !record.fake {
            parry.held.get_or_insert(age);
        }
        // The server leaves out the kind of the skill here.
        if !record.fake && &*record.name == "S_CANNOT_START_SKILL" && record.data["skill"]["id"] == PARRY {
            parry.rejected.get_or_insert(record.seq);
        }
        let Some(skill) = skill.filter(|_| &*record.name == "S_ACTION_STAGE" && record.data["stage"] == 0) else { return };
        if skill == PARRY {
            if record.fake { parry.here = Some(record.seq) } else { parry.server.get_or_insert(record.seq); }
        } else {
            let next = if record.fake { &mut parry.next_here } else { &mut parry.next_server };
            if next.len() < 2 {
                next.push(json!({"skill":skill,"seq":record.seq,"ageMs":age}));
            }
        }
    }

    /// Would it have been right to stop a chained Blade Draw when the server cut the skill before it?
    fn see_blade(&mut self, record: &Arc<Record>) {
        if record.name.starts_with("C_START_") || &*record.name == "C_PRESS_SKILL" {
            if record.after { self.pressed.pop(); } else { self.pressed.push(record.clone()); }
            return;
        }
        if record.after { return; }
        let (id, stage, t) = (record.data["id"].as_u64().unwrap_or(0), record.data["stage"].as_u64().unwrap_or(0), record.t);
        let Some(skill) = record.skill() else { return };
        match (record.name.as_ref(), record.fake) {
            ("S_ACTION_STAGE", true) => {
                if let Some(played) = self.played.iter_mut().find(|played| played.id == id) {
                    (played.skill, played.stage) = (skill, stage);
                    return;
                }
                let press = self.pressed.last().filter(|press| {
                    blade(skill) && skill % 100 == 30 && stage == 0 && !press.fake && press.skill().is_some_and(blade)
                });
                let before = press.and_then(|press| press.state.here.as_ref()).map(|act| (act.id, act.skill));
                let basis = match (before, press) {
                    (Some((_, skill)), _) if BEFORE_BLADE.contains(&(skill / 10000)) => "direct-predecessor-possible",
                    (Some(_), Some(press)) if press.state.buffs.iter().any(|id| matches!(id, 102010 | 104110)) => "buff-predecessor-unproven",
                    _ => "unknown",
                };
                self.played.push_back(Played {
                    id, skill, stage, since: t, seq: record.seq, server: None, ambiguous: false, before, basis, doubted: None, done: false,
                });
                if self.played.len() > 64 {
                    self.played.pop_front();
                }
            }
            ("S_ACTION_STAGE", false) => {
                if self.played.iter().any(|played| played.server.is_some_and(|(action, _)| action == id)) {
                    return;
                }
                let fits: Vec<usize> = (0..self.played.len()).filter(|at| {
                    let played = &self.played[*at];
                    played.server.is_none() && t - played.since <= ANSWER && played.stage == stage && played.skill / 100 == skill / 100
                }).collect();
                // An answer that fits more than one says nothing about any of them.
                let one = matches!(fits[..], [at] if !self.played[at].ambiguous);
                for at in fits {
                    let played = &mut self.played[at];
                    let waits = played.doubted.is_some() && !played.done;
                    let (local, predicted, since) = (played.id, played.skill, played.doubted.unwrap_or(t));
                    if one {
                        played.server = Some((id, skill));
                        played.done = true;
                    } else {
                        played.ambiguous = true;
                    }
                    if waits && one {
                        let outcome = if skill == predicted { "SERVER_CHAIN_CONFIRMED" } else if skill % 100 == 0 { "SERVER_HARDCAST_CONFIRMED" } else { "SERVER_OTHER_VARIANT" };
                        self.say("BD_SHADOW_RESULT", true, json!({
                            "localId":local,"predicted":predicted,"actual":skill,"serverId":id,"outcome":outcome,"sinceDecisionMs":t - since
                        }));
                    } else if waits {
                        self.say("BD_SHADOW_AMBIGUOUS_RESPONSE", true, json!({"localId":local,"predicted":predicted,"actual":skill,"serverId":id}));
                    }
                }
            }
            ("S_ACTION_END", false) if record.data["type"] == 9 => {
                let Some(here) = &record.state.here else { return };
                let Some(at) = self.played.iter().position(|played| played.id == here.id) else { return };
                let played = &self.played[at];
                let cut = played.before.and_then(|(before, _)| self.played.iter().find(|played| played.id == before))
                    .is_some_and(|before| before.server.is_some_and(|(action, version)| action == id && version / 100 == skill / 100));
                if !cut || played.basis == "unknown" || played.server.is_some() || played.doubted.is_some() || played.ambiguous || t - played.since > ANSWER {
                    return;
                }
                let detail = json!({
                    "localId":played.id,"predicted":played.skill,"startSeq":played.seq,"predecessor":played.before,"predecessorServerId":id,
                    "chainBasis":played.basis,"chainDependencyProven":false,"interruptSeq":record.seq,"ageMs":t - played.since
                });
                self.played[at].doubted = Some(t);
                self.say("BD_SHADOW_WOULD_CANCEL", true, detail);
            }
            ("S_ACTION_END", true) => {
                if let Some(played) = self.played.iter().find(|played| played.id == id && played.doubted.is_some() && !played.done) {
                    let detail = json!({"localId":id,"predicted":played.skill,"endType":record.data["type"],"eventSeq":record.seq});
                    self.say("BD_SHADOW_LOCAL_END", true, detail);
                }
            }
            _ => {}
        }
    }

}

/// The server played another version of the skill than NGSP did.
pub(super) fn other_version(record: &Record) -> Option<Value> {
    let here = record.state.here.as_ref()?;
    let skill = record.skill()?;
    (record.data["stage"] == here.stage && here.skill != skill && group(here.skill) == group(skill))
        .then(|| json!({"predicted":here.skill,"actual":skill,"action":record.data["id"]}))
}
