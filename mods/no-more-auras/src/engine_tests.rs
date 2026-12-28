//! What the original's own test asks for, with the same numbers.
use super::*;
#[path = "../../../native/tests/support/mod_rig.rs"]
mod rig;
use rig::{Rig, ME};

const BEGIN: &str = "S_ABNORMALITY_BEGIN";
const REFRESH: &str = "S_ABNORMALITY_REFRESH";
const END: &str = "S_ABNORMALITY_END";
const BONUSES: [u32; 10] = [18828, 18830, 18832, 18834, 18836, 18869, 18871, 18873, 18875, 18877];

/// The game's files, as far as the mod asks for them.
fn files(query: &str, question: &Value) -> Value {
    let effect = |id: u32, part: &str| json!({"name":"AbnormalityEffect","attributes":{"type":4,"value":"1.25","effectId":id,"effectPart":part}});
    let asked = &question["arguments"][0];
    if query.starts_with("/Abnormality/") {
        // The toolbox itself asks for all of them.
        if !asked.is_array() {
            return json!([]);
        }
        assert_eq!(question["children"], true);
        if asked.as_array().unwrap().contains(&json!(18827)) {
            return BONUSES.iter().map(|bonus| json!({"attributes":{"id":bonus-1},"children":[effect(50321, "FXCenter60")]})).collect();
        }
        return json!([
            {"attributes":{"id":100200},"children":[effect(21524001, "FXCenter55")]},
            {"attributes":{"id":100201},"children":[effect(21524001, "FXCenter55")]},
            {"attributes":{"id":100202,"loopEffectResource":"Test.Loop"}},
            {"attributes":{"id":100203},"children":[effect(21524001, "FXCenter55"), effect(55, "")]},
        ]);
    }
    if query == "/EffectData/Effect/" {
        return json!([{"attributes":{"id":1,"resource":"Test.Warrior_Stance"}},{"attributes":{"id":2,"resource":"Test.Other"}}]);
    }
    if query.starts_with("/EffectData/") {
        // A single one comes without a list.
        return if *asked == json!([50321]) {
            json!({"attributes":{"id":50321,"resource":"Test.Gear"}})
        } else if *asked == json!([21524001]) {
            json!([{"attributes":{"id":21524001,"resource":"Test.Glow"}}])
        } else {
            json!([])
        };
    }
    json!([])
}
struct Game {
    rig: Rig,
    this: Arc<Mod>,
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
fn unanswered(mode: &str) -> Game {
    let kept = Arc::new(Mutex::new(None));
    let keep = kept.clone();
    let rig = Rig::new(ID, "config.json", &json!({"version":2,"data":{"mode":mode,"stance":"on"}}), "warrior", &move |root, runtime, owner, dispatch, chat, clock, services| {
        let (port, this) = start(root, runtime, owner, dispatch, chat, clock, services)?;
        *keep.lock().unwrap() = Some(this);
        Ok(port)
    });
    let this = kept.lock().unwrap().take().unwrap();
    Game { rig, this }
}
fn play(mode: &str) -> Game {
    let mut game = unanswered(mode);
    game.answer(files);
    // Your own model has loaded.
    game.wait(LOADING_MS);
    game
}
impl Game {
    /// A buff packet. It must reach the game as it was sent.
    fn buff(&mut self, name: &str, id: u32, target: u64) {
        let version = match name {
            BEGIN => 4,
            REFRESH => 2,
            _ => 1,
        };
        for fake in [false, true] {
            let data = json!({"target":target,"source":3,"id":id,"duration":400000,"stacks":1});
            let fields = toolbox_plugin::host::packet::event(&mut self.rig.dispatch, name, version, &data).unwrap();
            let raw = self.rig.dispatch.write_packet_bytes(name, Some(version), &fields).unwrap();
            assert_eq!(self.rig.pass(name, version, data, fake).unwrap(), raw, "{name} {id}");
            if name != REFRESH {
                return;
            }
        }
    }
    fn appear(&mut self, target: u64, template: u32) {
        self.game("S_SPAWN_USER", 16, json!({"gameId":target,"templateId":template,"name":"PrivateName","icons":[100201, 12345]}));
    }
    fn leave(&mut self, target: u64) {
        self.game("S_DESPAWN_USER", 3, json!({"gameId":target}));
    }
    fn scene(&mut self, quick: bool) {
        self.game("S_LOAD_TOPO", 3, json!({"zone":7031,"quick":quick}));
    }
    fn arrive(&mut self) {
        self.game("S_SPAWN_ME", 3, json!({"gameId":ME,"alive":true}));
    }
    fn fight(&mut self, on: bool) {
        self.game("S_USER_STATUS", 3, json!({"gameId":ME,"status":u8::from(on)}));
    }
    /// How many removals wait.
    fn waiting(&self) -> usize {
        self.this.state.lock().unwrap().visuals.iter().flat_map(|visual| visual.pending.values()).map(Vec::len).sum()
    }
    fn removed(&mut self) -> Vec<(u64, String)> {
        let sent = self.sent(&[("S_REMOVE_EFFECT", 1)]);
        sent.into_iter()
            .map(|sent| {
                assert_eq!((sent.name.as_str(), sent.to_server), ("S_REMOVE_EFFECT", false));
                (sent.data["gameId"].as_u64().unwrap(), sent.data["name"].as_str().unwrap().to_owned())
            })
            .collect()
    }
    fn after(&mut self, ms: u64) -> Vec<(u64, String)> {
        self.wait(ms);
        let mut all = self.removed();
        all.sort();
        all
    }
    /// Goes on to just after the next round of the minute.
    fn round(&mut self) -> Vec<(u64, String)> {
        self.wait(MAINTENANCE_MS);
        self.removed()
    }
}
fn all(expected: &[(u64, &str)]) -> Vec<(u64, String)> {
    expected.iter().map(|(target, name)| (*target, (*name).to_owned())).collect()
}

#[test]
fn a_glow_goes_shortly_after_its_buff() {
    let mut game = play("self");
    // Unclear names, others, and the bonuses themselves do nothing.
    game.buff(BEGIN, 100203, ME);
    game.buff(BEGIN, 100201, 2);
    for id in [100297, 100298, 100299, 100296, 100204, 100302, 18828, 18869, 12345] {
        game.buff(BEGIN, id, ME);
    }
    assert_eq!(game.waiting(), 0);
    game.buff(BEGIN, 100201, ME);
    game.buff(REFRESH, 100201, ME);
    assert_eq!(game.waiting(), 1);
    assert!(game.after(119).is_empty());
    assert_eq!(game.after(1), all(&[(ME, "Test.Glow")]));
    assert!(game.after(5000).is_empty());
    game.buff(BEGIN, 100201, ME);
    game.buff(END, 100201, ME);
    assert!(game.after(200).is_empty());
    for bonus in BONUSES {
        game.buff(BEGIN, bonus - 1, ME);
        game.buff(REFRESH, bonus - 1, ME);
        assert_eq!(game.after(120), all(&[(ME, "Test.Gear")]));
        game.buff(END, bonus - 1, ME);
    }
    // The Hymn and the Drums share one glow, until both are gone.
    game.buff(BEGIN, 18827, ME);
    game.buff(BEGIN, 18868, ME);
    game.buff(BEGIN, 100201, ME);
    assert_eq!(game.waiting(), 2);
    game.buff(END, 18868, ME);
    assert_eq!(game.after(120), all(&[(ME, "Test.Gear"), (ME, "Test.Glow")]));
}

#[test]
fn commands_choose_whose_glow_is_hidden() {
    let mut game = play("all");
    game.buff(BEGIN, 100201, ME);
    game.buff(BEGIN, 18868, 2);
    assert_eq!(game.waiting(), 2);
    assert_eq!(game.say("auras stance off")[0], "Change your stance to see the glow again.");
    assert_eq!(game.waiting(), 1);
    assert_eq!(game.say("auras stance full"), ["auras stance on|off"]);
    assert_eq!(game.settings(ID).data()["stance"], "off");
    game.say("auras stance on");
    game.say("gearfx SELF");
    assert_eq!(game.after(120), all(&[(ME, "Test.Glow")]));
    game.say("auras others");
    assert_eq!(game.after(120), all(&[(2, "Test.Gear")]));
    let answer = game.say("auras off");
    assert_eq!(answer, ["Glow: nothing is hidden. Defensive stance: found (Test.Glow, Test.Loop), hidden 1 times. Hymn of Courage and War Drums: found (Test.Gear), hidden 1 times."]);
    game.buff(BEGIN, 100200, ME);
    assert_eq!(game.waiting(), 0);
    assert_eq!(game.settings(ID).data()["mode"], "off");
    assert!(game.say("auras nothing")[0].starts_with("auras all|self"));
    // The settings page does the same.
    game.settings(ID).change("mode", json!("all"), true).unwrap();
    assert_eq!(game.after(120).len(), 0, "the change is seen first");
    assert_eq!(game.after(120), all(&[(ME, "Test.Glow"), (2, "Test.Gear")]));
}

#[test]
fn known_glows_are_removed_again_while_a_model_loads() {
    let mut game = play("all");
    game.buff(BEGIN, 100201, ME);
    game.after(120);
    // The gear's aura can come while the next place loads.
    game.scene(false);
    game.buff(BEGIN, 18827, ME);
    game.after(120);
    game.arrive();
    for delay in [120, 680, 1400, 2600] {
        assert_eq!(game.after(delay).len(), 2, "{delay}");
    }
    assert!(game.after(5000).is_empty());
    game.scene(true);
    assert_eq!(game.waiting(), 2);
    game.after(120);
    game.buff(END, 100201, ME);
    assert_eq!(game.waiting(), 1);
    game.buff(END, 18827, ME);
    game.arrive();
    assert_eq!(game.waiting(), 0);
    game.buff(BEGIN, 100201, ME);
    game.after(120);
    game.game("S_INSTANT_MOVE", 3, json!({"gameId":ME}));
    assert_eq!(game.after(120), all(&[(ME, "Test.Glow")]));
}

#[test]
fn people_who_walk_in_lose_the_glow_once() {
    let mut game = play("all");
    game.appear(2, 11001);
    assert_eq!(game.waiting(), 2, "a Warrior can have both");
    game.buff(BEGIN, 100201, 2);
    assert_eq!(game.waiting(), 2, "the late buff takes over");
    assert_eq!(game.after(120), all(&[(2, "Test.Gear"), (2, "Test.Glow")]));
    assert_eq!(game.waiting(), 1);
    game.leave(2);
    assert_eq!(game.waiting(), 0);
    game.appear(3, 11002);
    assert_eq!(game.after(120), all(&[(3, "Test.Gear")]));
    // Nobody from the old place is addressed in the new one.
    game.buff(BEGIN, 18868, 3);
    game.scene(false);
    game.arrive();
    assert!(game.after(5000).is_empty());
    game.appear(2, 11001);
    game.after(120);
    game.buff(BEGIN, 100201, 2);
    game.after(5000);
    game.game("S_USER_EXTERNAL_CHANGE", 7, json!({"gameId":2}));
    assert_eq!(game.waiting(), 1);
    game.after(5000);
    game.game("S_SET_VISIBLE", 1, json!({"entity":2,"visible":true}));
    assert_eq!(game.waiting(), 2);
    game.game("S_SET_VISIBLE", 1, json!({"entity":9,"visible":true}));
    assert_eq!(game.waiting(), 2);
    game.say("auras self");
    game.appear(4, 11001);
    assert_eq!(game.waiting(), 0);
}

#[test]
fn every_minute_all_glows_go_again() {
    let mut game = play("self");
    for id in [100201, 18827, 18868] {
        game.buff(BEGIN, id, ME);
    }
    game.after(5000);
    assert_eq!(game.round(), all(&[(ME, "Test.Glow"), (ME, "Test.Gear")]));
    game.buff(END, 100201, ME);
    game.buff(END, 18827, ME);
    assert_eq!(game.round(), all(&[(ME, "Test.Gear")]));
    game.buff(END, 18868, ME);
    assert!(game.round().is_empty());
    // The effect itself starts again.
    for (target, effect) in [(ME, 50321), (ME, 12345), (77, 50321)] {
        game.game("S_PLAY_EFFECT", 1, json!({"gameId":target,"id":effect}));
    }
    assert_eq!(game.after(120), all(&[(ME, "Test.Gear")]));

    game.appear(2, 11001);
    game.appear(3, 11002);
    assert!(game.round().is_empty());
    game.say("auras others");
    game.appear(2, 11001);
    game.appear(3, 11002);
    assert_eq!(game.after(120), all(&[(2, "Test.Gear"), (2, "Test.Glow"), (3, "Test.Gear")]));
    assert!(game.after(5000).is_empty(), "no retries without a buff");
    assert_eq!(game.round(), all(&[(3, "Test.Gear"), (2, "Test.Glow"), (2, "Test.Gear")]));
    game.say("auras off");
    assert!(game.round().is_empty());
}

#[test]
fn a_crowd_is_done_in_small_groups() {
    let mut game = play("all");
    game.game("S_LOAD_TOPO", 3, json!({"zone":7031}));
    for target in 10..130 {
        game.appear(target, 11002);
    }
    assert_eq!((game.waiting(), game.round().len()), (0, 0), "not in the loading screen");
    game.arrive();
    assert_eq!(game.waiting(), 120);
    assert_eq!(game.after(120).len(), 120);
    // Up to the next minute.
    let mut first = Vec::new();
    while first.is_empty() {
        first = game.after(1000);
    }
    assert_eq!(first.len(), 6);
    game.leave(10);
    let mut seen: Vec<_> = first.into_iter().map(|(target, _)| target).collect();
    for _ in 1..20 {
        let next = game.after(250);
        assert!(next.len() <= 6);
        seen.extend(next.into_iter().map(|(target, _)| target));
    }
    seen.sort_unstable();
    assert_eq!(seen, (11..130).collect::<Vec<_>>());
    assert!(game.this.state.lock().unwrap().batch.is_none());
    // The first six left, so the next ones are up first, but not before their own minute is over.
    for target in 124..130 {
        game.leave(target);
    }
    assert!(game.after(60_000 - 19 * 250 + 249).is_empty());
    let next = game.after(1);
    assert_eq!(next.iter().map(|(target, _)| *target).collect::<Vec<_>>(), (118..124).collect::<Vec<_>>());
    // Combat drops the rest.
    game.fight(true);
    assert!(game.this.state.lock().unwrap().batch.is_none());
}

#[test]
fn combat_pauses_everything() {
    let mut game = play("all");
    game.appear(2, 11001);
    game.buff(BEGIN, 100201, ME);
    assert!(game.waiting() > 1);
    game.fight(true);
    assert_eq!(game.waiting(), 0);
    assert!(game.this.state.lock().unwrap().hooks.is_empty());
    assert!(game.say("auras")[0].starts_with("Paused until combat ends. "));
    game.leave(2);
    game.appear(3, 11002);
    game.game("S_USER_EXTERNAL_CHANGE", 7, json!({"gameId":3}));
    game.game("S_PLAY_EFFECT", 1, json!({"gameId":ME,"id":50321}));
    game.buff(BEGIN, 18868, 3);
    game.buff(END, 100201, ME);
    game.buff(BEGIN, 18835, ME);
    game.say("auras stance off");
    game.say("auras all");
    assert_eq!((game.waiting(), game.round().len()), (0, 0));
    game.fight(false);
    assert_eq!(game.after(120), all(&[(ME, "Test.Gear"), (3, "Test.Gear")]));
    // A new place in combat forgets everyone.
    game.fight(true);
    game.scene(false);
    game.fight(false);
    assert_eq!(game.after(120), all(&[(ME, "Test.Gear")]));
    game.game("S_RETURN_TO_LOBBY", 1, json!({}));
    assert!(game.this.state.lock().unwrap().world_hooks.is_empty());
}

#[test]
fn names_that_come_late_still_count() {
    let mut game = unanswered("all");
    game.appear(2, 11001);
    game.buff(BEGIN, 18827, 2);
    assert_eq!(game.waiting(), 0);
    assert!(game.say("auras")[0].contains("Defensive stance: reading the game's files."));
    game.answer(files);
    assert_eq!(game.waiting(), 2);

    let mut game = unanswered("all");
    game.fight(true);
    game.appear(2, 11001);
    game.appear(3, 11002);
    game.answer(files);
    assert_eq!(game.waiting(), 0);
    game.fight(false);
    assert_eq!(game.waiting(), 3);

    // The game's files have nothing.
    let mut game = unanswered("all");
    game.answer(|_, _| json!([]));
    game.buff(BEGIN, 18827, ME);
    assert_eq!(game.waiting(), 0);
    assert!(game.say("auras")[0].contains("don't name one glow for it. Type \"auras debug\""));
}

#[test]
fn a_recording_has_no_names_or_numbers_of_others() {
    let mut game = play("all");
    assert!(game.say("auras debug")[0].starts_with("Recording for 60 seconds."));
    assert_eq!(game.say("auras debug"), ["Already recording. Type \"auras stop\" to finish."]);
    game.buff(BEGIN, 18872, ME);
    game.buff(BEGIN, 12345, 2);
    game.game("S_PLAY_EFFECT", 1, json!({"gameId":ME,"id":777}));
    game.scene(false);
    game.arrive();
    game.appear(123456789, 11001);
    game.buff(BEGIN, 100201, 123456789);
    game.answer(files);
    let answer = game.say("auras stop").remove(0);
    let file = answer.strip_prefix("Saved as ").unwrap();
    let text = std::fs::read_to_string(game.root.path().join(file)).unwrap();
    let log: Value = serde_json::from_str(&text).unwrap();
    assert!(!log["events"].to_string().contains("PrivateName") && !log["events"].to_string().contains("123456789"));
    let events = log["events"].as_array().unwrap();
    let names: Vec<_> = events.iter().map(|event| event["event"].as_str().unwrap()).filter(|name| *name != "S_REMOVE_EFFECT").collect();
    assert_eq!(names, ["equipment", BEGIN, "S_PLAY_EFFECT", "S_LOAD_TOPO", "S_SPAWN_ME", "S_SPAWN_USER", BEGIN]);
    let user = events.iter().find(|event| event["event"] == "S_SPAWN_USER").unwrap();
    assert_eq!((&user["auraIcons"], &user["player"], &user["warrior"]), (&json!([100201]), &json!(1), &json!(true)));
    assert_eq!((&events[1]["duration"], &events[2]["id"]), (&json!(400000), &json!(777)));
    assert_eq!(log["effectCandidates"], json!([{"id":1,"resource":"Test.Warrior_Stance"}]));
    assert_eq!((&log["effectCount"], &log["stanceVisual"]["sharedName"]), (&json!(2), &json!("Test.Glow")));
    // What this version of the game doesn't have.
    let missing: Vec<_> = log["missing"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(!missing.contains(&"S_ABNORMALITY_BEGIN") && !missing.contains(&"S_SPAWN_USER") && !missing.contains(&"Abnormality/Abnormal"), "{missing:?}");

    game.wait(1);
    assert_eq!(game.say("auras stop"), ["Nothing is being recorded."]);
    let saved = |game: &Game| std::fs::read_dir(&game.this.folder).unwrap().count();
    game.say("auras debug");
    game.fight(true);
    assert_eq!(saved(&game), 2, "combat ends and saves it");
    assert_eq!(game.say("auras debug"), ["The recording can start after combat."]);
    game.fight(false);
    game.wait(1);
    game.say("auras debug");
    game.wait(60_000);
    assert!(game.heard()[0].starts_with("Saved as "));
    assert_eq!(saved(&game), 3);
}
