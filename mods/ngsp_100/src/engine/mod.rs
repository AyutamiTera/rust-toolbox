//! NGSP's patch-100 prediction for the local player's skills.
mod brawler;
mod data;
mod diagnostics;
mod items;
mod log;
mod npc;
mod play;
mod record;
#[cfg(test)]
mod tests;
mod timing;
mod warrior;

use anyhow::{ensure, Context, Result};
use data::{Rules, SkillBook};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex},
};
use toolbox_plugin::{
    chat::Chat,
    game::GameState,
    game_model::{Model, Packet},
    library_state::Library,
    ping::Ping,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    settings::{truthy, Settings},
    CowHookOutcome, Dispatch, FastHashMap as HashMap, FastHashSet as HashSet, FieldValue as F,
    HookFilter, HookOptions, ParsedHookOutcome as P, SkillId, Vec3,
};

const STAGE: (&str, u32) = ("S_ACTION_STAGE", 9);
const END: (&str, u32) = ("S_ACTION_END", 5);
const FIRST_LOCAL_ID: u32 = 0x8000_0000;

#[derive(Default)]
struct Session {
    template: Option<u32>,
    book: Option<SkillBook>,
    passives: HashSet<u32>,
    disabled_categories: HashSet<u32>,
    polishing: HashSet<u32>,
    polishing_levels: HashMap<u32, u32>,
    cooldowns: HashMap<u32, u64>,
    zone_ok: bool,
    zone: Option<u32>,
    notice_timers: Vec<u64>,
    npc: npc::Timings,
    next_id: u32,
    last_heading: Option<f64>,
    play: play::Play,
}

struct Ngsp {
    rules: Rules,
    game: Arc<GameState>,
    library: Arc<Library>,
    model: Arc<Model>,
    ping: Arc<Ping>,
    settings: Arc<Settings>,
    log: log::Log,
    counts: Mutex<warrior::Counts>,
    items: items::Items,
    diagnostics: diagnostics::Diagnostics,
    /// The skill that Macro Maker is sending right now, as [`replayed`] writes it.
    replay: Arc<AtomicU64>,
    session: Mutex<Session>,
    owner: Owner,
    runtime: Runtime,
    clock: Millis,
}

/// Macro Maker tells which skill it is sending by a number that both mods know, so that NGSP plays
/// it like one of the player's own. The same in Macro Maker.
fn replayed(name: &str, skill: u32) -> u64 {
    let kind = match name {
        "C_START_SKILL" => 1,
        "C_PRESS_SKILL" => 2,
        _ => 3,
    };
    kind << 32 | u64::from(skill)
}

fn integer(packet: &Packet, key: &str) -> Option<u64> {
    packet.get(key)?.as_u64()
}

fn skill(packet: &Packet) -> Option<SkillId> {
    match packet.get("skill")? {
        F::SkillId(skill) | F::SkillId32(skill) => Some(*skill),
        _ => None,
    }
}

/// The attack speed each class started with, Warrior to Mystic. The server raised some
/// of them since, but still plays skills relative to these, so the raise adds speed.
const CLASS_SPEED: [f64; 8] = [120.0, 100.0, 110.0, 90.0, 110.0, 120.0, 105.0, 105.0];

fn options(order: f64, incoming: bool) -> HookOptions {
    HookOptions {
        order,
        filter: HookFilter {
            incoming: Some(incoming),
            ..HookFilter::default()
        },
        ..HookOptions::default()
    }
}

impl Ngsp {
    fn flag(&self, key: &str) -> bool {
        self.settings.data_shared()[key].as_bool().unwrap_or(true)
    }

    fn active(&self) -> bool {
        let zone_ok = self.session.lock().unwrap().zone_ok;
        self.active_in(zone_ok)
    }

    fn active_in(&self, zone_ok: bool) -> bool {
        if !self.flag("enabled") || !zone_ok {
            return false;
        }
        self.game.is_ingame_ready() && !self.game.is_tba()
    }

    fn latency(&self) -> f64 {
        let (ping, _) = self.ping.values();
        if ping.is_finite() {
            ping.max(0.0)
        } else {
            0.0
        }
    }

    fn timeout(&self) -> u64 {
        let config = self.settings.data_shared();
        let base = config["serverTimeout"]
            .as_u64()
            .unwrap_or(150)
            .clamp(50, 2000);
        let (_, jitter) = self.ping.values();
        // The time in which the press is sent again counts too.
        (base as f64 + 50.0 + self.latency() + 2.0 * self.slowest() + jitter.max(0.0)).clamp(50.0, 3000.0) as u64
    }

    /// The ping of a slow answer: nine of ten are faster.
    fn slowest(&self) -> f64 {
        let mut samples = self.ping.samples();
        samples.retain(|sample| sample.is_finite() && *sample > 0.0);
        samples.sort_unstable_by(f64::total_cmp);
        samples.get(samples.len() * 9 / 10).copied().unwrap_or_else(|| self.latency())
    }

    fn reset(self: &Arc<Self>, dispatch: &mut Dispatch, full: bool, zone_ok: bool) -> Result<()> {
        self.show(dispatch, |session, out| {
            self.stop(session, out, 37);
            if full {
                for timer in session.notice_timers.drain(..) {
                    self.runtime.clone().cancel_timer(timer);
                }
                *session = Session::default();
            }
            session.zone_ok = zone_ok;
            session.npc.leave_zone();
        })
    }

    fn start_notices(self: &Arc<Self>, chat: &Arc<Chat>) -> Result<()> {
        let job = self.library.job();
        for group in [job.to_string().as_str(), "*"] {
            let Some(notices) = self.rules.notices.get(group) else {
                continue;
            };
            for (index, rule) in notices.iter().enumerate() {
                if rule.exclude_jobs.contains(&job) {
                    continue;
                }
                let weak = Arc::downgrade(self);
                let chat = chat.clone();
                let group = group.to_owned();
                let timer = self.runtime.clone().timer(
                    &self.owner,
                    rule.check_interval,
                    Some(rule.check_interval),
                    move |_, dispatch, _| {
                        let Some(ngsp) = weak.upgrade() else {
                            return Ok(());
                        };
                        ngsp.maybe_notify(dispatch, &*chat, &ngsp.rules.notices[&group][index])
                    },
                )?;
                self.session.lock().unwrap().notice_timers.push(timer);
            }
        }
        Ok(())
    }

    fn maybe_notify(
        &self,
        dispatch: &mut Dispatch,
        chat: &Chat,
        rule: &data::Notice,
    ) -> Result<()> {
        if self.settings.data_shared()["notifications"] != true
            || !self.library.in_combat()
            || !self.active()
            || self.library.player_number("level") < rule.min_level as f64
        {
            return Ok(());
        }
        let zone = self.session.lock().unwrap().zone;
        if zone.is_some_and(|id| self.rules.in_dungeon(id) || self.model.me.in_dungeon())
            && !rule
                .abnormies
                .iter()
                .any(|id| self.model.me.abnormality(*id).is_some_and(|(_, ms)| ms > 0))
        {
            chat.message(dispatch, Some("NGSP"), &rule.message)?;
        }
        Ok(())
    }

    fn npc_timing(&self, packet: &mut Packet, name: &str) -> P {
        if !skill(packet).is_some_and(|skill| skill.npc)
            || !self.active()
            || !self.flag("advancedNpcsAttacks")
        {
            return P::Pass;
        }
        let now = (self.clock)();
        let mut session = self.session.lock().unwrap();
        if name == END.0 {
            session.npc.end(packet, now);
            return P::Pass;
        }
        let min = self.latency();
        let average = npc::median(
            self.ping
                .samples()
                .into_iter()
                .filter(|sample| sample.is_finite() && *sample >= min)
                .collect(),
        );
        session
            .npc
            .stage(packet, now, average.map(|average| (min, average)))
    }

}

pub(crate) fn install(
    root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    clock: Millis,
    services: &Services,
) -> Result<Port> {
    ensure!(
        dispatch.major_patch_version() == 100,
        "NGSP requires patch 100"
    );
    let model = services
        .model
        .clone()
        .context("NGSP requires native game state")?;
    let library = (services.library)().context("NGSP requires Library")?;
    let ping = (services.ping)().context("NGSP requires Ping")?;
    let settings = services.settings.get("ngsp_100")?;
    let client = services.client.as_ref().map_or(0, |client| client.client_id);
    let replay = services.settings.number(&format!("macro-replay:{client}"));
    for feature in ["me.abnormalities", "inventory", "party", "glyphs", "talents"] {
        model.initialize(dispatch, feature)?;
    }
    let ngsp = Arc::new(Ngsp {
        rules: Rules::load()?,
        session: Mutex::new(Session::default()),
        game: services.game.clone(),
        model,
        library,
        ping,
        settings,
        replay,
        log: log::Log::new(root.join("modules/ngsp_100/logs")),
        counts: Mutex::default(),
        items: items::Items::default(),
        diagnostics: diagnostics::Diagnostics::new(root.join("modules/ngsp_100/logs/warrior-diagnostics")),
        owner: owner.clone(),
        runtime: runtime.clone(),
        clock,
    });
    ngsp.install_hooks(runtime, dispatch, chat)?;
    let saved = ngsp.clone();
    let restored = ngsp;
    Ok(Port {
        owner: owner.clone(),
        settings: None,
        save: false,
        cleanup: None,
        poll: None,
        save_state: Some(Arc::new(move || {
            let s = saved.session.lock().unwrap();
            let cooldowns: serde_json::Map<String, Value> = s
                .cooldowns
                .iter()
                .map(|(k, v)| (k.to_string(), json!(v)))
                .collect();
            json!({
                "template": s.template,
                "passives": s.passives.iter().copied().collect::<Vec<_>>(),
                "disabled_categories": s.disabled_categories.iter().copied().collect::<Vec<_>>(),
                "polishing": s.polishing.iter().copied().collect::<Vec<_>>(),
                "zone_ok": s.zone_ok,
                "zone": s.zone,
                "cooldowns": cooldowns,
            })
        })),
        restore_state: Some(Arc::new(move |value| {
            let mut s = restored.session.lock().unwrap();
            s.template = value["template"].as_u64().map(|v| v as u32);
            if let Some(tpl) = s.template {
                s.book = restored.rules.for_template(tpl).ok().flatten();
            }
            if let Some(arr) = value["passives"].as_array() {
                s.passives = arr.iter().filter_map(|v| v.as_u64().map(|n| n as u32)).collect();
            }
            if let Some(arr) = value["disabled_categories"].as_array() {
                s.disabled_categories = arr.iter().filter_map(|v| v.as_u64().map(|n| n as u32)).collect();
            }
            if let Some(arr) = value["polishing"].as_array() {
                s.polishing = arr.iter().filter_map(|v| v.as_u64().map(|n| n as u32)).collect();
            }
            s.zone_ok = value["zone_ok"].as_bool().unwrap_or(false);
            s.zone = value["zone"].as_u64().map(|v| v as u32);
            if let Some(map) = value["cooldowns"].as_object() {
                s.cooldowns = map
                    .iter()
                    .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v.as_u64()?)))
                    .collect();
            }
        })),
    })
}

impl Ngsp {
    fn reported(&self, name: &str, result: Result<()>) {
        if let Err(error) = result {
            self.runtime.record_error(format!("NGSP {name}: {error:#}"));
        }
    }

    fn handle(&self, dispatch: &mut Dispatch, name: &str, work: impl FnOnce(&mut Session, &mut play::Out) -> P) -> P {
        self.show(dispatch, work).unwrap_or_else(|error| {
            self.runtime.record_error(format!("NGSP {name}: {error:#}"));
            P::Pass
        })
    }

    fn install_hooks(
        self: &Arc<Self>,
        runtime: &mut Runtime,
        dispatch: &mut Dispatch,
        chat: Arc<Chat>,
    ) -> Result<()> {
        let owner = &self.owner;
        for (name, version) in [
            ("C_START_SKILL", 7),
            ("C_START_TARGETED_SKILL", 7),
            ("C_START_COMBO_INSTANT_SKILL", 6),
            ("C_START_INSTANCE_SKILL", 7),
            ("C_START_INSTANCE_SKILL_EX", 5),
            ("C_PRESS_SKILL", 4),
        ] {
            let ngsp = self.clone();
            let mut options = options(999_999.0, false);
            if matches!(name, "C_START_SKILL" | "C_PRESS_SKILL") {
                options.filter.fake = None;
            }
            runtime.hook_parsed(
                owner,
                dispatch,
                name,
                version,
                options,
                move |dispatch, packet, fake, _| {
                    let replay = |skill: SkillId| ngsp.replay.load(Ordering::Acquire) == replayed(name, skill.id);
                    if fake && !skill(packet).is_some_and(replay) {
                        return P::Pass;
                    }
                    ngsp.handle(dispatch, name, |session, out| ngsp.press(session, out, name, version, packet, fake))
                },
            )?;
        }
        for (name, version) in [STAGE, END] {
            let ngsp = self.clone();
            runtime.hook_lazy_cow(
                owner,
                dispatch,
                name,
                version,
                options(999_999.0, true),
                move |dispatch, view, _, _| {
                    if let Some(hdr) = view.flat_header() {
                        if let Some(id) = hdr.u64("gameId") {
                            if !ngsp.library.is_me(id) {
                                if !hdr.skill("skill").is_some_and(|s| s.npc)
                                    || !ngsp.active()
                                    || !ngsp.flag("advancedNpcsAttacks")
                                {
                                    return CowHookOutcome::Pass;
                                }
                            }
                        }
                    }
                    let Ok(packet) = view.parsed(dispatch) else {
                        return CowHookOutcome::Pass;
                    };
                    if !integer(packet, "gameId").is_some_and(|id| ngsp.library.is_me(id)) {
                        if !skill(packet).is_some_and(|s| s.npc)
                            || !ngsp.active()
                            || !ngsp.flag("advancedNpcsAttacks")
                        {
                            return CowHookOutcome::Pass;
                        }
                        if name == END.0 {
                            let now = (ngsp.clock)();
                            ngsp.session.lock().unwrap().npc.end(packet, now);
                            return CowHookOutcome::Pass;
                        }
                        let mut owned = packet.clone();
                        return match ngsp.npc_timing(&mut owned, name) {
                            P::Modified => CowHookOutcome::Modified(owned),
                            P::Silenced => CowHookOutcome::Silenced,
                            P::Pass => CowHookOutcome::Pass,
                        };
                    }
                    match ngsp.handle(dispatch, name, |session, out| {
                        if name == END.0 {
                            ngsp.server_end(session, out, packet)
                        } else {
                            ngsp.server_stage(session, out, packet)
                        }
                    }) {
                        P::Silenced => CowHookOutcome::Silenced,
                        _ => CowHookOutcome::Pass,
                    }
                },
            )?;
        }
        for (name, version, incoming) in [
            ("S_CANNOT_START_SKILL", 4, true),
            ("S_CONNECT_SKILL_ARROW", 3, true),
            ("S_INSTANCE_ARROW", 4, true),
            ("S_CAN_LOCKON_TARGET", 3, true),
            ("S_INSTANT_MOVE", 3, true),
            ("S_INSTANT_DASH", 3, true),
            ("S_CREATURE_LIFE", 3, true),
            ("S_CREST_MESSAGE", 2, true),
            ("S_EACH_SKILL_RESULT", 14, true),
            ("S_ABNORMALITY_BEGIN", 4, true),
            ("S_ABNORMALITY_REFRESH", 2, true),
            ("S_ABNORMALITY_END", 1, true),
            ("C_PLAYER_LOCATION", 5, false),
            ("C_NOTIFY_LOCATION_IN_ACTION", 4, false),
            ("C_NOTIFY_LOCATION_IN_DASH", 4, false),
            ("C_CANCEL_SKILL", 3, false),
            ("C_CAN_LOCKON_TARGET", 3, false),
        ] {
            let ngsp = self.clone();
            runtime.hook_lazy_cow(
                owner,
                dispatch,
                name,
                version,
                options(999_999.0, incoming),
                move |dispatch, view, _, _| {
                    if let Some(hdr) = view.flat_header() {
                        match name {
                            "S_INSTANT_MOVE" | "S_INSTANT_DASH" | "S_CREATURE_LIFE" | "S_INSTANCE_ARROW" => {
                                if !hdr.u64("gameId").is_some_and(|id| ngsp.library.is_me(id)) {
                                    return CowHookOutcome::Pass;
                                }
                                if name == "S_CREATURE_LIFE" {
                                    if hdr.bool("alive") == Some(false) {
                                        let _ = ngsp.handle(dispatch, name, |session, out| {
                                            ngsp.stop(session, out, 23);
                                            P::Pass
                                        });
                                    }
                                    return CowHookOutcome::Pass;
                                }
                            }
                            "S_EACH_SKILL_RESULT" => {
                                if !hdr.u64("target").is_some_and(|id| ngsp.library.is_me(id)) {
                                    return CowHookOutcome::Pass;
                                }
                            }
                            "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_REFRESH" | "S_ABNORMALITY_END" => {
                                if !hdr.u64("target").is_some_and(|id| ngsp.library.is_me(id)) {
                                    return CowHookOutcome::Pass;
                                }
                                if let Some(id) = hdr.u32("id") {
                                    return match ngsp.handle(dispatch, name, |session, _| {
                                        session.play.buff(id, name == "S_ABNORMALITY_END", (ngsp.clock)(), ngsp.timeout())
                                    }) {
                                        P::Silenced => CowHookOutcome::Silenced,
                                        _ => CowHookOutcome::Pass,
                                    };
                                }
                            }
                            "S_CREST_MESSAGE" => {
                                if let Some(kind) = hdr.u32("type") {
                                    if kind != 6 {
                                        return CowHookOutcome::Pass;
                                    }
                                    if let Some(skill) = hdr.u32("skill").or_else(|| hdr.skill("skill").map(|s| s.id)) {
                                        let _ = ngsp.handle(dispatch, name, |session, _| {
                                            ngsp.cooldown_reset(session, skill);
                                            P::Pass
                                        });
                                        return CowHookOutcome::Pass;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let Ok(packet) = view.parsed(dispatch) else {
                        return CowHookOutcome::Pass;
                    };
                    let me = |key: &str| integer(packet, key).is_some_and(|id| ngsp.library.is_me(id));
                    let mine = match name {
                        "S_INSTANT_MOVE" | "S_INSTANT_DASH" | "S_CREATURE_LIFE" | "S_INSTANCE_ARROW" => me("gameId"),
                        "S_EACH_SKILL_RESULT" | "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_REFRESH" | "S_ABNORMALITY_END" => me("target"),
                        _ => true,
                    };
                    if !mine {
                        return CowHookOutcome::Pass;
                    }
                    match ngsp.handle(dispatch, name, |session, out| {
                        match name {
                            "S_CANNOT_START_SKILL" => return ngsp.rejected(session, out, packet),
                            "S_CONNECT_SKILL_ARROW" => return ngsp.linked(session, packet),
                            "S_INSTANCE_ARROW" => return ngsp.server_arrow(session, packet),
                            "S_CAN_LOCKON_TARGET" => return ngsp.server_lockon(session, packet),
                            "C_PLAYER_LOCATION" => return ngsp.moved(session, out, packet),
                            "C_NOTIFY_LOCATION_IN_ACTION" => return ngsp.moved_in_skill(session, packet),
                            "C_NOTIFY_LOCATION_IN_DASH" => return ngsp.moved_in_dash(session, packet),
                            "S_INSTANT_DASH" => return ngsp.server_dash(session, packet),
                            "C_CANCEL_SKILL" => return ngsp.canceled(session, out, packet),
                            "C_CAN_LOCKON_TARGET" => return ngsp.lockon_query(session, out, packet),
                            "S_INSTANT_MOVE" => ngsp.at(session, packet, true),
                            "S_CREATURE_LIFE" => {
                                if packet.get("alive") == Some(&F::Bool(false)) {
                                    ngsp.stop(session, out, 23);
                                }
                            }
                            "S_CREST_MESSAGE" => {
                                let field = |key: &str| packet.get(key).map(toolbox_plugin::game_model::value);
                                let skill = field("skill").and_then(|skill| skill.as_u64().or_else(|| skill["id"].as_u64()));
                                if let (Some(6), Some(skill)) = (field("type").and_then(|kind| kind.as_u64()), skill) {
                                    ngsp.cooldown_reset(session, skill as u32);
                                }
                            }
                            "S_EACH_SKILL_RESULT" => {
                                if let Some(reaction) = packet.get("reaction").and_then(F::as_object) {
                                    if reaction.get("enable") == Some(&F::Bool(true)) {
                                        ngsp.hit(session, out, reaction);
                                    }
                                }
                            }
                            _ => {
                                if let Some(id) = integer(packet, "id") {
                                    return session.play.buff(id as u32, name == "S_ABNORMALITY_END", (ngsp.clock)(), ngsp.timeout());
                                }
                            }
                        }
                        P::Pass
                    }) {
                        P::Silenced => CowHookOutcome::Silenced,
                        _ => CowHookOutcome::Pass,
                    }
                },
            )?;
        }
        for (name, carried) in [("S_STICK_TO_USER_START", true), ("S_STICK_TO_USER_END", false)] {
            let ngsp = self.clone();
            let version = if carried { 1 } else { 2 };
            runtime.hook_lazy_readonly(owner, dispatch, name, version, options(999_999.0, true), move |dispatch, view, _, _| {
                let target = view
                    .flat_header()
                    .and_then(|h| h.u64("target"))
                    .or_else(|| view.parsed(dispatch).ok().and_then(|p| integer(p, "target")));
                if target.is_some_and(|id| ngsp.library.is_me(id)) {
                    ngsp.session.lock().unwrap().play.carried = carried;
                }
                None
            })?;
        }
        let ngsp = self.clone();
        runtime.hook_event(owner, dispatch, "S_PLAYER_STAT_UPDATE", options(0.0, true), move |_, _| {
            let base = ngsp.library.player_number("attackSpeed");
            let bonus = ngsp.library.player_number("attackSpeedBonus");
            let rb_stacks = ngsp
                .model
                .me
                .abnormality(brawler::RHYTHMIC_ASPD_BUFF)
                .map_or(0, |(buff, _)| u64::from(buff.stacks));
            let now = (ngsp.clock)();
            ngsp.session
                .lock()
                .unwrap()
                .play
                .attack_speed_known(now, base, bonus, rb_stacks);
            None
        })?;
        let ngsp = self.clone();
        runtime.hook_lazy_readonly(
            owner,
            dispatch,
            "S_LOAD_TOPO",
            3,
            options(999_999.0, true),
            move |dispatch, view, _, _| {
                let zone = view
                    .flat_header()
                    .and_then(|h| h.u32("zone"))
                    .or_else(|| {
                        view.parsed(dispatch)
                            .ok()
                            .and_then(|p| integer(p, "zone").and_then(|id| u32::try_from(id).ok()))
                    });
                ngsp.reported("S_LOAD_TOPO", ngsp.reset(dispatch, false, zone != Some(118)));
                ngsp.session.lock().unwrap().zone = zone;
                None
            },
        )?;
        for name in ["S_LOGIN", "S_RETURN_TO_LOBBY", "TTB_S_CHANGE_HERO"] {
            let ngsp = self.clone();
            runtime.hook_event(owner, dispatch, name, options(-10.0, true), move |dispatch, _| {
                ngsp.reported(name, ngsp.reset(dispatch, true, name == "S_LOGIN"));
                None
            })?;
        }
        let ngsp = self.clone();
        let notices_chat = chat.clone();
        runtime.hook_event(
            owner,
            dispatch,
            "S_LOGIN",
            options(999_999.0, true),
            move |_, _| {
                ngsp.note_character();
                if let Err(error) = ngsp.start_notices(&notices_chat) {
                    ngsp.runtime
                        .record_error(format!("NGSP notifications: {error:#}"));
                }
                None
            },
        )?;
        self.install_warrior(runtime, dispatch, &chat)?;
        self.install_cooldowns(runtime, dispatch)?;
        self.install_player_inputs(runtime, dispatch)?;
        let ngsp = self.clone();
        runtime.hook_lazy_cow(
            owner,
            dispatch,
            "S_CREATURE_ROTATE",
            2,
            options(999_999.0, true),
            move |dispatch, view, _, _| {
                if !ngsp.active() || !ngsp.flag("advancedNpcsAttacks") {
                    return CowHookOutcome::Pass;
                }
                if let Some(hdr) = view.flat_header() {
                    if hdr.u64("gameId").is_some_and(|id| ngsp.library.is_me(id)) {
                        return CowHookOutcome::Pass;
                    }
                    if let Some(time) = hdr.u32("time") {
                        let adjusted = time.saturating_sub(ngsp.latency() as u32);
                        if adjusted == time {
                            return CowHookOutcome::Pass;
                        }
                    }
                }
                let Ok(packet) = view.parsed(dispatch) else {
                    return CowHookOutcome::Pass;
                };
                if integer(packet, "gameId").is_some_and(|id| ngsp.library.is_me(id)) {
                    return CowHookOutcome::Pass;
                }
                let Some(F::UInt32(time)) = packet.get("time") else {
                    return CowHookOutcome::Pass;
                };
                let adjusted = time.saturating_sub(ngsp.latency() as u32);
                if adjusted == *time {
                    return CowHookOutcome::Pass;
                }
                let mut owned = packet.clone();
                owned.insert("time".into(), F::UInt32(adjusted));
                CowHookOutcome::Modified(owned)
            },
        )?;
        let ngsp = self.clone();
        runtime.hook_lazy_cow(
            owner,
            dispatch,
            "S_START_USER_PROJECTILE",
            9,
            options(999_999.0, true),
            move |dispatch, view, _, _| {
                if !ngsp.active() || !ngsp.flag("advancedProjectiles") {
                    return CowHookOutcome::Pass;
                }
                if let Some(hdr) = view.flat_header() {
                    if hdr.u64("gameId").is_some_and(|id| ngsp.library.is_me(id)) {
                        return CowHookOutcome::Pass;
                    }
                }
                let Ok(packet) = view.parsed(dispatch) else {
                    return CowHookOutcome::Pass;
                };
                let Some(game_id) = integer(packet, "gameId") else {
                    return CowHookOutcome::Pass;
                };
                // Own projectile speed can affect when the client reports a hit.
                if ngsp.library.is_me(game_id) {
                    return CowHookOutcome::Pass;
                }
                let (Some(F::Float(distance)), Some(F::Float(speed))) =
                    (packet.get("distance"), packet.get("speed"))
                else {
                    return CowHookOutcome::Pass;
                };
                let Some(speed) = timing::projectile_speed(*distance, *speed, ngsp.latency())
                else {
                    return CowHookOutcome::Pass;
                };
                let mut owned = packet.clone();
                owned.insert("speed".into(), F::Float(speed));
                CowHookOutcome::Modified(owned)
            },
        )?;
        let ngsp = self.clone();
        runtime.register_command(owner, &["ngsp", "sp"], move |_, dispatch, args| {
            let enabled = match args.first().map(String::as_str) {
                None => !ngsp.flag("enabled"),
                Some("on") => true,
                Some("off") => false,
                Some("ping") => {
                    ngsp.say_ping(dispatch, &*chat)?;
                    return Ok(Value::Null);
                }
                Some("status") => {
                    let status = if ngsp.flag("enabled") { "ON" } else { "OFF" };
                    let line = format!("Skill prediction is {status}.");
                    chat.message(dispatch, Some("NGSP"), &line)?;
                    return Ok(Value::Null);
                }
                Some("debug") => {
                    let line = if ngsp.toggle_log(dispatch)? {
                        "Recording started. Type ngsp save and a name to save it."
                    } else {
                        "Recording stopped. You can still save it with ngsp save and a name."
                    };
                    chat.message(dispatch, Some("NGSP"), line)?;
                    return Ok(Value::Null);
                }
                Some("save") => {
                    let line = ngsp.save_log(&args[1..].join(" "));
                    chat.message(dispatch, Some("NGSP"), &line)?;
                    return Ok(Value::Null);
                }
                _ => {
                    chat.message(dispatch, Some("NGSP"), log::HELP)?;
                    return Ok(Value::Null);
                }
            };
            ngsp.settings.change("enabled", json!(enabled), true)?;
            if !enabled {
                ngsp.show(dispatch, |session, out| ngsp.stop(session, out, 6))?;
                ngsp.release_items(dispatch);
            }
            chat.message(
                dispatch,
                Some("NGSP"),
                if enabled {
                    "Skill prediction enabled."
                } else {
                    "Skill prediction disabled."
                },
            )?;
            Ok(Value::Null)
        })?;
        let ngsp = self.clone();
        runtime.on(
            owner,
            "toolbox.before_unload.ngsp_100",
            false,
            move |_, dispatch, _| {
                ngsp.stop_diagnostics(dispatch);
                ngsp.show(dispatch, |session, out| ngsp.stop(session, out, 6))
            },
        )?;
        Ok(())
    }

    fn cooldown_sooner(
        &self,
        session: &mut Session,
        skill_id: u32,
        is_start: bool,
        now: u64,
    ) -> u32 {
        if !self.active_in(session.zone_ok) {
            return 0;
        }
        let is_fk = session
            .book
            .as_ref()
            .is_some_and(|book| brawler::is_flying_kick(book.job, skill_id));
        if is_start && is_fk {
            let ping_avg = self.ping.avg();
            let fallback = if ping_avg.is_finite() && ping_avg >= 0.0 {
                ping_avg
            } else {
                self.latency()
            };
            if let Some(sooner) = session.play.brawler.cooldown_sooner(now, fallback) {
                return sooner;
            }
        }
        if self.flag("advancedCooldowns") {
            self.latency() as u32
        } else {
            0
        }
    }

    fn install_cooldowns(
        self: &Arc<Self>,
        runtime: &mut Runtime,
        dispatch: &mut Dispatch,
    ) -> Result<()> {
        for name in ["S_START_COOLTIME_SKILL", "S_DECREASE_COOLTIME_SKILL"] {
            let ngsp = self.clone();
            runtime.hook_lazy_cow(
                &self.owner,
                dispatch,
                name,
                3,
                options(999_999.0, true),
                move |dispatch, view, _, _| {
                    if let Some(hdr) = view.flat_header() {
                        if let Some(input) = hdr.skill("skill") {
                            if let Some(duration) = hdr
                                .u32("cooldown")
                                .or_else(|| hdr.i32("cooldown").map(|v| v.max(0) as u32))
                            {
                                let now = (ngsp.clock)();
                                let visible = {
                                    let mut session = ngsp.session.lock().unwrap();
                                    let sooner = ngsp.cooldown_sooner(
                                        &mut session,
                                        input.id,
                                        name == "S_START_COOLTIME_SKILL",
                                        now,
                                    );
                                    let visible = duration.saturating_sub(sooner);
                                    session.cooldowns.retain(|_, until| *until > now);
                                    if duration > 0 {
                                        session
                                            .cooldowns
                                            .insert(input.id, now.saturating_add(u64::from(visible)));
                                    } else {
                                        session.cooldowns.remove(&input.id);
                                    }
                                    visible
                                };
                                if visible == duration {
                                    return CowHookOutcome::Pass;
                                }
                                let Ok(packet) = view.parsed(dispatch) else {
                                    return CowHookOutcome::Pass;
                                };
                                let signed = matches!(packet.get("cooldown"), Some(F::Int32(_)));
                                let mut owned = packet.clone();
                                owned.insert(
                                    "cooldown".into(),
                                    if signed {
                                        F::Int32(visible as i32)
                                    } else {
                                        F::UInt32(visible)
                                    },
                                );
                                return CowHookOutcome::Modified(owned);
                            }
                        }
                    }
                    let Ok(packet) = view.parsed(dispatch) else {
                        return CowHookOutcome::Pass;
                    };
                    let Some(input) = skill(packet) else {
                        return CowHookOutcome::Pass;
                    };
                    let (duration, signed) = match packet.get("cooldown") {
                        Some(F::Int32(value)) => ((*value).max(0) as u32, true),
                        Some(F::UInt32(value)) => (*value, false),
                        _ => return CowHookOutcome::Pass,
                    };
                    let now = (ngsp.clock)();
                    let mut session = ngsp.session.lock().unwrap();
                    let sooner = ngsp.cooldown_sooner(
                        &mut session,
                        input.id,
                        name == "S_START_COOLTIME_SKILL",
                        now,
                    );
                    let visible = duration.saturating_sub(sooner);
                    session.cooldowns.retain(|_, until| *until > now);
                    if duration > 0 {
                        session
                            .cooldowns
                            .insert(input.id, now.saturating_add(u64::from(visible)));
                    } else {
                        session.cooldowns.remove(&input.id);
                    }
                    drop(session);
                    if visible == duration {
                        return CowHookOutcome::Pass;
                    }
                    let mut owned = packet.clone();
                    owned.insert(
                        "cooldown".into(),
                        if signed {
                            F::Int32(visible as i32)
                        } else {
                            F::UInt32(visible)
                        },
                    );
                    CowHookOutcome::Modified(owned)
                },
            )?;
        }
        Ok(())
    }

    fn install_player_inputs(
        self: &Arc<Self>,
        runtime: &mut Runtime,
        dispatch: &mut Dispatch,
    ) -> Result<()> {
        let owner = &self.owner;
        let ngsp = self.clone();
        runtime.hook_parsed_readonly(
            owner,
            dispatch,
            "S_SKILL_LIST",
            2,
            options(0.0, true),
            move |_, packet, _, _| {
                if let Some(F::Array(skills)) = packet.get("skills") {
                    ngsp.session.lock().unwrap().passives = skills
                        .iter()
                        .filter_map(F::as_object)
                        .filter(|entry| entry.get("active") == Some(&F::Bool(false)))
                        .filter_map(|entry| u32::try_from(integer(entry, "id")?).ok())
                        .collect();
                }
                None
            },
        )?;
        let ngsp = self.clone();
        runtime.hook_parsed_readonly(
            owner,
            dispatch,
            "S_SKILL_CATEGORY",
            3,
            options(0.0, true),
            move |_, packet, _, _| {
                if let Some(category) =
                    integer(packet, "category").and_then(|id| u32::try_from(id).ok())
                {
                    let mut session = ngsp.session.lock().unwrap();
                    if packet.get("enabled") == Some(&F::Bool(true)) {
                        session.disabled_categories.remove(&category);
                    } else {
                        session.disabled_categories.insert(category);
                    }
                }
                None
            },
        )?;
        let ngsp = self.clone();
        runtime.hook_parsed_readonly(
            owner,
            dispatch,
            "S_RP_SKILL_POLISHING_LIST",
            1,
            options(0.0, true),
            move |_, packet, _, _| {
                if let Some(F::Array(effects)) = packet.get("optionEffects") {
                    let levels = match packet.get("levelEffects") {
                        Some(F::Array(levels)) => levels
                            .iter()
                            .filter_map(F::as_object)
                            .filter_map(|entry| Some((integer(entry, "group")? as u32, integer(entry, "id")? as u32)))
                            .collect(),
                        _ => HashMap::default(),
                    };
                    let mut session = ngsp.session.lock().unwrap();
                    session.polishing_levels = levels;
                    session.polishing = effects
                        .iter()
                        .filter_map(F::as_object)
                        .filter(|entry| entry.get("active") == Some(&F::Bool(true)))
                        .filter_map(|entry| u32::try_from(integer(entry, "id")?).ok())
                        .collect();
                }
                None
            },
        )?;
        Ok(())
    }
}
