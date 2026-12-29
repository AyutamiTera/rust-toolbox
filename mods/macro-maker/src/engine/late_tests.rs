use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use toolbox_input::{Binding, ChatBox, Event, Factory, Gesture, RepeatRequest, Session};
use toolbox_plugin::transport::WakeSlot;
#[path = "../../../../native/tests/support/mod_rig.rs"]
mod rig;
use rig::{Rig, ME};

#[derive(Default)]
struct Keys {
    taps: Mutex<Vec<String>>,
    presses: Mutex<Vec<Event>>,
    repeats: Mutex<Vec<RepeatRequest>>,
}
struct Keyboard(Arc<Keys>);
impl Session for Keyboard {
    fn poll(&self) -> Vec<Event> {
        std::mem::take(&mut *self.0.presses.lock().unwrap())
    }
    fn send(&self, binding: &Binding, gesture: Gesture) -> anyhow::Result<bool> {
        if gesture == Gesture::Tap {
            self.0.taps.lock().unwrap().push(binding.source_name());
        }
        Ok(true)
    }
    fn physical_down(&self, _: u16) -> bool {
        false
    }
    fn focused(&self) -> bool {
        true
    }
    fn observe_chat(&self, _: Arc<ChatBox>) -> bool {
        false
    }
    fn start_repeat(&self, request: RepeatRequest) -> anyhow::Result<bool> {
        self.0.repeats.lock().unwrap().push(request);
        Ok(true)
    }
    fn close(&self) {}
}
impl Factory for Keyboard {
    fn open(&self, _: u32, _: WakeSlot) -> anyhow::Result<Arc<dyn Session>> {
        Ok(Arc::new(Self(self.0.clone())))
    }
}

struct Game {
    rig: Rig,
    keys: Arc<Keys>,
}
impl std::ops::Deref for Game {
    type Target = Rig;
    fn deref(&self) -> &Rig {
        &self.rig
    }
}
impl std::ops::DerefMut for Game {
    fn deref_mut(&mut self) -> &mut Rig {
        &mut self.rig
    }
}
const SCYTHE: u32 = 410131;
const FRENZY: u32 = 420100;
const DEADLY: u32 = 100801;
/// Skill 41 has these actions, and `E` too. The block is on `L`.
fn play(actions: Value) -> Game {
    let keys = Arc::new(Keys::default());
    let profile = json!({"enabled":true,"toggleRepeaterKey":"f9","hotkeys":{"E":{"enabled":true,"onPress":actions}},"skills":{
        "32":{"enabled":true,"key":"L"},
        "41":{"enabled":true,"key":"Q","onCast":actions},
        "18":{"enabled":true,"key":"1"},
    }});
    let files = |folder: &std::path::Path| {
        std::fs::create_dir_all(folder.join("macros")).unwrap();
        std::fs::write(folder.join("macros/Warrior.json"), profile.to_string()).unwrap();
    };
    let settings = json!({"enabled":true,"repeaterEnabled":true,"repeaterStartSuspended":true});
    let keyboard = Arc::new(Keyboard(keys.clone()));
    let mut game = Game { rig: Rig::with_input(crate::ID, "config.json", &settings, "warrior", Some(keyboard), &files, &crate::install::install), keys };
    game.edge(0);
    game
}
impl Game {
    fn stage(&mut self, fake: bool, id: u32, skill: u32, speed: f64) {
        self.pass("S_ACTION_STAGE", 9, json!({"gameId":ME,"id":id,"skill":{"id":skill},"stage":0,"speed":speed}), fake);
    }
    fn end(&mut self, fake: bool, id: u32, skill: u32) {
        self.pass("S_ACTION_END", 5, json!({"gameId":ME,"id":id,"skill":{"id":skill}}), fake);
    }
    fn cooldown(&mut self, skill: u32, ms: u32) {
        self.game("S_START_COOLTIME_SKILL", 3, json!({"skill":{"id":skill},"cooldown":ms}));
    }
    fn edge(&mut self, edge: u32) {
        self.game("S_PLAYER_STAT_UPDATE", 14, json!({"edge":edge,"attackSpeed":120,"attackSpeedBonus":0}));
    }
    fn buff(&mut self, id: u32) {
        self.game("S_ABNORMALITY_BEGIN", 4, json!({"target":ME,"source":ME,"id":id,"duration":60_000,"stacks":1}));
    }
    fn press(&mut self) {
        let binding = Binding::parse("E").unwrap();
        self.keys.presses.lock().unwrap().push(Event { code: binding.key.code, down: true, modifiers: 0, focused: true, repeat: false });
        self.wait(0);
    }
    /// What was tapped after this time.
    fn taps(&mut self, ms: u64) -> Vec<String> {
        for _ in 0..ms {
            self.wait(1);
        }
        std::mem::take(&mut *self.keys.taps.lock().unwrap())
    }
}

#[test]
fn edge_is_checked_when_the_action_runs() {
    let mut game = play(json!([
        {"action":"keyTap","key":"a","delay":100,"enableIfWarriorEdge":[9, 10]},
        {"action":"keyTap","key":"b","delay":100,"disableIfWarriorEdge":10},
        {"action":"keyTap","key":"c","delay":100},
    ]));
    game.press();
    assert_eq!(game.taps(100), ["b", "c"]);
    game.edge(8);
    game.press();
    assert!(game.taps(50).is_empty());
    game.edge(10);
    assert_eq!(game.taps(50), ["a", "c"]);
    game.edge(9);
    game.press();
    assert_eq!(game.taps(100), ["a", "b", "c"]);
}

#[test]
fn the_hit_shortens_the_cooldown_only_once() {
    let actions = json!([
        {"action":"keyTap","key":"x","delay":600,"fixedDelay":true,"enableIfSkillCooldown":"42","cooldownCorrector":5000},
        {"action":"keyTap","key":"y","delay":600,"fixedDelay":true,"disableIfSkillCooldown":"42"},
    ]);
    let after = |cooldown: u32, hit: Option<u32>| {
        let mut game = play(actions.clone());
        if cooldown > 0 {
            game.cooldown(FRENZY, cooldown);
        }
        game.stage(false, 1, SCYTHE, 1.);
        let mut taps = game.taps(300);
        if let Some(rest) = hit {
            game.cooldown(FRENZY, rest);
        }
        taps.extend(game.taps(400));
        taps
    };
    assert_eq!(after(0, None), ["y"], "ready");
    assert_eq!(after(9000, None), ["x"], "8.4 s left, still 3.4 s after the hit");
    assert!(after(5500, None).is_empty(), "the hit will make it ready");
    assert_eq!(after(9000, Some(3700)), ["x"], "the server's new time has the hit in it");
    assert_eq!(after(5500, Some(0)), ["y"], "the hit made it ready");
}

#[test]
fn an_item_waits_for_its_buff() {
    let actions = json!([
        {"action":"keyTap","key":"f3","waitForAbnormality":DEADLY,"disableIfAbnormality":70258},
        {"action":"keyTap","key":"f4","delay":50,"fixedDelay":true,"waitForAbnormality":DEADLY},
    ]);
    let mut game = play(actions);
    game.stage(true, 1, SCYTHE, 1.);
    assert!(game.taps(300).is_empty());
    // Predicted buffs, buffs of others and other buffs don't count.
    game.pass("S_ABNORMALITY_BEGIN", 4, json!({"target":ME,"id":DEADLY,"duration":60_000,"stacks":1}), true);
    game.game("S_ABNORMALITY_BEGIN", 4, json!({"target":9,"id":DEADLY,"duration":60_000,"stacks":1}));
    game.buff(5);
    assert!(game.taps(100).is_empty());
    game.buff(DEADLY);
    assert_eq!(game.taps(10), ["f3"]);
    assert_eq!(game.taps(50), ["f4"]);
    game.buff(DEADLY);
    assert!(game.taps(100).is_empty(), "once for each cast");
    // The buff is still there, but only a new one counts. A renewed one is new.
    game.press();
    assert!(game.taps(500).is_empty());
    game.press();
    game.game("S_ABNORMALITY_REFRESH", 2, json!({"target":ME,"id":DEADLY,"duration":60_000,"stacks":1}));
    assert_eq!(game.taps(100), ["f3", "f4"], "two presses are one item");
    game.press();
    assert!(game.taps(1001).is_empty());
    game.buff(DEADLY);
    assert!(game.taps(100).is_empty(), "too late");
    game.buff(70258);
    game.press();
    game.buff(DEADLY);
    assert_eq!(game.taps(100), ["f4"], "the brooch is still active");
    // It is gone again before the key is pressed.
    game.press();
    game.buff(DEADLY);
    game.taps(10);
    game.game("S_ABNORMALITY_END", 1, json!({"target":ME,"id":DEADLY}));
    assert!(game.taps(100).is_empty());
    game.press();
    game.game("S_CREATURE_LIFE", 3, json!({"gameId":ME,"alive":false}));
    game.buff(DEADLY);
    assert!(game.taps(100).is_empty(), "dead");
}

fn block() -> Value {
    json!([{"action":"keyTap","skill":"32","skillSubId":31,"delay":600,"enableIfAbnormality":100201}])
}

#[test]
fn a_block_follows_the_speed_of_the_server() {
    let play = |actions: Value| {
        let mut game = play(actions);
        game.buff(100201);
        game
    };
    let mut game = play(block());
    // The server is slower than the prediction.
    game.stage(true, 1, SCYTHE, 2.);
    assert!(game.taps(100).is_empty());
    game.stage(false, 7, SCYTHE, 1.5);
    assert!(game.taps(299).is_empty());
    assert_eq!(game.taps(1), ["l"]);
    // It is faster: the block doesn't come earlier.
    game.stage(true, 2, SCYTHE, 1.5);
    game.stage(false, 8, SCYTHE, 2.);
    assert!(game.taps(399).is_empty());
    assert_eq!(game.taps(1), ["l"]);
    // The late start of the part before doesn't say anything about this one.
    game.stage(true, 3, SCYTHE, 2.);
    game.stage(false, 9, SCYTHE - 1, 1.);
    assert_eq!(game.taps(300), ["l"]);
    // The next cast, or the end of this one, ends the block.
    game.stage(true, 4, SCYTHE, 2.);
    game.stage(true, 5, 180102, 2.);
    assert!(game.taps(400).is_empty());
    game.stage(true, 6, SCYTHE, 2.);
    game.end(true, 5, SCYTHE);
    game.taps(100);
    game.end(true, 6, SCYTHE);
    assert!(game.taps(400).is_empty());
    game.stage(true, 7, SCYTHE, 2.);
    game.stage(false, 10, SCYTHE, 1.);
    game.end(false, 10, SCYTHE);
    assert!(game.taps(700).is_empty());

    // The key of the block means the same, and a fixed time stays.
    let mut game = play(json!([{"action":"keyTap","key":"L","delay":600,"enableIfAbnormality":100201}]));
    game.stage(true, 1, SCYTHE, 2.);
    game.stage(false, 7, SCYTHE, 1.5);
    assert!(game.taps(399).is_empty());
    assert_eq!(game.taps(1), ["l"]);
    let mut game = play(json!([{"action":"keyTap","skill":32,"delay":600,"fixedDelay":true,"enableIfAbnormality":100201}]));
    game.stage(true, 1, SCYTHE, 2.);
    game.stage(false, 7, SCYTHE, 0.5);
    assert_eq!(game.taps(600), ["l"]);
}

#[test]
fn a_lost_click_is_made_again() {
    let start = || {
        let mut game = play(block());
        game.buff(100201);
        game.stage(true, 1, SCYTHE, 2.);
        assert_eq!(game.taps(300), ["l"]);
        game
    };
    let react = |game: &mut Game, down: bool| { game.pass("C_PRESS_SKILL", 4, json!({"skill":{"id":320100},"press":down}), false); };
    // The game noticed it.
    let mut game = start();
    react(&mut game, true);
    react(&mut game, false);
    assert!(game.taps(300).is_empty());
    // Only the release got through, as when another key is pressed in the same moment.
    let mut game = start();
    react(&mut game, false);
    assert!(game.taps(14).is_empty());
    assert_eq!(game.taps(1), ["l"]);
    react(&mut game, true);
    assert!(game.taps(300).is_empty());
    // Nothing got through. It gives up in the end.
    let mut game = start();
    assert_eq!(game.taps(1000), ["l"; 3]);
    // Never in the next skill, or once this one ended.
    let mut game = start();
    game.stage(true, 2, 180102, 1.);
    assert!(game.taps(300).is_empty());
    let mut game = start();
    game.end(true, 1, SCYTHE);
    assert!(game.taps(300).is_empty());
}

#[test]
fn the_servers_version_of_a_skill_can_cancel_a_block() {
    let play = |sub: Value| {
        let mut game = play(json!([{"action":"keyTap","skill":"32","skillSubId":sub,"delay":600,"enableIfAbnormality":100201}]));
        game.buff(100201);
        game.stage(true, 1, 410130, 2.);
        game.stage(false, 7, 410100, 1.);
        game
    };
    assert!(play(json!(30)).taps(700).is_empty());
    let mut both = play(json!([30, 0]));
    assert!(both.taps(599).is_empty());
    assert_eq!(both.taps(50), ["l"], "once, not again for the server's version");
}

#[test]
fn repeated_keys_stop_when_a_condition_does() {
    let mut game = play(json!([{"action":"keyRepeat","key":"f","duration":300,"interval":20,"delay":100,"stopOnNextCast":true,"disableIfWarriorEdge":10}]));
    game.edge(3);
    game.stage(true, 1, SCYTHE, 1.);
    game.taps(100);
    let alive = game.keys.repeats.lock().unwrap()[0].keep_alive.clone().unwrap();
    assert!(alive());
    game.edge(10);
    assert!(!alive());
    game.edge(4);
    assert!(alive());
    game.end(true, 1, SCYTHE);
    assert!(!alive());
}

#[test]
fn other_actions_are_planned_as_before() {
    let mut game = play(json!([
        {"action":"keyTap","key":"a","delay":100,"fixedDelay":true,"enableIfAbnormality":5},
        {"action":"keyTap","skill":"18","delay":100,"fixedDelay":true,"disableIfAbnormality":5},
    ]));
    game.stage(true, 1, SCYTHE, 1.);
    game.buff(5);
    game.stage(true, 2, 180102, 1.);
    game.end(true, 2, 180102);
    assert_eq!(game.taps(100), ["1"]);
}
