//! The mod in a game: remembers who has which aura, and tells the game to stop drawing its glow.
use crate::{
    lookup::{gear_lines, nodes, Asker, Auras, Reading, STANCES},
    recorder::Session,
    visual::{Visual, ATTEMPTS},
    ID, MODES,
};
use anyhow::{Context, Result};
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};
use std::{
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use toolbox_plugin::{
    chat::Chat,
    game::{GameState, State as Lifecycle},
    game_model::Model,
    packet,
    ports::{Millis, Port, Services},
    query::Ticket,
    runtime::{Owner, Runtime},
    settings::Settings,
    Dispatch, FieldValue, HookFilter, HookOptions,
};

/// The game can draw a glow again without telling anyone, so all of them are removed this often.
const MAINTENANCE_MS: u64 = 60_000;
/// In a town not everyone is done at once.
const BATCH: usize = 6;
const BATCH_EVERY_MS: u64 = 250;
/// How long the model of someone who just appeared may take to load.
const LOADING_MS: u64 = 5000;

/// The two kinds of glow, as places in `State::visuals`.
pub const STANCE: usize = 0;
pub const GEAR: usize = 1;
const BOTH: [usize; 2] = [STANCE, GEAR];

/// Someone nearby, or you.
#[derive(Default)]
struct Player {
    /// The auras that are on now.
    buffs: IndexSet<u32>,
    loading_until: u64,
    waits_for_scene: bool,
    /// Only known from the packet that shows a real player.
    template: Option<i64>,
    next_at: u64,
}
impl Player {
    fn is_warrior(&self) -> bool {
        self.template.is_some_and(|template| template % 100 == 1)
    }
}
/// What is still asked for from the game's files.
struct Questions {
    /// The gear's lines and their texts, until both are there.
    lines: Option<(Result<Vec<Value>, Ticket>, Result<Vec<Value>, Ticket>)>,
    readings: Vec<Reading>,
}
#[derive(Default)]
pub struct State {
    pub visuals: [Visual; 2],
    pub auras: Auras,
    pub auras_error: Option<String>,
    players: IndexMap<u64, Player>,
    /// Watching the glows. Off in combat.
    hooks: Vec<u64>,
    /// Watching who is nearby. On as long as you play.
    world_hooks: Vec<u64>,
    interval: Option<u64>,
    batch: Option<u64>,
    queue: Vec<u64>,
    tickets: u64,
    questions: Option<Questions>,
    pub session: Option<Session>,
}

pub struct Mod {
    pub state: Mutex<State>,
    pub settings: Arc<Settings>,
    pub model: Arc<Model>,
    game: Arc<GameState>,
    chat: Arc<Chat>,
    prefix: String,
    pub owner: Owner,
    pub clock: Millis,
    pub runtime: Runtime,
    pub asker: Option<Asker>,
    pub folder: PathBuf,
    /// The settings that were already acted on.
    seen: Mutex<(u64, Value)>,
    /// Something was asked from the game's files.
    pub waiting: AtomicBool,
    seen_revision: AtomicU64,
}

pub fn number(value: Option<&FieldValue>) -> u64 {
    value.and_then(FieldValue::as_u64).unwrap_or(0)
}

impl Mod {
    /// Your number in this game, or 0.
    pub fn me(&self) -> u64 {
        self.model.me.snapshot()["gameId"].as_u64().unwrap_or(0)
    }
    pub fn fighting(&self) -> bool {
        self.model.me.in_combat()
    }
    fn loading(&self) -> bool {
        self.game.snapshot().loading
    }
    pub fn setting(&self, key: &str) -> String {
        self.settings.data_shared()[key].as_str().unwrap_or_default().to_owned()
    }
    fn mode(&self) -> String {
        let mode = self.setting("mode");
        if MODES.iter().any(|(known, _)| *known == mode) { mode } else { "all".into() }
    }
    pub fn say(&self, dispatch: &mut Dispatch, text: &str) -> Result<()> {
        self.chat.message(dispatch, Some(&self.prefix), text)
    }
    pub fn log(&self, text: &str) {
        self.chat.log(&format!("[{ID}] {text}"));
    }
    fn stop_timers(&self, timers: impl IntoIterator<Item = u64>) {
        let mut runtime = self.runtime.clone();
        for timer in timers {
            runtime.cancel_timer(timer);
        }
    }

    /// Whether this glow is hidden on this character.
    fn enabled(&self, kind: usize, target: u64) -> bool {
        let mode = self.mode();
        if target == 0 || self.fighting() || mode == "off" || (kind == STANCE && self.setting("stance") == "off") {
            return false;
        }
        let me = self.me();
        match mode.as_str() {
            "self" => me == target,
            "others" => me != 0 && me != target,
            _ => true,
        }
    }
    /// Tells only your own game to stop drawing it.
    fn remove(&self, dispatch: &mut Dispatch, kind: usize, target: u64, name: &str, periodic: bool) {
        if self.fighting() {
            return;
        }
        match packet::send(dispatch, "S_REMOVE_EFFECT", 1, json!({"gameId":target,"name":name})) {
            Ok(true) => {
                let mut state = self.state.lock().unwrap();
                state.visuals[kind].sent += 1;
                state.visuals[kind].periodic += u64::from(periodic);
            }
            Ok(false) => {}
            Err(error) => self.log(&format!("S_REMOVE_EFFECT: {error:#}")),
        }
    }
    fn schedule(self: &Arc<Self>, state: &mut State, kind: usize, target: u64, name: Option<String>, buff: Option<u32>, loading: bool) {
        let Some(name) = name else { return };
        if !self.enabled(kind, target) {
            return;
        }
        state.tickets += 1;
        let ticket = state.tickets;
        let Some(timer) = self.start_task_timer(kind, target, ticket, ATTEMPTS[0]) else { return };
        let old = state.visuals[kind].add(target, name, buff, timer, ticket, loading);
        self.stop_timers(old);
    }
    /// The buff itself reaches the game first; the removal follows.
    fn start_task_timer(self: &Arc<Self>, kind: usize, target: u64, ticket: u64, delay: u64) -> Option<u64> {
        let this = self.clone();
        let timer = self.runtime.clone().timer(&self.owner, delay, None, move |_, dispatch, _| {
            this.finish_task(dispatch, kind, target, ticket);
            Ok(())
        });
        timer.map_err(|error| self.log(&format!("{error:#}"))).ok()
    }
    fn finish_task(self: &Arc<Self>, dispatch: &mut Dispatch, kind: usize, target: u64, ticket: u64) {
        let name = {
            let mut state = self.state.lock().unwrap();
            let pending = &mut state.visuals[kind].pending;
            let Some(tasks) = pending.get_mut(&target) else { return };
            let Some(at) = tasks.iter().position(|task| task.ticket == ticket) else { return };
            let task = &mut tasks[at];
            let name = task.name.clone();
            let next = task.attempt + 1;
            let again = (task.loading && next < ATTEMPTS.len())
                .then(|| self.start_task_timer(kind, target, ticket, ATTEMPTS[next] - ATTEMPTS[next - 1]))
                .flatten();
            if let Some(timer) = again {
                (task.attempt, task.timer) = (next, timer);
            } else {
                tasks.remove(at);
                if tasks.is_empty() {
                    pending.remove(&target);
                }
            }
            name
        };
        self.remove(dispatch, kind, target, &name, false);
    }

    fn kind(state: &State, buff: u32) -> Option<usize> {
        if STANCES.contains(&buff) { Some(STANCE) } else { state.auras.ids.contains_key(&buff).then_some(GEAR) }
    }
    fn observe(self: &Arc<Self>, target: u64, buff: u32) {
        let state = &mut *self.state.lock().unwrap();
        let Some(kind) = Self::kind(state, buff).filter(|_| target != 0) else { return };
        let player = state.players.entry(target).or_default();
        player.buffs.insert(buff);
        let loading = player.loading_until > (self.clock)();
        let name = state.visuals[kind].name(buff).cloned();
        self.schedule(state, kind, target, name, Some(buff), loading);
    }
    fn ended(&self, target: u64, buff: u32) {
        let state = &mut *self.state.lock().unwrap();
        if let Some(player) = state.players.get_mut(&target) {
            player.buffs.shift_remove(&buff);
        }
        if let Some(kind) = Self::kind(state, buff) {
            self.stop_timers(state.visuals[kind].cancel(target, Some(buff)));
        }
    }
    /// Your own auras, also those from before the mod watched.
    fn look_at_self(&self, state: &mut State) {
        let me = self.me();
        if me == 0 {
            return;
        }
        for buff in self.model.me.abnormality_ids() {
            if Self::kind(state, buff).is_some() && self.model.me.abnormality(buff).is_some_and(|(_, left)| left > 0) {
                state.players.entry(me).or_default().buffs.insert(buff);
            }
        }
    }
    fn on_appearance(self: &Arc<Self>, state: &mut State, kind: usize, target: u64) {
        // The removal for a known aura may already wait.
        if !state.visuals[kind].pending.contains_key(&target) {
            let name = state.visuals[kind].shared().cloned();
            self.schedule(state, kind, target, name, None, false);
        }
    }
    /// Removes what is known about this character, of one kind or both.
    fn apply(self: &Arc<Self>, state: &mut State, target: u64, only: Option<usize>, appeared: bool) {
        let Some(player) = state.players.get(&target) else { return };
        let loading = player.loading_until > (self.clock)();
        let (template, warrior, waits) = (player.template, player.is_warrior(), player.waits_for_scene);
        for buff in player.buffs.iter().copied().collect::<Vec<_>>() {
            let Some(kind) = Self::kind(state, buff).filter(|kind| only.is_none_or(|only| only == *kind)) else { continue };
            let name = state.visuals[kind].name(buff).cloned();
            self.schedule(state, kind, target, name, Some(buff), loading);
        }
        // Someone can walk into view with the glow, but without any packet about the buff.
        if !appeared || template.is_none() || waits {
            return;
        }
        if only != Some(STANCE) {
            self.on_appearance(state, GEAR, target);
        }
        if only != Some(GEAR) && warrior {
            self.on_appearance(state, STANCE, target);
        }
    }
    fn apply_all(self: &Arc<Self>, only: Option<usize>, appeared: bool) {
        let state = &mut *self.state.lock().unwrap();
        if state.hooks.is_empty() || self.fighting() {
            return;
        }
        self.look_at_self(state);
        for target in state.players.keys().copied().collect::<Vec<_>>() {
            self.apply(state, target, only, appeared);
        }
    }
    /// A character's model is built, now or again. With `known` only if it is already on the list.
    fn spawn(self: &Arc<Self>, state: &mut State, target: u64, appeared: bool) {
        if target == 0 {
            return;
        }
        let player = state.players.entry(target).or_default();
        player.loading_until = (self.clock)() + LOADING_MS;
        if appeared {
            player.waits_for_scene = self.loading();
        }
        self.apply(state, target, None, appeared);
    }
    fn spawn_known(self: &Arc<Self>, target: u64, appeared: bool) {
        let state = &mut *self.state.lock().unwrap();
        if state.players.contains_key(&target) {
            self.spawn(state, target, appeared);
        }
    }
    fn spawn_scene(self: &Arc<Self>, state: &mut State) {
        self.look_at_self(state);
        let me = self.me();
        if me != 0 {
            state.players.entry(me).or_default();
        }
        // Others can arrive before you do.
        for target in state.players.keys().copied().collect::<Vec<_>>() {
            let player = &mut state.players[&target];
            let appeared = std::mem::take(&mut player.waits_for_scene);
            player.loading_until = (self.clock)() + LOADING_MS;
            self.apply(state, target, None, appeared);
        }
    }

    fn stop_batches(&self, state: &mut State) {
        self.stop_timers(state.batch.take());
        state.queue.clear();
    }
    fn clear(&self, state: &mut State, kinds: &[usize]) {
        for kind in kinds {
            self.stop_timers(state.visuals[*kind].clear());
        }
    }
    /// What to remove from someone whose glow may have come back.
    fn due(&self, state: &State, kind: usize, target: u64, own: bool) -> Option<String> {
        let (visual, player) = (&state.visuals[kind], state.players.get(&target)?);
        if visual.found.is_none() || !self.enabled(kind, target) || visual.pending.contains_key(&target) {
            return None;
        }
        // Without a buff packet, only a real player gets the glow that everyone shares.
        let shared = !own && if kind == STANCE { player.is_warrior() } else { player.template.is_some() };
        player.buffs.iter().find_map(|buff| visual.name(*buff)).or_else(|| visual.shared().filter(|_| shared)).cloned()
    }
    fn maintain(self: &Arc<Self>, dispatch: &mut Dispatch) {
        let (mode, me) = (self.mode(), self.me());
        if me == 0 || mode == "off" || self.loading() {
            return;
        }
        if mode != "others" {
            let due = {
                let state = &mut *self.state.lock().unwrap();
                self.look_at_self(state);
                BOTH.map(|kind| self.due(state, kind, me, true))
            };
            self.remove_due(dispatch, me, due);
        }
        if mode != "self" {
            {
                let mut state = self.state.lock().unwrap();
                if !state.queue.is_empty() {
                    return;
                }
                state.queue = state.players.keys().copied().filter(|target| *target != me).collect();
            }
            self.next_batch(dispatch);
        }
    }
    fn remove_due(&self, dispatch: &mut Dispatch, target: u64, due: [Option<String>; 2]) {
        for (kind, name) in due.into_iter().enumerate() {
            if let Some(name) = name {
                self.remove(dispatch, kind, target, &name, true);
            }
        }
    }
    fn next_batch(self: &Arc<Self>, dispatch: &mut Dispatch) {
        let me = self.me();
        {
            let state = &mut *self.state.lock().unwrap();
            state.batch = None;
            if me == 0 || self.loading() {
                return self.stop_batches(state);
            }
        }
        let now = (self.clock)();
        for _ in 0..BATCH {
            let (target, due) = {
                let state = &mut *self.state.lock().unwrap();
                let Some(target) = state.queue.last().copied() else { break };
                let next_at = state.players.get(&target).map(|player| player.next_at);
                // If others left, someone can be up earlier than a minute after the last time.
                if let Some(next_at) = next_at.filter(|next_at| *next_at > now) {
                    state.batch = self.start_batch_timer(next_at - now);
                    return;
                }
                state.queue.pop();
                if target == me {
                    continue;
                }
                let Some(player) = state.players.get_mut(&target) else { continue };
                player.next_at = now + MAINTENANCE_MS;
                (target, BOTH.map(|kind| self.due(state, kind, target, false)))
            };
            self.remove_due(dispatch, target, due);
        }
        let mut state = self.state.lock().unwrap();
        if !state.queue.is_empty() {
            state.batch = self.start_batch_timer(BATCH_EVERY_MS);
        }
    }
    fn start_batch_timer(self: &Arc<Self>, delay: u64) -> Option<u64> {
        let this = self.clone();
        let next = move |_: &mut Runtime, dispatch: &mut Dispatch, _: &Value| {
            this.next_batch(dispatch);
            Ok(())
        };
        self.runtime.clone().timer(&self.owner, delay, None, next).ok()
    }

    /// Combat starts, or you leave: nothing is watched, and nothing waits any more.
    fn pause(self: &Arc<Self>, dispatch: &mut Dispatch) {
        let hooks = {
            let state = &mut *self.state.lock().unwrap();
            self.stop_timers(state.interval.take());
            self.stop_batches(state);
            self.clear(state, &BOTH);
            std::mem::take(&mut state.hooks)
        };
        for hook in hooks {
            dispatch.unhook(hook);
        }
        self.stop_recording(dispatch, false);
    }
    fn resume(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        {
            let state = &mut *self.state.lock().unwrap();
            if self.fighting() || !state.hooks.is_empty() {
                return Ok(());
            }
            // Buffs were not watched in combat. Only who is nearby is still right.
            state.players.retain(|_, player| player.template.is_some());
            let loading = self.loading();
            for player in state.players.values_mut() {
                player.buffs.clear();
                (player.loading_until, player.waits_for_scene) = (0, loading);
            }
        }
        let hooks = self.watch_glows(dispatch)?;
        let this = self.clone();
        let interval = self.runtime.clone().timer(&self.owner, MAINTENANCE_MS, Some(MAINTENANCE_MS), move |_, dispatch, _| {
            this.maintain(dispatch);
            Ok(())
        })?;
        {
            let mut state = self.state.lock().unwrap();
            (state.hooks, state.interval) = (hooks, Some(interval));
        }
        self.apply_all(None, true);
        Ok(())
    }
    fn hook(
        self: &Arc<Self>,
        dispatch: &mut Dispatch,
        name: &str,
        version: Option<u32>,
        run: impl Fn(&Arc<Self>, &toolbox_plugin::api::Packet) + Send + Sync + 'static,
    ) -> Result<u64> {
        let version = match version {
            Some(version) => version,
            None => dispatch.latest_version(name)?,
        };
        // After every other mod, and only to look: every packet goes on as it is.
        let options = HookOptions {
            order: f64::INFINITY,
            filter: HookFilter { fake: None, incoming: Some(true), ..HookFilter::default() },
            once: false,
        };
        let this = self.clone();
        self.runtime.clone().hook_parsed_readonly(&self.owner, dispatch, name, version, options, move |_, packet, _, _| {
            run(&this, packet);
            None
        })
    }
    fn watch_glows(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<Vec<u64>> {
        let id = |packet: &toolbox_plugin::api::Packet, name: &str| number(packet.get(name));
        let mut hooks = Vec::new();
        for name in ["S_ABNORMALITY_BEGIN", "S_ABNORMALITY_REFRESH"] {
            hooks.push(self.hook(dispatch, name, None, move |this, packet| this.observe(id(packet, "target"), id(packet, "id") as u32))?);
        }
        hooks.push(self.hook(dispatch, "S_ABNORMALITY_END", None, move |this, packet| this.ended(id(packet, "target"), id(packet, "id") as u32))?);
        hooks.push(self.hook(dispatch, "S_SPAWN_ME", None, |this, _| this.spawn_scene(&mut this.state.lock().unwrap()))?);
        hooks.push(self.hook(dispatch, "S_PLAY_EFFECT", Some(1), move |this, packet| {
            let (target, effect) = (id(packet, "gameId"), id(packet, "id") as u32);
            let state = &mut *this.state.lock().unwrap();
            if target != this.me() && !state.players.contains_key(&target) {
                return;
            }
            for kind in BOTH {
                if state.visuals[kind].found.as_ref().is_some_and(|found| found.effect == effect) {
                    this.on_appearance(state, kind, target);
                }
            }
        })?);
        hooks.push(self.hook(dispatch, "S_USER_EXTERNAL_CHANGE", None, move |this, packet| this.spawn_known(id(packet, "gameId"), false))?);
        hooks.push(self.hook(dispatch, "S_SET_VISIBLE", None, move |this, packet| {
            if packet.get("visible") == Some(&FieldValue::Bool(true)) {
                this.spawn_known(id(packet, "entity"), true);
            }
        })?);
        hooks.push(self.hook(dispatch, "S_INSTANT_MOVE", None, move |this, packet| {
            let target = id(packet, "gameId");
            if target == this.me() {
                this.apply(&mut this.state.lock().unwrap(), target, None, false);
            }
        })?);
        Ok(hooks)
    }
    /// Who is nearby is followed in combat too, so that nobody who left is addressed later.
    fn watch_world(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<Vec<u64>> {
        let topo = self.hook(dispatch, "S_LOAD_TOPO", Some(3), |this, packet| {
            let me = this.me();
            let state = &mut *this.state.lock().unwrap();
            if state.hooks.is_empty() {
                return state.players.clear();
            }
            this.stop_batches(state);
            this.clear(state, &BOTH);
            state.players.retain(|target, _| *target == me);
            if packet.get("quick") == Some(&FieldValue::Bool(true)) {
                this.spawn_scene(state);
            }
        })?;
        let user = self.hook(dispatch, "S_SPAWN_USER", Some(16), |this, packet| {
            let target = number(packet.get("gameId"));
            if target == 0 || target == this.me() {
                return;
            }
            let state = &mut *this.state.lock().unwrap();
            state.players.entry(target).or_default().template = Some(number(packet.get("templateId")) as i64);
            if !state.hooks.is_empty() {
                this.spawn(state, target, true);
            }
        })?;
        let left = self.hook(dispatch, "S_DESPAWN_USER", None, |this, packet| {
            let target = number(packet.get("gameId"));
            let state = &mut *this.state.lock().unwrap();
            state.players.shift_remove(&target);
            for kind in BOTH {
                this.stop_timers(state.visuals[kind].cancel(target, None));
            }
        })?;
        Ok(vec![topo, user, left])
    }
    fn attach(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        self.detach(dispatch);
        let hooks = self.watch_world(dispatch)?;
        self.state.lock().unwrap().world_hooks = hooks;
        self.resume(dispatch)
    }
    fn detach(self: &Arc<Self>, dispatch: &mut Dispatch) {
        self.pause(dispatch);
        let hooks = {
            let mut state = self.state.lock().unwrap();
            state.players.clear();
            std::mem::take(&mut state.world_hooks)
        };
        for hook in hooks {
            dispatch.unhook(hook);
        }
    }

    /// The settings changed, here or on the settings page.
    fn follow_settings(self: &Arc<Self>) {
        let revision = self.settings.revision();
        let data = json!([self.setting("mode"), self.setting("stance")]);
        let old = std::mem::replace(&mut *self.seen.lock().unwrap(), (revision, data.clone())).1;
        self.seen_revision.store(revision, Ordering::Release);
        if old[0] != data[0] {
            self.renew(None);
        } else if old[1] != data[1] {
            self.renew(Some(STANCE));
        }
    }
    fn renew(self: &Arc<Self>, only: Option<usize>) {
        {
            let state = &mut *self.state.lock().unwrap();
            if only.is_none() {
                self.stop_batches(state);
            }
            self.clear(state, if only.is_none() { &BOTH } else { &[STANCE] });
        }
        self.apply_all(only, false);
    }

    /// Asks for the names of the glows.
    fn start_reading(&self) {
        let Some(asker) = &self.asker else { return };
        let mut state = self.state.lock().unwrap();
        let ids = gear_lines();
        let ask = |table| asker.rows(table, &ids, false);
        let lines = match (ask("Passivity/Passive"), ask("StrSheet_Passivity/String")) {
            (Ok(lines), Ok(texts)) => Some((Err(lines), Err(texts))),
            (Err(error), _) | (_, Err(error)) => {
                state.auras_error = Some(error);
                None
            }
        };
        let mut readings = Vec::new();
        match Reading::start(asker, true, STANCES.to_vec()) {
            Ok(reading) => readings.push(reading),
            Err(error) => state.visuals[STANCE].error = Some(error),
        }
        if lines.is_none() {
            self.read_gear(&mut state, &mut readings);
        }
        state.questions = Some(Questions { lines, readings });
        self.waiting.store(true, Ordering::Release);
    }
    fn read_gear(&self, state: &mut State, readings: &mut Vec<Reading>) {
        if let Some(error) = &state.auras_error {
            self.log(&format!("The aura lines of the gear can't be read: {error}"));
        }
        let Some(asker) = &self.asker else { return };
        match Reading::start(asker, false, state.auras.ids.keys().copied().collect()) {
            Ok(reading) => readings.push(reading),
            Err(error) => state.visuals[GEAR].error = Some(error),
        }
    }
    fn go_on_reading(self: &Arc<Self>) {
        let Some(asker) = &self.asker else { return };
        let mut ready = Vec::new();
        {
            let state = &mut *self.state.lock().unwrap();
            let Some(mut questions) = state.questions.take() else { return };
            if let Some((lines, texts)) = questions.lines.take() {
                let answer = |asked: Result<Vec<Value>, Ticket>| match asked {
                    Err(ticket) => match ticket.poll() {
                        Some(Ok(reply)) => Ok(Ok(nodes(reply))),
                        Some(Err(error)) => Err(error),
                        None => Ok(Err(ticket)),
                    },
                    done => Ok(done),
                };
                match (answer(lines), answer(texts)) {
                    (Ok(Ok(lines)), Ok(Ok(texts))) => {
                        state.auras.read(lines, texts);
                        self.read_gear(state, &mut questions.readings);
                    }
                    (Ok(lines), Ok(texts)) => questions.lines = Some((lines, texts)),
                    (Err(error), _) | (_, Err(error)) => {
                        state.auras_error = Some(error);
                        self.read_gear(state, &mut questions.readings);
                    }
                }
            }
            for reading in std::mem::take(&mut questions.readings) {
                let kind = if reading.stance { STANCE } else { GEAR };
                match reading.go_on(asker) {
                    Ok(ControlFlow::Continue(reading)) => questions.readings.push(reading),
                    Ok(ControlFlow::Break(found)) => {
                        state.visuals[kind].found = Some(found);
                        ready.push(kind);
                    }
                    Err(error) => state.visuals[kind].error = Some(error),
                }
            }
            if questions.lines.is_some() || !questions.readings.is_empty() {
                state.questions = Some(questions);
            }
        }
        for kind in ready {
            self.apply_all(Some(kind), true);
        }
    }
    fn poll(self: &Arc<Self>) {
        if self.seen_revision.load(Ordering::Acquire) != self.settings.revision() {
            self.follow_settings();
        }
        if self.waiting.load(Ordering::Acquire) {
            self.go_on_reading();
            self.go_on_recording();
            let state = self.state.lock().unwrap();
            let open = state.questions.is_some() || state.session.as_ref().is_some_and(Session::waits);
            self.waiting.store(open, Ordering::Release);
        }
    }

    pub fn status(&self, state: &State, kind: usize) -> String {
        if kind == STANCE && self.setting("stance") == "off" { "off".into() } else { state.visuals[kind].status() }
    }
    fn command(self: &Arc<Self>, dispatch: &mut Dispatch, args: &[String]) -> Result<()> {
        let arg = |at: usize| args.get(at).map(|arg| arg.to_lowercase()).unwrap_or_default();
        let (action, value) = (arg(0), arg(1));
        match action.as_str() {
            "debug" if self.fighting() => return self.say(dispatch, "The recording can start after combat."),
            "debug" => return self.start_recording(dispatch),
            "stop" => {
                self.stop_recording(dispatch, true);
                return Ok(());
            }
            "stance" => {
                if value != "on" && value != "off" {
                    return self.say(dispatch, "auras stance on|off");
                }
                self.settings.change("stance", json!(value), true)?;
                self.follow_settings();
                self.renew(Some(STANCE));
                self.record("stance", json!({"stance":value}));
                if value == "off" {
                    self.say(dispatch, "Change your stance to see the glow again.")?;
                }
            }
            "" | "status" => {}
            mode if MODES.iter().any(|(known, _)| *known == mode) => {
                self.settings.change("mode", json!(mode), true)?;
                self.follow_settings();
                self.renew(None);
                self.record("mode", json!({"mode":mode}));
            }
            _ => return self.say(dispatch, "auras all|self|others|off|status|debug|stop|ui, or auras stance on|off"),
        }
        let mode = self.mode();
        let means = MODES.iter().find(|(known, _)| *known == mode).map_or("", |(_, means)| means);
        let (stance, gear) = {
            let state = self.state.lock().unwrap();
            (self.status(&state, STANCE), self.status(&state, GEAR))
        };
        let pause = if self.fighting() { "Paused until combat ends. " } else { "" };
        self.say(dispatch, &format!("{pause}Glow: {means}. Defensive stance: {stance}. Hymn of Courage and War Drums: {gear}."))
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
    let model = services.model.clone().context("No More Auras requires native game state")?;
    model.initialize(dispatch, "me.abnormalities")?;
    model.initialize(dispatch, "inventory")?;
    let settings = services.settings.get(ID)?;
    let wake = services.client.as_ref().map(|client| client.queries.bind_waker(owner, services.wake.clone())).transpose()?;
    let this = Arc::new(Mod {
        state: Mutex::default(),
        model,
        game: services.game.clone(),
        chat,
        prefix: services.label(ID, "No More Auras"),
        owner: owner.clone(),
        clock,
        runtime: runtime.clone(),
        asker: services.client.as_ref().map(|client| Asker { broker: client.queries.clone(), client: client.client_id, owner: owner.clone() }),
        folder: root.join("modules").join(ID).join("logs"),
        seen: Mutex::new((settings.revision(), json!([settings.data_shared()["mode"], settings.data_shared()["stance"]]))),
        seen_revision: AtomicU64::new(settings.revision()),
        settings: settings.clone(),
        waiting: AtomicBool::new(false),
    });
    this.start_reading();

    let on = this.clone();
    runtime.on(owner, "game.enter_game", false, move |_, dispatch, _| on.attach(dispatch))?;
    let on = this.clone();
    runtime.on(owner, "game.leave_game", false, move |_, dispatch, _| {
        on.detach(dispatch);
        Ok(())
    })?;
    let on = this.clone();
    runtime.on(owner, "game.me.enter_combat", false, move |_, dispatch, _| {
        on.pause(dispatch);
        Ok(())
    })?;
    let on = this.clone();
    runtime.on(owner, "game.me.leave_combat", false, move |_, dispatch, _| {
        let playing = !on.state.lock().unwrap().world_hooks.is_empty();
        if playing { on.resume(dispatch) } else { Ok(()) }
    })?;
    let on = this.clone();
    runtime.register_command(owner, &["auras", "gearfx"], move |_, dispatch, args| {
        on.command(dispatch, args)?;
        Ok(json!(null))
    })?;
    if services.game.snapshot().state == Lifecycle::Ingame {
        this.attach(dispatch)?;
    }

    let mut port = Port::new(owner);
    let poll = this.clone();
    port.poll = Some(Arc::new(move |_| {
        poll.poll();
        Ok(())
    }));
    let end = this.clone();
    port.cleanup = Some(Arc::new(move || {
        let _keep = &wake;
        // The hooks and timers go with the mod.
        end.save_recording();
    }));
    port.settings = Some(settings);
    Ok((port, this))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
