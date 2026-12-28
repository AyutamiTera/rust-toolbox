//! The mod in a game: turns the casts, and answers to `sdw`.
use crate::{
    direction::{delta, needs_input, rotate, SKILLS},
    keys::{Held, Source, Windows},
    option, set_option, ID, OPTIONS,
};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use toolbox_plugin::{
    api::Packet,
    chat::Chat,
    game::{GameState, State as Lifecycle},
    game_model::Me,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    settings::{truthy, Settings},
    Dispatch, FieldValue, HookFilter, HookOptions, ParsedHookOutcome, SkillId,
};

const PARRY: u32 = 320100;
const CASTS: [(&str, u32); 2] = [("C_START_SKILL", 7), ("C_PRESS_SKILL", 4)];
/// How long `sdw keys` watches, and how often it looks.
const WATCH_MS: u64 = 7000;
const WATCH_EVERY_MS: u64 = 100;
/// How long after a cast its packets are written down.
const TRACE_MS: u64 = 4000;

/// The last cast that was turned, for the log.
struct Trace {
    skill: u32,
    at: u64,
    w: f64,
    lines: u32,
    warned: bool,
}
#[derive(Default)]
struct State {
    trace: Option<Trace>,
    /// One block keeps one direction, however often the key repeats, until it is let go.
    parry: Option<f64>,
    /// Only while the start of a block goes through the other mods. NGSP and Ping Remover may end
    /// the block and start it again in there.
    starting: Option<f64>,
    parry_action: Option<u64>,
    watch: Option<Watch>,
    /// Why the keys can't be read.
    trouble: Option<String>,
    reading: bool,
}
struct Watch {
    timer: u64,
    until: u64,
    shown: String,
}
impl State {
    fn clear_cast(&mut self) {
        (self.trace, self.parry, self.starting, self.parry_action) = (None, None, None, None);
    }
}

struct Mod {
    state: Mutex<State>,
    keys: Arc<dyn Source>,
    settings: Arc<Settings>,
    me: Arc<Me>,
    game: Arc<GameState>,
    chat: Arc<Chat>,
    prefix: String,
    owner: Owner,
    clock: Millis,
    /// The settings that were already acted on.
    seen: AtomicU64,
}

fn skill(packet: &Packet) -> Option<SkillId> {
    match packet.get("skill")? {
        FieldValue::SkillId(skill) | FieldValue::SkillId32(skill) => Some(*skill),
        _ => None,
    }
}
fn angle(packet: &Packet) -> Option<f64> {
    match packet.get("w")? {
        FieldValue::Angle(w) if w.is_finite() => Some(*w),
        _ => None,
    }
}
fn number(packet: &Packet, name: &str) -> u64 {
    packet.get(name).and_then(FieldValue::as_u64).unwrap_or(0)
}
fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}
/// The names of the held keys, like "W + D".
fn names(mask: u8) -> String {
    let held: Vec<_> = ["W", "A", "S", "D"].into_iter().enumerate().filter(|(at, _)| mask & (1 << at) != 0).map(|(_, key)| key).collect();
    if held.is_empty() { "none".into() } else { held.join(" + ") }
}

impl Mod {
    fn playing(&self) -> bool {
        self.game.snapshot().state == Lifecycle::Ingame
    }
    fn is_warrior(&self) -> bool {
        self.me.snapshot()["class"] == "warrior"
    }
    fn debugging(&self) -> bool {
        self.settings.data_shared()["debug"] == true
    }
    fn say(&self, dispatch: &mut Dispatch, text: &str) -> Result<()> {
        self.chat.message(dispatch, Some(&self.prefix), text)
    }
    fn log(&self, text: &str) {
        self.chat.log(&format!("[sdw] {text}"));
    }

    /// Reads the keys only for a Warrior in the game whose settings need them.
    fn start_input(&self, dispatch: &mut Dispatch) {
        self.stop_input();
        let data = self.settings.data_shared();
        if !truthy(&data["enabled"]) || !needs_input(&data["skills"]) || !self.playing() || !self.is_warrior() {
            return;
        }
        let trouble = self.keys.start(data["inputMode"] == "physical").err().map(|error| format!("{error:#}"));
        {
            let mut state = self.state.lock().unwrap();
            state.reading = trouble.is_none();
            state.trouble = trouble.clone();
        }
        if let Some(trouble) = trouble {
            self.log(&format!("The keys can't be read: {trouble}"));
            let _ = self.say(dispatch, &format!("W, A, S and D can't be read: {trouble}"));
        }
    }
    fn stop_input(&self) {
        self.keys.stop();
        let mut state = self.state.lock().unwrap();
        (state.reading, state.trouble) = (false, None);
    }
    fn stop_watch(&self, runtime: &mut Runtime) {
        let watch = self.state.lock().unwrap().watch.take();
        if let Some(watch) = watch {
            runtime.cancel_timer(watch.timer);
        }
    }
    fn reset(&self, runtime: &mut Runtime) {
        self.state.lock().unwrap().clear_cast();
        self.stop_input();
        self.stop_watch(runtime);
    }
    /// The keys, if they are known right now.
    fn held(&self) -> Held {
        if self.state.lock().unwrap().reading { self.keys.held() } else { Held::default() }
    }

    /// Turns a cast. Returns whether it changed.
    fn cast(&self, dispatch: &mut Dispatch, name: &str, packet: &mut Packet) -> bool {
        let (Some(id), Some(w)) = (skill(packet), angle(packet)) else { return false };
        let press = matches!(packet.get("press"), Some(FieldValue::Bool(true)));
        let data = self.settings.data_shared();
        if !truthy(&data["enabled"]) || id.npc || id.kind != 1 {
            return false;
        }
        let game = self.game.snapshot();
        if game.state != Lifecycle::Ingame || game.loading {
            return false;
        }
        let me = self.me.snapshot();
        if me["class"] != "warrior" || !truthy(&me["alive"]) {
            return false;
        }
        let Some((_, key, title, _)) = SKILLS.into_iter().find(|(skill, _, _, start)| *skill == id.id && *start == name) else {
            // Another skill ends the block before it.
            if name != "C_PRESS_SKILL" || press {
                self.state.lock().unwrap().clear_cast();
            }
            return false;
        };
        let parry = key == "parry";
        {
            let mut state = self.state.lock().unwrap();
            if parry {
                if let Some(kept) = state.parry {
                    packet.insert("w".into(), FieldValue::Angle(kept));
                    if press {
                        state.starting = Some(kept);
                    } else {
                        state.parry = None;
                    }
                    return true;
                }
                if !press {
                    return false;
                }
            }
            state.clear_cast();
        }
        let held = self.held();
        let mask = if data["inputMode"] == "physical" { held.physical } else { held.remote };
        let options = &data["skills"][key];
        let turn = delta(key, options, held.focused.then_some(mask)).filter(|turn| *turn != 0.);
        let debug = data["debug"] == true;
        let Some(turn) = turn else {
            if parry && options["wasd"] == true && held.focused {
                let mut state = self.state.lock().unwrap();
                (state.parry, state.starting) = (Some(w), Some(w));
            }
            if debug {
                self.log(&format!("{title} not turned: {}", self.keys_text(held)));
            }
            return false;
        };
        let turned = rotate(w, turn);
        packet.insert("w".into(), FieldValue::Angle(turned));
        {
            let mut state = self.state.lock().unwrap();
            if parry {
                (state.parry, state.starting) = (Some(turned), Some(turned));
            }
            state.trace = Some(Trace { skill: id.id, at: (self.clock)(), w: turned, lines: 0, warned: false });
        }
        if debug {
            let text = format!("{title}: {:.2} -> {:.2} degrees, keys: {}", w.to_degrees(), turned.to_degrees(), names(mask));
            self.log(&format!("{} {name} {text}", id.id));
            let _ = self.say(dispatch, &text);
        }
        true
    }

    /// Writes down what happens to the last turned cast.
    fn observe(&self, dispatch: &mut Dispatch, label: &str, packet: &Packet, fake: bool) {
        if !self.debugging() {
            return;
        }
        let (Some(id), Some(w)) = (skill(packet), angle(packet)) else { return };
        if packet.contains_key("gameId") && !self.me.is(number(packet, "gameId")) {
            return;
        }
        let now = (self.clock)();
        let differs = {
            let mut state = self.state.lock().unwrap();
            let Some(trace) = state.trace.as_mut().filter(|trace| trace.skill == id.id && now.saturating_sub(trace.at) <= TRACE_MS) else { return };
            trace.lines += 1;
            if trace.lines > 12 {
                return;
            }
            let apart = (w - trace.w).sin().atan2((w - trace.w).cos()).abs();
            let differs = label == "C_LOCATION" && apart > 0.1 && !trace.warned;
            trace.warned |= differs;
            differs
        };
        let place = match packet.get("loc") {
            Some(FieldValue::Vec3(at) | FieldValue::Vec3fa(at)) => format!(" xyz={:.1},{:.1},{:.1}", at.x, at.y, at.z),
            _ => String::new(),
        };
        self.log(&format!("{label} {} {} w={:.2}{place}", id.id, if fake { "local" } else { "real" }, w.to_degrees()));
        if differs {
            let title = SKILLS.iter().find(|(skill, ..)| *skill == id.id).map_or("Skill", |(_, _, title, _)| title);
            let _ = self.say(dispatch, &format!("{title} went another way in the game. Type \"sdw off\" and send the [sdw] lines of the log."));
        }
    }

    fn keys_text(&self, held: Held) -> String {
        format!(
            "keys: {}; on the keyboard itself: {}; TERA in front: {}",
            names(held.remote),
            names(held.physical),
            if held.focused { "yes" } else { "no" }
        )
    }
    fn source_text(&self) -> &'static str {
        if self.settings.data_shared()["inputMode"] == "physical" { "physical" } else { "remote" }
    }
    fn watch_keys(self: &Arc<Self>, runtime: &mut Runtime, dispatch: &mut Dispatch) -> Result<()> {
        self.stop_watch(runtime);
        // The test shows both ways to read the keys.
        if self.state.lock().unwrap().reading {
            self.keys.start(true)?;
        }
        self.say(dispatch, "Key test: close the chat, click on the game, hold S for 2 seconds, then let go. Watching for 7 seconds.")?;
        let this = self.clone();
        let timer = runtime.timer(&self.owner, WATCH_EVERY_MS, Some(WATCH_EVERY_MS), move |runtime, dispatch, _| this.watch(runtime, dispatch))?;
        self.state.lock().unwrap().watch = Some(Watch { timer, until: (self.clock)() + WATCH_MS, shown: String::new() });
        Ok(())
    }
    fn watch(&self, runtime: &mut Runtime, dispatch: &mut Dispatch) -> Result<()> {
        let text = format!("{}; using: {}", self.keys_text(self.held()), self.source_text());
        let (over, new) = {
            let mut state = self.state.lock().unwrap();
            let Some(watch) = &mut state.watch else { return Ok(()) };
            let new = watch.shown != text;
            watch.shown.clone_from(&text);
            ((self.clock)() >= watch.until, new)
        };
        if over {
            self.stop_watch(runtime);
            self.start_input(dispatch);
            return self.say(dispatch, "Key test finished.");
        }
        if new {
            self.log(&text);
            self.say(dispatch, &text)?;
        }
        Ok(())
    }

    fn skill_text(&self, skill: &str) -> String {
        let data = self.settings.data_shared();
        let options: Vec<_> = OPTIONS
            .iter()
            .filter_map(|key| key.strip_prefix(skill)?.strip_prefix('.').map(|name| format!("{name} {}", on_off(option(&data, key) == Some(&json!(true))))))
            .collect();
        let title = SKILLS.iter().find(|(_, key, ..)| *key == skill).map_or(skill, |(_, _, title, _)| title);
        format!("{title}: {}", options.join(", "))
    }
    fn change(&self, dispatch: &mut Dispatch, change: impl FnOnce(&mut Value) -> Result<()>) -> Result<()> {
        self.settings.mutate(true, change)?;
        self.follow_settings(dispatch);
        Ok(())
    }
    /// The settings changed, here or on the settings page.
    fn follow_settings(&self, dispatch: &mut Dispatch) {
        self.seen.store(self.settings.revision(), Ordering::Release);
        self.state.lock().unwrap().clear_cast();
        self.start_input(dispatch);
    }
    fn command(self: &Arc<Self>, runtime: &mut Runtime, dispatch: &mut Dispatch, args: &[String]) -> Result<()> {
        let arg = |at: usize| args.get(at).map(|arg| arg.to_lowercase()).unwrap_or_default();
        let (action, value, state) = (arg(0), arg(1), arg(2));
        let skill = SKILLS.iter().find(|(id, key, ..)| *key == action || id.to_string() == action);
        if let Some((_, skill, ..)) = skill {
            if !value.is_empty() && value != "status" {
                let key = format!("{skill}.{value}");
                if !OPTIONS.contains(&key.as_str()) || !matches!(state.as_str(), "on" | "off") {
                    let known: Vec<_> = OPTIONS.iter().filter_map(|key| key.strip_prefix(skill)?.strip_prefix('.')).collect();
                    return self.say(dispatch, &format!("sdw {skill} {} on|off", known.join("|")));
                }
                self.change(dispatch, |data| set_option(data, &key, state == "on"))?;
            }
            return self.say(dispatch, &self.skill_text(skill));
        }
        match action.as_str() {
            "on" | "off" => {
                self.change(dispatch, |data| {
                    data["enabled"] = json!(action == "on");
                    Ok(())
                })?;
                if action == "off" {
                    self.stop_watch(runtime);
                }
            }
            // From when there was only Leaping Strike.
            "wasd" | "back" => self.change(dispatch, |data| {
                data["skills"]["leap"] = json!({"wasd":action == "wasd","default_back":action == "back"});
                Ok(())
            })?,
            "debug" => {
                if !matches!(value.as_str(), "" | "on" | "off") {
                    return self.say(dispatch, "sdw debug on|off");
                }
                let on = if value.is_empty() { !self.debugging() } else { value == "on" };
                self.settings.change("debug", json!(on), true)?;
                self.state.lock().unwrap().trace = None;
            }
            "input" => {
                if !matches!(value.as_str(), "" | "remote" | "physical") {
                    return self.say(dispatch, "sdw input remote|physical");
                }
                self.change(dispatch, |data| {
                    if !value.is_empty() {
                        data["inputMode"] = json!(value);
                    }
                    Ok(())
                })?;
            }
            "keys" => return self.watch_keys(runtime, dispatch),
            "" | "status" => {}
            _ => {
                return self.say(
                    dispatch,
                    "sdw leap wasd|default_back on|off; sdw parry wasd on|off; sdw roll default_back on|off; sdw on|off|status|keys|input|debug|ui",
                )
            }
        }
        let data = self.settings.data_shared();
        let input = {
            let state = self.state.lock().unwrap();
            state.trouble.clone().unwrap_or_else(|| if state.reading { "ready" } else { "not needed now" }.into())
        };
        let held = self.held();
        self.say(
            dispatch,
            &format!(
                "{}; debug {}; input {} ({input}); {}",
                if truthy(&data["enabled"]) { "On" } else { "Off" },
                on_off(data["debug"] == true),
                self.source_text(),
                self.keys_text(held)
            ),
        )?;
        for (_, skill, ..) in SKILLS {
            self.say(dispatch, &self.skill_text(skill))?;
        }
        Ok(())
    }
}

pub fn install(
    _root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    clock: Millis,
    services: &Services,
) -> Result<Port> {
    let keys = Arc::new(Windows {
        factory: toolbox_input::factory(&services.wake),
        wake: services.wake.clone(),
        pid: services.client.as_ref().map_or(0, |client| client.game_pid),
        session: Mutex::new(None),
    });
    install_with(keys, runtime, owner, dispatch, chat, clock, services)
}
fn install_with(
    keys: Arc<dyn Source>,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    clock: Millis,
    services: &Services,
) -> Result<Port> {
    let model = services.model.clone().context("Skill Direction Warrior requires native game state")?;
    let settings = services.settings.get(ID)?;
    let this = Arc::new(Mod {
        state: Mutex::default(),
        keys,
        me: model.me.clone(),
        game: services.game.clone(),
        chat,
        prefix: services.label(ID, "Skill Direction Warrior"),
        owner: owner.clone(),
        clock,
        seen: AtomicU64::new(settings.revision()),
        settings: settings.clone(),
    });

    let any = |order: f64, fake: Option<bool>| HookOptions {
        order,
        filter: HookFilter { fake, silenced: None, ..HookFilter::default() },
        once: false,
    };
    for (name, version) in CASTS {
        // Before NGSP and Ping Remover. What they send themselves isn't turned a second time.
        let options = HookOptions { order: -100., ..HookOptions::default() };
        let cast = this.clone();
        runtime.hook_parsed(owner, dispatch, name, version, options, move |dispatch, packet, _, _| {
            if cast.cast(dispatch, name, packet) { ParsedHookOutcome::Modified } else { ParsedHookOutcome::Pass }
        })?;
        let retry = this.clone();
        runtime.hook_lazy_readonly(owner, dispatch, name, version, any(-99., Some(true)), move |dispatch, view, fake, _| {
            if retry.debugging() {
                if let Ok(packet) = view.parsed(dispatch).cloned() {
                    retry.observe(dispatch, "RETRY", &packet, fake);
                }
            }
            None
        })?;
    }
    // After every mod had the block.
    let started = this.clone();
    runtime.hook_event(owner, dispatch, "C_PRESS_SKILL", any(f64::INFINITY, Some(false)), move |_, _| {
        started.state.lock().unwrap().starting = None;
        None
    })?;

    for (name, version, label) in [("S_ACTION_STAGE", 9, "STAGE"), ("S_ACTION_END", 5, "END"), ("C_NOTIFY_LOCATION_IN_ACTION", 4, "C_LOCATION")] {
        let seen = this.clone();
        runtime.hook_lazy_readonly(owner, dispatch, name, version, any(-99., None), move |dispatch, view, fake, _| {
            let blocking = fake && label != "C_LOCATION" && {
                let state = seen.state.lock().unwrap();
                state.parry.is_some() || state.starting.is_some()
            };
            let debug = seen.debugging();
            if !blocking && !debug {
                return None;
            }
            let packet = view.parsed(dispatch).ok()?.clone();
            if debug {
                seen.observe(dispatch, label, &packet, fake);
            }
            // Where a mod shows skills before the server does, its own packets say what the player sees.
            if blocking && skill(&packet)?.id == PARRY && seen.me.is(number(&packet, "gameId")) {
                let mut state = seen.state.lock().unwrap();
                let action = number(&packet, "id");
                if label == "STAGE" {
                    if state.starting.is_some() {
                        state.parry = angle(&packet);
                        state.parry_action = Some(action);
                    }
                } else if state.parry_action.is_none_or(|started| started == action) {
                    (state.parry, state.parry_action) = (None, None);
                }
            }
            None
        })?;
    }
    let refused = this.clone();
    runtime.hook_parsed_readonly(owner, dispatch, "S_CANNOT_START_SKILL", 4, any(-99., None), move |_, packet, _, _| {
        let id = skill(packet)?.id;
        let (now, debug) = ((refused.clock)(), refused.debugging());
        let traced = {
            let mut state = refused.state.lock().unwrap();
            if id == PARRY && state.parry_action.is_none() {
                state.parry = None;
            }
            debug && state.trace.as_ref().is_some_and(|trace| trace.skill == id && now.saturating_sub(trace.at) < TRACE_MS)
        };
        if traced {
            refused.log(&format!("CANNOT_START {id}"));
        }
        None
    })?;
    let moved = this.clone();
    runtime.hook_event(owner, dispatch, "S_LOAD_TOPO", HookOptions::default(), move |_, _| {
        moved.state.lock().unwrap().clear_cast();
        None
    })?;
    let died = this.clone();
    runtime.hook_parsed_readonly(owner, dispatch, "S_CREATURE_LIFE", 3, HookOptions::default(), move |_, packet, _, _| {
        if packet.get("alive") == Some(&FieldValue::Bool(false)) && died.me.is(number(packet, "gameId")) {
            died.state.lock().unwrap().clear_cast();
        }
        None
    })?;

    let entered = this.clone();
    runtime.on(owner, "game.enter_game", false, move |_, dispatch, _| {
        entered.start_input(dispatch);
        Ok(())
    })?;
    let left = this.clone();
    runtime.on(owner, "game.leave_game", false, move |runtime, _, _| {
        left.reset(runtime);
        Ok(())
    })?;
    let other = this.clone();
    runtime.on(owner, "game.me.change_template", false, move |_, dispatch, _| {
        other.follow_settings(dispatch);
        Ok(())
    })?;
    let asked = this.clone();
    runtime.register_command(owner, &["sdw", "leap"], move |runtime, dispatch, args| {
        asked.command(runtime, dispatch, args)?;
        Ok(Value::Null)
    })?;
    this.start_input(dispatch);

    let (stopped, stopping) = (this.clone(), runtime.clone());
    Ok(Port {
        settings: Some(settings),
        cleanup: Some(Arc::new(move || stopped.reset(&mut stopping.clone()))),
        poll: Some(Arc::new(move |dispatch| {
            let now = this.settings.revision();
            if this.seen.load(Ordering::Acquire) != now {
                this.follow_settings(dispatch);
            }
            Ok(())
        })),
        ..Port::new(owner)
    })
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
