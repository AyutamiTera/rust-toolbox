//! A Warrior's potions wait until a chain is over, as the server ends the chain when one is used in
//! it. Nothing is ever used on its own: only what the player or another mod asked for is sent, later.
use super::{warrior::WARRIOR, *};
use toolbox_plugin::RawHookOutcome as R;

/// The best HP and MP potions, both elixirs, and the draught of the Federation Supplies.
const ITEMS: [u64; 5] = [6553, 6563, 7219, 207462, 213826];
/// Blade Waltz's chain, and the time after a parry.
const WALTZ_BUFF: u64 = 104110;
const PARRY_BUFF: u64 = 102010;
/// How long Blade Waltz counts until the server says more.
const WALTZ_GUESS: u64 = 1100;
/// The server takes the parry away a moment before it plays the next skill.
const HANDOFF: u64 = 100;
/// The end of a Blade Draw may never come.
const BLADE_DRAW: u64 = 1100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hold {
    Waltz,
    Parry,
    Handoff,
    Blade,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sure {
    /// Only played here.
    Here,
    /// The server played it.
    Server,
    /// The server gave its buff.
    Buff,
}

struct Held {
    hold: Hold,
    until: u64,
    sure: Sure,
    /// The number of the Blade Draw.
    action: u64,
}

/// An item that waits.
struct Waiting {
    id: u64,
    /// The whole request, as it was.
    packet: Vec<u8>,
    character: u64,
    since: u64,
    /// The longest it may wait: in Blade Waltz, and in a parry.
    limits: (u64, u64),
}

#[derive(Default)]
struct State {
    holds: Vec<Held>,
    waiting: Vec<Waiting>,
    dead: bool,
    timer: Option<(u64, u64)>,
    sent: u32,
    late: u32,
    repeated: u32,
    dropped: u32,
}

impl State {
    fn has(&self, hold: Hold) -> bool {
        self.holds.iter().any(|held| held.hold == hold)
    }
    fn drop_hold(&mut self, hold: Hold) {
        self.holds.retain(|held| held.hold != hold);
    }
    fn hold(&mut self, hold: Hold, until: u64, sure: Sure, action: u64) {
        self.drop_hold(hold);
        self.holds.push(Held { hold, until, sure, action });
    }
    fn waltz(&self) -> Option<Sure> {
        self.holds.iter().find(|held| held.hold == Hold::Waltz).map(|held| held.sure)
    }
    fn parrying(&self) -> bool {
        self.holds.iter().any(|held| held.hold != Hold::Waltz)
    }
    /// Until when an item waits now, or nothing if it doesn't have to.
    fn limit(&self, item: &Waiting) -> Option<u64> {
        let waltz = if self.has(Hold::Waltz) { item.limits.0 } else { 0 };
        let parry = if self.parrying() { item.limits.1 } else { 0 };
        let most = waltz.max(parry);
        (most > 0).then_some(item.since + most)
    }
    fn forget(&mut self) -> Vec<u64> {
        self.holds.clear();
        self.dropped += self.waiting.len() as u32;
        self.waiting.drain(..).map(|item| item.id).collect()
    }
}

#[derive(Default)]
pub(super) struct Items {
    state: Mutex<State>,
    /// Its own request is on the way, so it isn't caught again.
    sending: std::sync::atomic::AtomicBool,
}

fn blade_draw(skill: SkillId) -> bool {
    skill.kind == 1 && !skill.npc && matches!(skill.id, 290930 | 370130)
}

impl Ngsp {
    fn queues_items(&self) -> bool {
        self.flag("enabled") && self.newer_flag("warriorItemQueue") && self.library.job() == WARRIOR
    }

    fn wait_setting(&self, key: &str, most: u64) -> u64 {
        let fallback = crate::defaults()[key].as_u64().unwrap_or(100);
        self.settings.data_shared()[key].as_u64().unwrap_or(fallback).clamp(100, most)
    }

    /// Notes what happened and sends the items that don't have to wait anymore.
    fn items_changed(self: &Arc<Self>, dispatch: &mut Dispatch, why: &str, change: impl FnOnce(&mut State, u64)) {
        let now = (self.clock)();
        let on = self.queues_items();
        let mut ready = Vec::new();
        let mut reports = Vec::new();
        {
            let mut state = self.items.state.lock().unwrap();
            change(&mut state, now);
            state.holds.retain(|held| on && held.until > now);
            let mut index = 0;
            while index < state.waiting.len() {
                let limit = state.limit(&state.waiting[index]);
                let late = limit.is_some_and(|limit| limit <= now);
                if limit.is_some() && !late {
                    index += 1;
                    continue;
                }
                let item = state.waiting.remove(index);
                let same = !state.dead && self.library.job() == WARRIOR && item.character == self.library.game_id();
                reports.push((if same { "sent" } else { "dropped" }, item.id, now - item.since, if late { "too long" } else { why }));
                if same {
                    state.sent += 1;
                    state.late += u32::from(late);
                    ready.push(item);
                } else {
                    state.dropped += 1;
                }
            }
            self.wake_items(&mut state, now);
        }
        for (what, id, waited, why) in reports {
            self.item_note(what, id, waited, why);
        }
        for item in ready {
            self.items.sending.store(true, Ordering::Release);
            let sent = dispatch.write_raw_packet(true, item.packet);
            self.items.sending.store(false, Ordering::Release);
            if let Err(error) = sent {
                self.runtime.record_error(format!("NGSP item {}: {error:#}", item.id));
            }
        }
    }

    /// One timer, for whatever ends next.
    fn wake_items(self: &Arc<Self>, state: &mut State, now: u64) {
        let next = state.holds.iter().map(|held| held.until)
            .chain(state.waiting.iter().filter_map(|item| state.limit(item)))
            .min();
        if state.timer.map(|(at, _)| at) == next {
            return;
        }
        if let Some((_, timer)) = state.timer.take() {
            self.runtime.clone().cancel_timer(timer);
        }
        let Some(next) = next else { return };
        let ngsp = Arc::downgrade(self);
        let timer = self.runtime.clone().timer(&self.owner, next.saturating_sub(now).max(1), None, move |_, dispatch, _| {
            if let Some(ngsp) = ngsp.upgrade() {
                ngsp.items_changed(dispatch, "the chain should be over", |state, _| state.timer = None);
            }
            Ok(())
        });
        match timer {
            Ok(timer) => state.timer = Some((next, timer)),
            Err(error) => self.runtime.record_error(format!("NGSP item timer: {error:#}")),
        }
    }

    fn item_note(&self, what: &str, id: u64, waited: u64, why: &str) {
        self.note(|| format!("item {id} {what} after {waited} ms ({why})"));
        self.diagnostics.item((self.clock)(), what, id, waited, why);
    }

    fn forget_items(&self, why: &str) {
        let mut state = self.items.state.lock().unwrap();
        let dropped = state.forget();
        if let Some((_, timer)) = state.timer.take() {
            self.runtime.clone().cancel_timer(timer);
        }
        drop(state);
        for id in dropped {
            self.item_note("dropped", id, 0, why);
        }
    }

    /// Something asks the server to use an item. Whether that waits now.
    fn catches_item(self: &Arc<Self>, dispatch: &mut Dispatch, bytes: &[u8]) -> Result<bool> {
        if self.items.sending.load(Ordering::Acquire) || !self.queues_items() {
            return Ok(false);
        }
        let now = (self.clock)();
        {
            let state = self.items.state.lock().unwrap();
            if state.dead || !state.holds.iter().any(|held| held.until > now) {
                return Ok(false);
            }
        }
        let packet = dispatch.parse_packet("C_USE_ITEM", Some(3), bytes)?;
        let Some(id) = integer(&packet, "id").filter(|id| ITEMS.contains(id)) else { return Ok(false) };
        if integer(&packet, "gameId").is_some_and(|who| who != 0 && !self.library.is_me(who)) {
            return Ok(false);
        }
        let mut state = self.items.state.lock().unwrap();
        let what = if self.newer_flag("warriorItemCancel") {
            state.dropped += 1;
            "dropped"
        } else if state.waiting.iter().any(|item| item.id == id) {
            // Pressing it again doesn't make it wait longer.
            state.repeated += 1;
            "repeated"
        } else {
            state.waiting.push(Waiting {
                id,
                packet: bytes.to_vec(),
                character: self.library.game_id(),
                since: now,
                limits: (self.wait_setting("warriorWaltzWait", 2000), self.wait_setting("warriorParryWait", 3000)),
            });
            self.wake_items(&mut state, now);
            "queued"
        };
        drop(state);
        self.item_note(what, id, 0, "in a chain");
        Ok(true)
    }

    fn item_stage(self: &Arc<Self>, dispatch: &mut Dispatch, packet: &Packet, fake: bool) {
        let Some(skill) = skill(packet).filter(|skill| skill.kind == 1 && !skill.npc) else { return };
        if integer(packet, "stage") != Some(0) {
            return;
        }
        let action = integer(packet, "id").unwrap_or(0);
        let waltz = skill.id / 10000 == 40;
        self.items_changed(dispatch, "the next skill", |state, now| {
            if state.dead {
                return;
            }
            if waltz && (fake || state.waltz() != Some(Sure::Buff)) {
                state.hold(Hold::Waltz, now + WALTZ_GUESS, if fake { Sure::Here } else { Sure::Server }, 0);
            }
            if fake || skill.id >= 1_000_000 {
                return;
            }
            if !waltz && state.waltz() == Some(Sure::Buff) {
                state.drop_hold(Hold::Waltz);
            }
            if state.parrying() {
                state.drop_hold(Hold::Handoff);
                state.drop_hold(Hold::Blade);
                if blade_draw(skill) {
                    state.hold(Hold::Blade, now + BLADE_DRAW, Sure::Server, action);
                }
            }
        });
    }

    fn item_buff(self: &Arc<Self>, dispatch: &mut Dispatch, packet: &Packet, fake: bool) {
        let id = integer(packet, "id");
        let lasts = |most: u64| match integer(packet, "duration") {
            Some(ms) if ms > 0 => ms.min(most),
            _ => most,
        };
        match id {
            Some(PARRY_BUFF) if !fake => self.items_changed(dispatch, "parried", |state, now| {
                state.drop_hold(Hold::Handoff);
                state.hold(Hold::Parry, now + lasts(3000), Sure::Buff, 0);
            }),
            Some(WALTZ_BUFF) => self.items_changed(dispatch, "Blade Waltz", |state, now| {
                if !fake {
                    state.hold(Hold::Waltz, now + lasts(2000), Sure::Buff, 0);
                } else if !state.has(Hold::Waltz) {
                    state.hold(Hold::Waltz, now + WALTZ_GUESS, Sure::Here, 0);
                }
            }),
            _ => {}
        }
    }

    fn item_buff_end(self: &Arc<Self>, dispatch: &mut Dispatch, packet: &Packet) {
        let id = integer(packet, "id");
        if !matches!(id, Some(PARRY_BUFF | WALTZ_BUFF)) {
            return;
        }
        self.items_changed(dispatch, "the chain is over", |state, now| {
            if id == Some(PARRY_BUFF) && state.has(Hold::Parry) {
                state.drop_hold(Hold::Parry);
                state.hold(Hold::Handoff, now + HANDOFF, Sure::Server, 0);
            } else if id == Some(WALTZ_BUFF) && state.waltz().is_some_and(|sure| sure != Sure::Here) {
                state.drop_hold(Hold::Waltz);
            }
        });
    }

    pub(super) fn install_items(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let mut runtime = self.runtime.clone();
        // Before anything is kept from the game, and before NGSP plays the next skill.
        let early = |fake| HookOptions {
            order: -100.0,
            filter: HookFilter { fake, silenced: None, ..HookFilter::default() },
            ..HookOptions::default()
        };
        for (name, version, fake) in [
            (STAGE.0, STAGE.1, None),
            (END.0, END.1, Some(false)),
            ("S_ABNORMALITY_BEGIN", 4, None),
            ("S_ABNORMALITY_REFRESH", 2, None),
            ("S_ABNORMALITY_END", 1, Some(false)),
            ("S_CREATURE_LIFE", 3, Some(false)),
            ("S_START_COOLTIME_ITEM", 1, Some(false)),
        ] {
            let ngsp = self.clone();
            runtime.hook_lazy_readonly(&self.owner, dispatch, name, version, early(fake), move |dispatch, view, fake, _| {
                // Death counts even while the queue is off, so that it knows when it is turned on.
                if name != "S_CREATURE_LIFE" && !ngsp.queues_items() {
                    return None;
                }
                let packet = view.parsed(dispatch).ok()?;
                let mine = match name {
                    "S_START_COOLTIME_ITEM" => true,
                    "S_ACTION_STAGE" | "S_ACTION_END" | "S_CREATURE_LIFE" => integer(packet, "gameId").is_some_and(|id| ngsp.library.is_me(id)),
                    _ => integer(packet, "target").is_some_and(|id| ngsp.library.is_me(id)),
                };
                if !mine {
                    return None;
                }
                match name {
                    "S_ACTION_STAGE" => ngsp.item_stage(dispatch, packet, fake),
                    "S_ACTION_END" => {
                        let action = integer(packet, "id");
                        if skill(packet).is_some_and(blade_draw) {
                            ngsp.items_changed(dispatch, "Blade Draw is over", |state, _| {
                                state.holds.retain(|held| held.hold != Hold::Blade || Some(held.action) != action);
                            });
                        }
                    }
                    "S_ABNORMALITY_END" => ngsp.item_buff_end(dispatch, packet),
                    "S_CREATURE_LIFE" => {
                        let dead = packet.get("alive") == Some(&F::Bool(false));
                        ngsp.items.state.lock().unwrap().dead = dead;
                        if dead {
                            ngsp.forget_items("died");
                        }
                    }
                    "S_START_COOLTIME_ITEM" => {
                        // Used in some other way already.
                        let item = integer(packet, "item").filter(|_| integer(packet, "cooldown").is_some_and(|left| left > 0));
                        let mut state = ngsp.items.state.lock().unwrap();
                        let before = state.waiting.len();
                        state.waiting.retain(|waiting| Some(waiting.id) != item);
                        if state.waiting.len() < before {
                            state.dropped += 1;
                            drop(state);
                            ngsp.item_note("dropped", item.unwrap_or(0), 0, "it is on cooldown");
                        }
                    }
                    _ => ngsp.item_buff(dispatch, packet, fake),
                }
                None
            })?;
        }
        for name in ["S_LOGIN", "S_LOAD_TOPO", "S_RETURN_TO_LOBBY"] {
            let ngsp = self.clone();
            runtime.hook_event(&self.owner, dispatch, name, early(Some(false)), move |_, _| {
                ngsp.forget_items("left the zone");
                None
            })?;
        }
        let ngsp = self.clone();
        runtime.hook_parsed_readonly(&self.owner, dispatch, "S_SPAWN_ME", 3, early(Some(false)), move |_, packet, _, _| {
            ngsp.items.state.lock().unwrap().dead = packet.get("alive") == Some(&F::Bool(false));
            ngsp.forget_items("arrived");
            None
        })?;
        let ngsp = self.clone();
        let mut asked = early(None);
        asked.filter.silenced = Some(false);
        runtime.hook_raw(&self.owner, dispatch, "C_USE_ITEM", asked, move |dispatch, _, bytes, _, _, _| match ngsp.catches_item(dispatch, bytes) {
            Ok(true) => R::Silenced,
            Ok(false) => R::Pass,
            Err(error) => {
                ngsp.runtime.record_error(format!("NGSP C_USE_ITEM: {error:#}"));
                R::Pass
            }
        })?;
        Ok(())
    }

    /// Sends what still waits, as nothing holds it back anymore.
    pub(super) fn release_items(self: &Arc<Self>, dispatch: &mut Dispatch) {
        self.items_changed(dispatch, "turned off", |state, _| state.holds.clear());
    }

    pub(super) fn item_command(self: &Arc<Self>, dispatch: &mut Dispatch, words: &[&str]) -> Result<String> {
        const HELP: &str = "Use ngpot on, ngpot off, ngpot status, ngpot cancel on, ngpot cancel off, ngpot wait bw 1100 or ngpot wait parry 2200.";
        match words {
            [] | ["status"] => {}
            ["on"] => self.settings.change("warriorItemQueue", json!(true), true)?,
            ["off"] => {
                self.settings.change("warriorItemQueue", json!(false), true)?;
                self.release_items(dispatch);
            }
            ["cancel", word @ ("on" | "off")] => {
                self.settings.change("warriorItemCancel", json!(*word == "on"), true)?;
                if *word == "on" {
                    let mut state = self.items.state.lock().unwrap();
                    state.dropped += state.waiting.len() as u32;
                    state.waiting.clear();
                }
            }
            ["wait", rest @ ..] => {
                let (kind, amount) = match rest {
                    [amount] => ("bw", *amount),
                    [kind, amount] => (*kind, *amount),
                    _ => return Ok(HELP.into()),
                };
                let (key, most) = match kind {
                    "bw" => ("warriorWaltzWait", 2000),
                    "parry" => ("warriorParryWait", 3000),
                    _ => return Ok(HELP.into()),
                };
                let Some(ms) = amount.parse::<u64>().ok().filter(|ms| (100..=most).contains(ms)) else {
                    return Ok(format!("Type a number from 100 to {most}."));
                };
                self.settings.change(key, json!(ms), true)?;
            }
            _ => return Ok(HELP.into()),
        }
        let state = self.items.state.lock().unwrap();
        let mode = match (self.newer_flag("warriorItemQueue"), self.newer_flag("warriorItemCancel")) {
            (false, _) => "Potions Wait for Your Chain is OFF.".to_owned(),
            (true, true) => "Potions Wait for Your Chain is ON. A potion pressed in a chain is dropped.".to_owned(),
            (true, false) => format!(
                "Potions Wait for Your Chain is ON. They wait up to {} ms in Blade Waltz and {} ms after a parry.",
                self.wait_setting("warriorWaltzWait", 2000), self.wait_setting("warriorParryWait", 3000)
            ),
        };
        Ok(format!(
            "{mode} Waiting: {}. Sent: {}, {} of them after the longest wait. Pressed again: {}. Dropped: {}.",
            state.waiting.len(), state.sent, state.late, state.repeated, state.dropped
        ))
    }
}
