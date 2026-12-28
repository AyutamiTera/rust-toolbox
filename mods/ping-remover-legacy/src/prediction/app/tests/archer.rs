//! Cast speeds the server gave an archer in two recorded fights, with level 15 Velocity and Combo Drive.
use super::lifecycle::{setup, take};
use super::*;
use crate::prediction::skills::evaluate::Evaluate;
use serde_json::Value;

#[test]
fn archer_talents_cast_as_fast_as_the_server_says() {
    let Some(mut r) = Rig::new(5) else { return };
    let Some(module) = crate::test_env::reference_path("mods/ping-remover-legacy") else { return };
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(module.join("skills.json")).unwrap()).unwrap();
    for (gender, races) in [
        ("female", &["aman", "castanic", "elin", "highelf", "human"][..]),
        ("male", &["aman", "baraka", "castanic", "highelf", "human", "popori"][..]),
    ] {
        for race in races {
            let file = module.join("skills").join(gender).join(race).join("Archer.json");
            let table = crate::prediction::skills::table::parse(&std::fs::read(file).unwrap()).unwrap();
            r.host.kernel.tables.replace(table, config["archer"].clone()).unwrap();
            r.host.runtime.clone().emit(&mut r.dispatch, "prediction.skills.loaded", &serde_json::Value::Null);
            let speed = |r: &mut Rig, bonus: u32, skill: u32| {
                r.packet("S_PLAYER_STAT_UPDATE", json!({"attackSpeed": 125, "attackSpeedBonus": bonus, "stamina": 5000}), false);
                let kernel = &r.host.kernel;
                Evaluate::speed_for(&kernel.tables, &kernel.effects, 100, 5, kernel.library.aspd(), skill).unwrap()
            };
            let buff = |r: &mut Rig, id: u32| {
                r.packet("S_ABNORMALITY_BEGIN", json!({"target": 111, "source": 111, "id": id, "duration": 60000, "stacks": 1}), false);
            };
            let near = |ours: f64, server: f64| assert!((ours - server).abs() < 0.002, "{gender} {race}: {ours} is not {server}");
            r.packet("S_CREST_INFO", json!({"crests": [{"id": 26077, "enable": true}]}), false);
            r.packet("S_LOAD_EP_INFO", json!({"perks": [{"id": 860540, "level": 15}, {"id": 860310, "level": 15}]}), false);
            buff(&mut r, 920);
            for (bonus, server) in [(101, 3.807), (116, 4.059), (60, 3.116)] {
                let rain = speed(&mut r, bonus, 51050);
                near(rain.stage, server);
                near(rain.projectile, server);
            }
            // The fight had 0.5 more charge speed from other buffs, and a time rate of 1.1.
            let plain = speed(&mut r, 60, 31100).projectile;
            buff(&mut r, 88603100);
            near(speed(&mut r, 60, 31100).projectile, 2.631 - 0.5 * 1.1);
            near(speed(&mut r, 60, 31100).projectile - plain, 0.35 * 1.1);
            // Lower levels stay as they were.
            r.packet("S_LOAD_EP_INFO", json!({"perks": [{"id": 860310, "level": 10}]}), false);
            near(speed(&mut r, 60, 31100).projectile - plain, 0.28 * 1.1);
            for id in [920, 88603100] {
                r.packet("S_ABNORMALITY_END", json!({"target": 111, "id": id}), false);
            }
        }
    }
}

const WIND_WALK: u32 = 340100;
fn go(r: &mut Rig, to: u64) {
    let from = r.host.now() - 1700000001000;
    for now in (from..to).step_by(10).chain([to]) {
        r.advance(now);
    }
}
/// Presses Wind Walk and says what the game gets to see: the cast (true) or a refusal (false).
fn press(r: &mut Rig, now: u64) -> bool {
    go(r, now);
    r.dispatch.emitted_packets.clear();
    let loc = json!({"x": 100, "y": 100, "z": 0});
    r.packet("C_START_INSTANCE_SKILL", json!({"skill": WIND_WALK, "loc": loc, "w": 0, "continue": false, "targets": [], "endpoints": [loc]}), false);
    go(r, now + 60);
    let seen: Vec<_> = take(r).into_iter().filter(|(_, event)| id(&event["skill"]) == WIND_WALK).map(|(name, _)| name).collect();
    assert!(seen.iter().any(|name| name == "C_START_INSTANCE_SKILL"), "the server is always asked: {seen:?}");
    let cast = seen.iter().any(|name| name == "S_ACTION_STAGE");
    assert_ne!(cast, seen.iter().any(|name| name == "S_CANNOT_START_SKILL"), "{seen:?}");
    cast
}
fn server_starts(r: &mut Rig, now: u64) {
    go(r, now);
    let loc = json!({"x": 100, "y": 100, "z": 0});
    r.packet("S_ACTION_STAGE", json!({"gameId": 111, "loc": loc, "w": 0, "skill": WIND_WALK, "stage": 0, "speed": 1., "projectileSpeed": 1., "id": now, "effectScale": 1.}), false);
    go(r, now + 400);
    r.packet("S_ACTION_END", json!({"gameId": 111, "loc": loc, "w": 0, "skill": WIND_WALK, "type": 0, "id": now}), false);
}
fn server_refuses(r: &mut Rig, now: u64) {
    go(r, now);
    r.dispatch.emitted_packets.clear();
    r.packet("S_CANNOT_START_SKILL", json!({"skill": WIND_WALK}), false);
}

#[test]
fn wind_walk_goes_by_the_servers_stamina_cost() {
    let Some((mut r, _graph)) = setup(5) else { return };
    let buff = |id: u32, time: u32| json!({"id": id, "kind": id, "level": 1, "time": time, "infinity": false, "bySkillCategory": [], "AbnormalityEffect": []});
    *r.records.lock().unwrap() = json!({"abnormality": {"602102": buff(602102, 800), "602103": buff(602103, 7000)}});
    let Some(module) = crate::test_env::reference_path("mods/ping-remover-legacy") else { return };
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(module.join("skills.json")).unwrap()).unwrap();
    let table = std::fs::read(module.join("skills/female/elin/Archer.json")).unwrap();
    r.host.kernel.tables.replace(crate::prediction::skills::table::parse(&table).unwrap(), config["archer"].clone()).unwrap();
    r.host.runtime.clone().emit(&mut r.dispatch, "prediction.skills.loaded", &serde_json::Value::Null);
    r.packet("S_ITEMLIST", json!({"gameId": 111, "container": 14, "pocket": 0, "first": true, "more": false, "items": [{"slot": 1, "id": 1}]}), false);
    r.packet("S_PLAYER_STAT_UPDATE", json!({"attackSpeed": 125, "attackSpeedBonus": 60, "stamina": 1000}), false);
    r.packet("C_PLAYER_LOCATION", json!({"loc": {"x": 100, "y": 100, "z": 0}, "w": 0, "type": 0}), false);
    let stamina = |r: &mut Rig, left: i32| {
        r.packet("S_PLAYER_CHANGE_STAMINA", json!({"current": left, "max": 1000}), false);
    };
    // The tables ask for 150. The server took less in the recorded fight.
    for (now, left) in [(2000, 1000), (4000, 149), (6000, 120)] {
        stamina(&mut r, left);
        assert!(press(&mut r, now), "refused with {left} left");
        server_starts(&mut r, now + 70);
    }
    // A second press is refused by the server, too, but not for the stamina.
    assert!(press(&mut r, 8000));
    server_starts(&mut r, 8070);
    r.host.kernel.effects.wind_walk.too_short(30.);
    server_refuses(&mut r, 8480);
    assert!(press(&mut r, 10000));
    server_starts(&mut r, 10070);
    // Really out of it: the cast stops as soon as the server says no, and is not shown again.
    stamina(&mut r, 20);
    assert!(press(&mut r, 12000));
    server_refuses(&mut r, 12070);
    assert!(!r.host.kernel.core.action_snap().in_action);
    assert!(take(&mut r).iter().any(|(name, event)| name == "S_ACTION_END" && id(&event["skill"]) == WIND_WALK));
    assert!(!press(&mut r, 14000));
    server_refuses(&mut r, 14070);
    stamina(&mut r, 120);
    assert!(press(&mut r, 16000));
    server_starts(&mut r, 16070);
    // If the server starts one after all, it is right again.
    stamina(&mut r, 20);
    assert!(!press(&mut r, 18000));
    server_starts(&mut r, 18070);
    assert!(press(&mut r, 20000));
}

fn archer() -> Option<(Rig, std::sync::Arc<Graph>)> {
    let (mut r, graph) = setup(5)?;
    let module = crate::test_env::reference_path("mods/ping-remover-legacy")?;
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(module.join("skills.json")).unwrap()).unwrap();
    let table = std::fs::read(module.join("skills/female/elin/Archer.json")).unwrap();
    r.host.kernel.tables.replace(crate::prediction::skills::table::parse(&table).unwrap(), config["archer"].clone()).unwrap();
    r.host.runtime.clone().emit(&mut r.dispatch, "prediction.skills.loaded", &serde_json::Value::Null);
    r.packet("S_ITEMLIST", json!({"gameId": 111, "container": 14, "pocket": 0, "first": true, "more": false, "items": [{"slot": 1, "id": 1}]}), false);
    r.packet("S_PLAYER_STAT_UPDATE", json!({"attackSpeed": 125, "attackSpeedBonus": 60, "stamina": 1000}), false);
    r.packet("S_PLAYER_CHANGE_STAMINA", json!({"current": 1000, "max": 1000}), false);
    r.packet("C_PLAYER_LOCATION", json!({"loc": {"x": 100, "y": 100, "z": 0}, "w": 0, "type": 0}), false);
    r.dispatch.emitted_packets.clear();
    Some((r, graph))
}
fn cast(r: &mut Rig, name: &str, skill: u32) {
    let loc = json!({"x": 100, "y": 100, "z": 0});
    r.packet(name, json!({"skill": skill, "loc": loc, "dest": loc, "w": 0, "moving": false, "continue": false, "targets": [], "endpoints": [loc]}), false);
}
fn charge(r: &mut Rig, press: bool) {
    r.packet("C_PRESS_SKILL", json!({"skill": 31100, "press": press, "loc": {"x": 100, "y": 100, "z": 0}, "w": 0}), false);
}
/// Runs one ms at a time and says when each packet for `skill` came out.
fn watch(r: &mut Rig, from: u64, to: u64) -> Vec<(u64, String, Value)> {
    let mut seen = Vec::new();
    for now in from..=to {
        r.advance(now);
        seen.extend(take(r).into_iter().map(|(name, event)| (now, name, event)));
    }
    seen
}

/// Waits until the game sees the cast that was pressed at 2000.
fn shown(r: &mut Rig, skill: u32) -> u64 {
    (2000..2100).find(|&now| {
        r.advance(now);
        take(r).iter().any(|(name, event)| name == "S_ACTION_STAGE" && id(&event["skill"]) == skill)
    }).expect("the cast starts")
}

#[test]
fn a_radiant_arrow_let_go_just_before_the_next_stage_waits_for_it() {
    for (early, granted) in [(100, 31112), (45, 31112), (28, 31113), (14, 31113), (1, 31113)] {
        let Some((mut r, _graph)) = archer() else { return };
        go(&mut r, 2000);
        charge(&mut r, true);
        let seen = watch(&mut r, 2000, 3500);
        let stages: Vec<_> = seen.iter().filter(|(_, name, _)| name == "S_ACTION_STAGE").map(|(at, _, event)| (*at, id(&event["stage"]))).collect();
        assert_eq!(stages.iter().map(|(_, stage)| *stage).collect::<Vec<_>>(), [0, 1, 2, 3]);
        let last = stages[3].0 - stages[0].0;

        let Some((mut r, _graph)) = archer() else { return };
        go(&mut r, 2000);
        charge(&mut r, true);
        let up = stages[0].0 + last - early;
        watch(&mut r, 2000, up);
        charge(&mut r, false);
        let seen = watch(&mut r, up, up + 120);
        let grants: Vec<_> = seen.iter().filter(|(_, name, _)| name == "S_GRANT_SKILL").map(|(at, _, event)| (*at, id(&event["skill"]))).collect();
        assert_eq!(grants.len(), 1, "{early} ms early: {grants:?}");
        assert_eq!(grants[0].1, granted, "{early} ms early");
        // The server hears of it in the same stage that was granted here.
        let told = seen.iter().find(|(_, name, event)| name == "C_PRESS_SKILL" && event["press"] == false).unwrap().0;
        assert_eq!(told > stages[0].0 + last, granted == 31113, "{early} ms early, told at {told}");
        assert!(told <= up + early + 45, "{early} ms early: waited until {told}");
    }
}

#[test]
fn thunderbolt_keeps_the_shorter_cooldown_the_server_gave() {
    // The server says it a few ms before or after the cast here gets that far.
    for server_first in [true, false] {
        let Some((mut r, _graph)) = archer() else { return };
        go(&mut r, 2000);
        cast(&mut r, "C_START_SKILL", 290900);
        let starts = |seen: &[(u64, String, Value)]| seen.iter().filter(|(_, name, _)| name == "S_START_COOLTIME_SKILL").count();
        let began = shown(&mut r, 290900);
        let speed = r.host.kernel.core.action_snap().speed_real;
        let due = began + (1700. / speed) as u64;
        let at = if server_first { due - 10 } else { due + 10 };
        let before = watch(&mut r, began, at);
        assert_eq!(starts(&before), 0, "{before:?}");
        assert!(r.packet("S_START_COOLTIME_SKILL", json!({"skill": 290900, "cooldown": 7948}), false).is_some());
        assert!(r.packet("S_DECREASE_COOLTIME_SKILL", json!({"skill": 290900, "cooldown": 5232}), false).is_some());
        let after = watch(&mut r, at, at + 1500);
        assert_eq!(starts(&after), 0, "server first: {server_first}, {after:?}");
        let left = r.host.kernel.core.cooldown_snap(290900, false).unwrap();
        assert!(left.cooldown <= 5232., "{}", left.cooldown);
    }
}

#[test]
fn nothing_stops_windsong_before_its_buffs() {
    for wait in [12, 34, 50, 75] {
        let Some((mut r, _graph)) = archer() else { return };
        go(&mut r, 2000);
        cast(&mut r, "C_START_SKILL", 350130);
        let began = shown(&mut r, 350130);
        let pressed = began + wait;
        watch(&mut r, began, pressed);
        cast(&mut r, "C_START_INSTANCE_SKILL", WIND_WALK);
        let seen = watch(&mut r, pressed, 2200);
        let sent = seen.iter().find(|(_, name, _)| name == "C_START_INSTANCE_SKILL").unwrap().0;
        assert!(sent >= began + 60, "sent after {}", sent - began);
        assert!(sent <= pressed.max(began + 60) + 25, "sent after {}", sent - began);
        assert!(seen.iter().any(|(_, name, event)| name == "S_ACTION_STAGE" && id(&event["skill"]) == WIND_WALK));
    }
}
