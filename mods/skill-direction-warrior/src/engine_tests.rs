use super::*;
#[path = "../../../native/tests/support/mod_rig.rs"]
mod rig;
use crate::direction::{A, D, S, W};
use rig::{Rig, ME};
use std::f64::consts::PI;

#[derive(Default)]
struct Keys(Mutex<(Held, Vec<String>)>);
impl Source for Keys {
    fn start(&self, physical: bool) -> Result<()> {
        self.0.lock().unwrap().1.push(format!("start {physical}"));
        Ok(())
    }
    fn stop(&self) {
        self.0.lock().unwrap().1.push("stop".into());
    }
    fn held(&self) -> Held {
        self.0.lock().unwrap().0
    }
}
impl Keys {
    fn hold(&self, remote: u8) {
        self.0.lock().unwrap().0 = Held { focused: true, remote, physical: 0 };
    }
}

fn start_as(class: &str) -> (Rig, Arc<Keys>) {
    let keys = Arc::new(Keys::default());
    keys.hold(0);
    let own = keys.clone();
    let rig = Rig::new(ID, "config.json", &json!({}), class, &move |_, runtime, owner, dispatch, chat, clock, services| {
        install_with(own.clone(), runtime, owner, dispatch, chat, clock, services)
    });
    (rig, keys)
}
fn start() -> (Rig, Arc<Keys>) {
    start_as("warrior")
}
fn degrees(event: Option<Value>) -> i64 {
    let w = event.expect("the cast was held back")["w"].as_f64().unwrap().to_degrees();
    w.round() as i64
}
fn cast(rig: &mut Rig, skill: u32, w: f64) -> i64 {
    degrees(rig.game("C_START_SKILL", 7, json!({"skill":{"id":skill,"type":1},"w":w})))
}
fn block(rig: &mut Rig, press: bool, w: f64) -> i64 {
    degrees(rig.game("C_PRESS_SKILL", 4, json!({"skill":{"id":PARRY,"type":1},"press":press,"w":w})))
}

#[test]
fn casts_go_where_the_keys_point() {
    let (mut rig, keys) = start();
    for (mask, angle) in [(W, 90), (S, -90), (A, 0), (D, 180), (W | D, 135), (0, 90)] {
        keys.hold(mask);
        assert_eq!(cast(&mut rig, 120800, PI / 2.).abs(), i64::from(angle).abs(), "{mask}");
    }
    // The roll goes back only when no key is held.
    assert_eq!(cast(&mut rig, 20100, PI / 4.), -135);
    for mask in [W, A | D] {
        keys.hold(mask);
        assert_eq!(cast(&mut rig, 20100, PI / 4.), 45);
    }
    // Everything else stays: other skills, casts by other mods, NPC skills, and unknown keys.
    keys.hold(S);
    assert_eq!(cast(&mut rig, 10100, 1.).abs(), 57);
    assert_eq!(degrees(rig.fake("C_START_SKILL", 7, json!({"skill":{"id":120800,"type":1},"w":1.}))), 57);
    keys.0.lock().unwrap().0.focused = false;
    assert_eq!((cast(&mut rig, 120800, 1.), cast(&mut rig, 20100, 1.)), (57, 57));
    keys.hold(S);
    rig.game("S_CREATURE_LIFE", 3, json!({"gameId":ME,"alive":false}));
    assert_eq!(cast(&mut rig, 120800, 1.), 57);
}

#[test]
fn a_block_keeps_its_direction_until_it_is_let_go() {
    let (mut rig, keys) = start();
    let stage = |id: u32, w: f64| json!({"gameId":ME,"skill":{"id":PARRY,"type":1},"id":id,"w":w});
    keys.hold(S);
    assert_eq!(block(&mut rig, true, 1.), -123);
    keys.hold(D);
    for press in [true, true, false] {
        assert_eq!(block(&mut rig, press, 2.), -123);
    }
    // Let go: the next one is new.
    assert_eq!(block(&mut rig, true, 0.), 90);
    // The server's late end doesn't count, but the emulator's does.
    rig.game("S_ACTION_END", 5, stage(9, 0.));
    assert_eq!(block(&mut rig, true, 0.), 90);
    rig.fake("S_ACTION_END", 5, stage(9, 0.));
    keys.hold(A);
    assert_eq!(block(&mut rig, true, 0.), -90);
    // Another skill ends it too. A block without keys keeps the way it started.
    cast(&mut rig, 10100, 0.);
    keys.hold(0);
    assert_eq!(block(&mut rig, true, 1.), 57);
    keys.hold(S);
    assert_eq!(block(&mut rig, true, 2.), 57);
    rig.game("S_CANNOT_START_SKILL", 4, json!({"skill":{"id":PARRY,"type":1}}));
    assert_eq!(block(&mut rig, true, 1.), -123);
}

#[test]
fn an_emulator_can_restart_the_block_while_it_starts() {
    let (mut rig, keys) = start();
    let owner = rig.owner.clone();
    let mut runtime = toolbox_native::plugins::host::runtime(&rig.runtime);
    // Like NGSP: a repeat ends the block and starts it again.
    let options = HookOptions { order: 999_999., ..HookOptions::default() };
    runtime.hook_parsed_readonly(&owner, &mut rig.dispatch, "C_PRESS_SKILL", 4, options, |dispatch, packet, _, _| {
        if packet.get("press") == Some(&FieldValue::Bool(true)) {
            let w = angle(packet)?;
            let event = |id: u32| json!({"gameId":ME,"skill":{"id":PARRY,"type":1},"id":id,"w":w});
            dispatch.send("S_ACTION_END", 5, &event(5)).unwrap();
            dispatch.send("S_ACTION_STAGE", 9, &event(6)).unwrap();
        }
        None
    }).unwrap();
    keys.hold(S);
    assert_eq!(block(&mut rig, true, 1.), -123);
    keys.hold(D);
    assert_eq!(block(&mut rig, true, 1.), -123);
    // The end of an older block changes nothing.
    rig.fake("S_ACTION_END", 5, json!({"gameId":ME,"skill":{"id":PARRY,"type":1},"id":5}));
    assert_eq!(block(&mut rig, true, 1.), -123);
    rig.fake("S_ACTION_END", 5, json!({"gameId":ME,"skill":{"id":PARRY,"type":1},"id":6}));
    assert_eq!(block(&mut rig, true, 1.), 147);
}

#[test]
fn commands_change_and_save_the_switches() {
    let (mut rig, keys) = start();
    assert_eq!(rig.say("sdw leap default_back on"), ["Leaping Strike: wasd on, default_back on"]);
    assert_eq!(degrees(rig.game("C_START_SKILL", 7, json!({"skill":{"id":120800,"type":1},"w":1.}))), -123);
    assert_eq!(rig.say("leap 320100 wasd off"), ["Cross Parry: wasd off"]);
    assert_eq!(rig.say("sdw roll wasd on"), ["sdw roll default_back on|off"]);
    assert_eq!(rig.say("leap back").len(), 4);
    assert_eq!(rig.settings(ID).data()["skills"]["leap"], json!({"wasd":false,"default_back":true}));
    assert_eq!(rig.say("sdw input nothing"), ["sdw input remote|physical"]);
    keys.0.lock().unwrap().1.clear();
    rig.say("sdw input physical");
    assert_eq!(keys.0.lock().unwrap().1, ["stop", "start true"]);
    keys.0.lock().unwrap().1.clear();
    assert!(rig.say("sdw off")[0].starts_with("Off;"));
    assert_eq!(keys.0.lock().unwrap().1, ["stop"]);
    assert_eq!(cast(&mut rig, 120800, 1.), 57);
    // Turned on again on the settings page.
    rig.settings(ID).change("enabled", json!(true), true).unwrap();
    rig.wait(0);
    assert_eq!(cast(&mut rig, 120800, 1.), -123);
    assert!(rig.say("sdw what")[0].starts_with("sdw leap"));
}

#[test]
fn the_key_test_shows_changes_for_seven_seconds() {
    let (mut rig, keys) = start();
    assert!(rig.say("sdw keys")[0].starts_with("Key test: close the chat"));
    rig.wait(100);
    assert_eq!(rig.heard().len(), 1);
    rig.wait(100);
    keys.hold(S);
    rig.wait(100);
    assert_eq!(rig.heard(), ["keys: S; on the keyboard itself: none; TERA in front: yes; using: remote"]);
    rig.wait(7000);
    assert_eq!(rig.heard(), ["Key test finished."]);
    rig.wait(1000);
    assert!(rig.heard().is_empty());
}

#[test]
fn only_a_warrior_is_turned_and_watched() {
    let (mut rig, keys) = start_as("lancer");
    keys.hold(S);
    assert_eq!(cast(&mut rig, 120800, 1.), 57);
    assert!(!keys.0.lock().unwrap().1.iter().any(|call| call.starts_with("start")));
}
