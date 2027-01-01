use super::*;
use toolbox_native::{
    chat::Chat, client_data::ClientData, game::GameState, game_model::Model, library_state::Library, ping::Ping,
    plugins::host, ports::Millis, query::Broker, runtime::{Runtime, Scope}, settings::Settings,
};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};
use toolbox_core::{Dispatch, PaddingTable, ProtocolCatalog};

struct Sandbox {
    dispatch: Dispatch,
    actor: Arc<Ngsp>,
    library: Arc<Library>,
    runtime: Runtime,
    time: Arc<AtomicU64>,
    _directory: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Option<Self> {
        Self::with_ping(50.0, 10.0)
    }

    fn with_ping(ping_ms: f64, jitter_ms: f64) -> Option<Self> {
        let folder = tempfile::tempdir().unwrap();
        let profile = toolbox_native::test_env::release_dir()?;
        let catalog = ProtocolCatalog::load(&profile.join("data"), "pc", 100).unwrap();
        let mut dispatch = Dispatch::new(
            Arc::new(catalog),
            Arc::new(PaddingTable::default()),
            376012,
            100,
            2,
            "pc",
            false,
        );
        let mut runtime = Runtime::default();
        let time = Arc::new(AtomicU64::new(1000));
        let wall = time.clone();
        let clock: Millis = Arc::new(move || wall.load(Ordering::Relaxed));
        runtime.set_clock(clock.clone());
        let core = runtime.load("ngsp-test-core", Scope::Network(1)).unwrap();
        let owner = runtime.load("ngsp_100", Scope::Network(1)).unwrap();
        let game =
            GameState::install(&mut runtime, &core, &mut dispatch, Arc::new(Instant::now)).unwrap();
        let library = Library::install(&mut runtime, &core, &mut dispatch, clock.clone()).unwrap();
        let request = Arc::new(Mutex::new(Value::Null));
        let sent = request.clone();
        let broker = Broker::new(
            Arc::new(move |_, _, payload| {
                *sent.lock().unwrap() = payload;
                Ok(())
            }),
            clock.clone(),
        );
        let data = ClientData::start(1, 100, broker.clone()).unwrap();
        for rows in [
            json!([
                {"attributes":{"id":10101,"class":"warrior","race":"human","gender":"male"}},
                {"attributes":{"id":10102,"class":"lancer","race":"human","gender":"male"}},
                {"attributes":{"id":10104,"class":"berserker","race":"human","gender":"male"}},
                {"attributes":{"id":10107,"class":"priest","race":"human","gender":"male"}},
                {"attributes":{"id":10507,"class":"priest","race":"aman","gender":"male"}},
                {"attributes":{"id":11007,"class":"priest","race":"popori","gender":"female"}},
                {"attributes":{"id":10108,"class":"elementalist","race":"human","gender":"male"}},
                {"attributes":{"id":10111,"class":"fighter","race":"human","gender":"male"}},
                {"attributes":{"id":10211,"class":"fighter","race":"human","gender":"female"}},
                {"attributes":{"id":10911,"class":"fighter","race":"popori","gender":"male"}},
                {"attributes":{"id":11011,"class":"fighter","race":"popori","gender":"female"}}
            ]),
            json!([]),
            json!([]),
            json!([]),
            json!([]),
            json!([]),
            json!([]),
        ] {
            let id = request.lock().unwrap()["id"].clone();
            broker
                .receive(1, json!({"id":id,"success":true,"data":rows}))
                .unwrap();
            data.poll().unwrap();
        }
        let model =
            Model::install(data, &mut runtime, &core, &mut dispatch, clock.clone()).unwrap();
        for feature in ["me.abnormalities", "inventory", "party", "glyphs", "talents"] {
            model.initialize(&mut dispatch, feature).unwrap();
        }
        let ping = Ping::prediction_fixture(
            library.clone(),
            runtime.clone(),
            core,
            clock.clone(),
            ping_ms,
            jitter_ms,
        );
        let chat = Chat::install(
            &mut runtime,
            &mut dispatch,
            Settings::load(&folder.path().join("command.json"), "command").unwrap(),
            "eme",
            "live",
        )
        .unwrap();
        let actor = Arc::new(Ngsp {
            rules: Rules::load().unwrap(),
            game,
            library: library.clone(),
            model: host::game_model(&model),
            ping,
            settings: Settings::load(&folder.path().join("ngsp.json"), "ngsp_100").unwrap(),
            replay: Arc::default(),
            log: log::Log::new(folder.path().join("logs")),
            counts: Mutex::default(),
            items: items::Items::default(),
            diagnostics: diagnostics::Diagnostics::new(folder.path().join("diagnostics")),
            session: Mutex::new(Session::default()),
            owner,
            runtime: host::runtime(&runtime),
            clock,
        });
        actor
            .install_hooks(&mut host::runtime(&runtime), &mut dispatch, chat)
            .unwrap();
        let mut sandbox = Self {
            dispatch,
            actor,
            library,
            runtime,
            time,
            _directory: folder,
        };
        sandbox.packet(
            "S_LOGIN",
            14,
            json!({"gameId":111, "templateId":10101,"alive":true,"name":"Fixture"}),
            false,
        );
        sandbox.packet(
            "S_SPAWN_ME",
            3,
            json!({"gameId":111,"alive":true,"loc":{"x":500,"y":600,"z":700}}),
            false,
        );
        sandbox.library.seed_guide_reference(
            json!({
                "gameId":111,"templateId":10101,"job":0,"alive":true,
                "inven":{"weapon":true},"attackSpeed":120,"attackSpeedBonus":30,"stamina":100
            }),
            json!({"gameId":222}),
        );
        sandbox.dispatch.emitted_packets.clear();
        Some(sandbox)
    }

    fn packet(
        &mut self,
        name: &str,
        version: u32,
        data: Value,
        fake: bool,
    ) -> (Vec<u8>, Option<Vec<u8>>) {
        let event = toolbox_native::packet::event(&mut self.dispatch, name, version, &data).unwrap();
        let input = self
            .dispatch
            .write_packet_bytes(name, Some(version), &event)
            .unwrap();
        let output = self
            .dispatch
            .handle(input.clone(), name.starts_with("S_"), fake)
            .unwrap();
        assert!(
            self.runtime.errors().is_empty(),
            "{:?}",
            self.runtime.errors()
        );
        assert!(
            self.dispatch.hook_errors.is_empty(),
            "{:?}",
            self.dispatch.hook_errors
        );
        (input, output)
    }

    fn start(&mut self, fake: bool) {
        let (sent, forwarded) = self.packet(
            "C_START_SKILL",
            7,
            json!({
                "skill":10100, "loc":{"x":500,"y":600,"z":700}, "w":0
            }),
            fake,
        );
        assert_eq!(forwarded, Some(sent));
    }

    #[track_caller]
    fn received(&mut self, name: &str, version: u32) -> Packet {
        let packets = std::mem::take(&mut self.dispatch.emitted_packets);
        assert!(packets.iter().all(|packet| !packet.outgoing));
        let opcode = self.dispatch.opcode_for_name(name).unwrap();
        let mut matching = packets.into_iter().filter(|packet| packet.opcode == opcode);
        let emitted = matching.next().expect("Expected NGSP client packet");
        assert!(matching.next().is_none());
        self.dispatch
            .parse_packet(name, Some(version), &emitted.data)
            .unwrap()
    }

    fn stage(&mut self, id: u32, stage: u32, skill: u32) -> (Vec<u8>, Option<Vec<u8>>) {
        self.packet(
            STAGE.0,
            STAGE.1,
            json!({
                "skill":skill, "gameId":111, "templateId":10101, "id":id, "stage":stage,
                "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
                "speed":1.25, "projectileSpeed":1.25, "effectScale":1.0, "animSeq":[]
            }),
            false,
        )
    }
}

impl Sandbox {
    /// Lets time pass and gives back what NGSP sent, in short.
    fn wait(&mut self, ms: u64) -> Vec<String> {
        for _ in 0..ms {
            let now = self.time.fetch_add(1, Ordering::Relaxed) + 1;
            self.runtime.clone().advance(&mut self.dispatch, now).unwrap();
        }
        self.shown()
    }

    fn shown(&mut self) -> Vec<String> {
        let packets = std::mem::take(&mut self.dispatch.emitted_packets);
        packets.into_iter().filter_map(|packet| {
            let name = self.dispatch.name_for_opcode(packet.opcode).unwrap().to_owned();
            if matches!(
                name.as_str(),
                "S_JOIN_PRIVATE_CHANNEL" | "S_ABNORMALITY_BEGIN" | "S_ABNORMALITY_END"
            ) {
                return None;
            }
            if matches!(name.as_str(), "S_INSTANT_DASH" | "S_INSTANT_MOVE") {
                let fields = self.dispatch.parse_packet(&name, Some(3), &packet.data).unwrap();
                let F::Vec3(loc) = fields["loc"] else { panic!() };
                let target = integer(&fields, "target").map_or(String::new(), |target| format!(" target {target}"));
                return Some(format!("{name} {:.0} {:.0} {:.0}{target}", loc.x, loc.y, loc.z));
            }
            let version = match name.as_str() {
                "S_ACTION_STAGE" => 9,
                "S_ACTION_END" => 5,
                "S_CANNOT_START_SKILL" => 4,
                "S_CONNECT_SKILL_ARROW" => 3,
                "S_CAN_LOCKON_TARGET" => 3,
                "C_START_SKILL" | "C_START_TARGETED_SKILL" => 7,
                "C_PRESS_SKILL" => 4,
                name => panic!("{name}"),
            };
            let fields = self.dispatch.parse_packet(&name, Some(version), &packet.data).unwrap();
            let id = skill(&fields).unwrap().id;
            Some(match name.as_str() {
                "S_ACTION_STAGE" => format!("play {id} part {}", integer(&fields, "stage").unwrap()),
                "S_ACTION_END" => format!("end {id} type {}", toolbox_native::game_model::value(&fields["type"])),
                "S_CAN_LOCKON_TARGET" => format!(
                    "lock {id} target {} ok {}",
                    integer(&fields, "target").unwrap(),
                    fields["success"] == F::Bool(true)
                ),
                name => format!("{name} {id}"),
            })
        }).collect()
    }

    /// Presses a skill; whether the server gets the press.
    fn press(&mut self, skill: u32) -> bool {
        let data = json!({"skill":skill, "loc":{"x":500,"y":600,"z":700}, "w":0});
        self.packet("C_START_SKILL", 7, data, false).1.is_some()
    }

    fn wait_for_end(&mut self, distance: f64) {
        let now = self.time.fetch_add(1, Ordering::Relaxed) + 1;
        self.runtime.clone().advance(&mut self.dispatch, now).unwrap();
        let chat = self.dispatch.opcode_for_name("S_JOIN_PRIVATE_CHANNEL");
        self.dispatch.emitted_packets.retain(|packet| Some(packet.opcode) != chat);
        let end = self.received(END.0, END.1);
        let F::Vec3(loc) = end["loc"] else { panic!() };
        assert!((loc.x - 500.0 - distance).abs() < 0.01 && loc.y == 600.0, "{loc:?}");
        assert_eq!(end["type"], F::Int32(0));
    }

    fn server_end(&mut self, id: u32, skill: u32, reason: i32) -> bool {
        let end = json!({"id":id,"gameId":111,"templateId":10101,"type":reason,"skill":skill,"loc":{"x":550,"y":650,"z":750},"w":0});
        self.packet(END.0, END.1, end, false).1.is_some()
    }
}

#[test]
fn a_skill_is_played_to_its_end_and_the_servers_packets_change_nothing() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    sandbox.start(true);
    assert!(sandbox.dispatch.emitted_packets.is_empty());
    sandbox.start(false);
    let shown = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(integer(&shown, "id"), Some(u64::from(FIRST_LOCAL_ID)));
    assert_eq!(shown["speed"], F::Float(1.25));
    assert!(sandbox.stage(42, 0, 10100).1.is_none());
    // 566.4 at a speed of 1.25.
    assert!(sandbox.wait(453).is_empty(), "Answered, so it isn't sent again");
    sandbox.wait_for_end(47.534);
    assert!(!sandbox.server_end(42, 10100, 0));
    assert!(sandbox.shown().is_empty());
}

#[test]
fn a_skill_that_is_turned_off_is_left_to_the_server() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    fn off(sandbox: &Sandbox, skills: Value) {
        sandbox.actor.settings.change(crate::SKILLS_OFF, skills, true).unwrap();
    }
    // Another class's list changes nothing.
    off(&sandbox, json!({"Lancer":[1]}));
    assert!(sandbox.press(10100));
    assert_eq!(sandbox.shown(), ["play 10100 part 0"]);
    // Turned off while it plays, it still ends as usual.
    off(&sandbox, json!({"Warrior":[1,28]}));
    assert!(sandbox.stage(42, 0, 10100).1.is_none());
    assert!(sandbox.wait(453).is_empty());
    sandbox.wait_for_end(47.534);
    assert!(!sandbox.server_end(42, 10100, 0));
    // From the next press on, everything about it comes from the server.
    assert!(sandbox.press(10100));
    assert!(sandbox.wait(300).is_empty());
    assert!(sandbox.stage(43, 0, 10100).1.is_some());
    assert!(sandbox.server_end(43, 10100, 0));
    // Its other versions are off as well, and the other skills are not.
    assert!(sandbox.press(110100));
    assert_eq!(sandbox.shown(), ["play 110100 part 0"]);
    sandbox.stage(44, 0, 110100);
    sandbox.wait(20);
    assert!(sandbox.press(280100));
    assert!(sandbox.shown().is_empty());
    assert!(sandbox.stage(45, 0, 280130).1.is_some());
    off(&sandbox, json!({}));
    sandbox.actor.reset(&mut sandbox.dispatch, false, true).unwrap();
    sandbox.shown();
    assert!(sandbox.press(280100));
    assert_eq!(sandbox.shown(), ["play 280100 part 0"]);
}

#[test]
fn the_next_skill_starts_before_the_server_ended_the_last_one() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    assert!(sandbox.press(110100));
    assert_eq!(sandbox.shown(), ["play 110100 part 0"]);
    sandbox.stage(42, 0, 110100);
    sandbox.wait(20);
    // After skill 11, skill 28 is its version 30.
    assert!(sandbox.press(280100));
    assert_eq!(sandbox.shown(), ["end 110100 type 4", "play 280130 part 0"]);
    // Now the server's late packets for both.
    assert!(!sandbox.server_end(42, 110100, 4));
    assert!(sandbox.stage(43, 0, 280130).1.is_none());
    assert!(sandbox.shown().is_empty());
    // Alone it stays the normal one.
    sandbox.actor.reset(&mut sandbox.dispatch, false, true).unwrap();
    sandbox.shown();
    sandbox.press(280100);
    assert_eq!(sandbox.shown(), ["play 280100 part 0"]);
}

#[test]
fn a_skill_that_cannot_be_stopped_yet_holds_the_next_press_back() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    sandbox.press(10100);
    sandbox.shown();
    sandbox.stage(42, 0, 10100);
    assert!(!sandbox.press(10100), "The server doesn't get it");
    assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 10100"]);
    assert_eq!(sandbox.wait(454), ["end 10100 type 0"]);
    // The server hasn't ended it yet, but here it is over.
    assert!(sandbox.press(10100));
    assert_eq!(sandbox.shown(), ["play 10100 part 0"]);
}

#[test]
fn a_press_is_sent_again_until_the_server_answers() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let reject = |sandbox: &mut Sandbox| {
        sandbox.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":0,"id":10100}}), false).1.is_some()
    };
    sandbox.press(10100);
    sandbox.shown();
    assert!(!reject(&mut sandbox), "It may still be taken");
    assert_eq!(sandbox.wait(60), ["C_START_SKILL 10100", "C_START_SKILL 10100"]);
    assert!(sandbox.stage(42, 0, 10100).1.is_none());
    assert!(!reject(&mut sandbox) && !reject(&mut sandbox) && !reject(&mut sandbox));
    assert_eq!(sandbox.shown(), [""; 0]);
    assert_eq!(sandbox.wait(394), ["end 10100 type 0"]);

    // Refused as often as it was sent.
    sandbox.press(10100);
    sandbox.wait(60);
    assert!(!reject(&mut sandbox) && !reject(&mut sandbox));
    assert!(sandbox.shown().is_empty());
    reject(&mut sandbox);
    assert_eq!(sandbox.shown(), ["end 10100 type 99"]);
}

#[test]
fn what_the_server_plays_on_its_own_is_always_shown() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    // Nothing was pressed.
    assert!(sandbox.stage(41, 0, 10100).1.is_some());
    assert!(sandbox.stage(41, 1, 10100).1.is_some());
    assert!(sandbox.server_end(41, 10100, 0));
    // Something else than what is played: a dash.
    sandbox.press(10100);
    sandbox.shown();
    assert!(sandbox.stage(43, 0, 160100).1.is_some());
    assert_eq!(sandbox.shown(), ["end 10100 type 6"]);
    // Going on out of it ends it here, and its end from the server comes too late.
    assert!(sandbox.press(10100));
    assert_eq!(sandbox.shown()[0], "end 160100 type 6");
    assert!(!sandbox.server_end(43, 160100, 6));
}

#[test]
fn a_skill_pressed_right_after_a_dash_is_shown_when_the_server_gets_to_it() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    // The dash is the server's to play. Its answer comes after the next press.
    assert!(sandbox.press(160100));
    sandbox.wait(20);
    assert!(sandbox.press(10100));
    assert_eq!(sandbox.shown(), ["play 10100 part 0"]);
    assert!(sandbox.stage(43, 0, 160100).1.is_some());
    assert_eq!(sandbox.shown(), ["end 10100 type 6"]);
    assert!(sandbox.server_end(43, 160100, 6));
    assert!(sandbox.stage(44, 0, 10100).1.is_some());
    assert!(sandbox.server_end(44, 10100, 0));
    assert!(sandbox.shown().is_empty());
}

#[test]
fn a_buff_of_the_last_skill_counts_for_the_next_before_the_server_gives_it() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let actor = sandbox.actor.clone();
    let mut session = actor.session.lock().unwrap();
    let rule = json!({"104110":2000});
    actor.gain(&mut session.play, &rule, 1.0);
    assert!(actor.has(&session.play, 104110));
    actor.lose(&mut session.play, &json!([104110]));
    assert!(!actor.has(&session.play, 104110));
    actor.gain(&mut session.play, &rule, 1.0);
    drop(session);
    sandbox.press(280100);
    assert_eq!(sandbox.shown(), ["play 280130 part 0"]);
}

#[test]
fn being_hit_dying_and_loading_end_the_skill() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    sandbox.press(10100);
    sandbox.shown();
    sandbox.packet("S_CREATURE_LIFE", 3, json!({"gameId":111,"alive":false,"loc":{"x":1,"y":2,"z":3}}), false);
    assert_eq!(sandbox.shown(), ["end 10100 type 23"]);
    sandbox.packet("S_CREATURE_LIFE", 3, json!({"gameId":111,"alive":true,"loc":{"x":1,"y":2,"z":3}}), false);
    sandbox.press(10100);
    sandbox.shown();
    sandbox.packet("S_EACH_SKILL_RESULT", 14, json!({"target":111,"reaction":{"enable":true,"id":77,"skill":{"type":2,"id":1010102},"loc":{"x":1,"y":2,"z":3},"w":0}}), false);
    assert_eq!(sandbox.shown(), ["end 10100 type 9"]);
    assert!(sandbox.wait(1000).is_empty(), "Nothing is left over");
}

#[test]
fn cooldowns_count_as_they_are_shown_and_a_missing_answer_ends_the_skill() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let data = json!({"skill":10100,"cooldown":100});
    let (_, packet) = sandbox.packet("S_START_COOLTIME_SKILL", 3, data, false);
    let packet = sandbox.dispatch.parse_packet("S_START_COOLTIME_SKILL", Some(3), &packet.unwrap()).unwrap();
    assert_eq!(integer(&packet, "cooldown"), Some(50));
    sandbox.wait(49);
    assert!(!sandbox.press(10100));
    assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 10100"]);
    sandbox.wait(1);
    assert!(sandbox.press(10100));
    sandbox.shown();
    assert_eq!(sandbox.wait(400).last().unwrap(), "end 10100 type 99");
    // Later the server's own animation is shown.
    assert!(sandbox.stage(50, 0, 10100).1.is_some());
}

#[test]
fn a_raised_base_attack_speed_plays_skills_as_fast_as_the_server() {
    // Recorded: attack speed, bonus, skill and the server's speed for it.
    for (job, speed, bonus, id, real) in [
        (1, 100, 87, 251000, 1.87),
        (1, 105, 39, 251000, 1.44),
        (1, 105, 73, 251000, 1.78),
        (1, 105, 82, 181100, 1.87),
        (3, 95, 86, 101100, 2.011),
        // A Priest: 105 at first, 110 now.
        (6, 110, 60, 423120, 1.619),
        (6, 110, 60, 430100, 1.619),
        (6, 110, 60, 401010, 1.619),
        (6, 110, 60, 111101, 1.619),
        (6, 110, 73, 423130, 1.743),
        (6, 110, 73, 401020, 1.743),
        (6, 110, 73, 271120, 1.743),
        (6, 110, 73, 161120, 1.743),
        (6, 110, 73, 111102, 1.743),
    ] {
        let Some(mut sandbox) = Sandbox::new() else { return; };
        let template = 10101 + job;
        let login = json!({"gameId":111,"templateId":template,"alive":true,"name":"Fixture"});
        sandbox.packet("S_LOGIN", 14, login, false);
        sandbox.packet("S_SPAWN_ME", 3, json!({"gameId":111,"alive":true}), false);
        sandbox.library.seed_guide_reference(
            json!({
                "gameId":111,"templateId":template,"job":job,"alive":true,
                "inven":{"weapon":true},"attackSpeed":speed,"attackSpeedBonus":bonus,"stamina":1000
            }),
            json!({"gameId":222}),
        );
        sandbox.dispatch.emitted_packets.clear();
        sandbox.packet("C_START_SKILL", 7, json!({"skill":id}), false);
        let shown = sandbox.received(STAGE.0, STAGE.1);
        let F::Float(shown) = shown["speed"] else { panic!() };
        assert!((f64::from(shown) - real).abs() < 0.01, "{speed}+{bonus} {id}: {shown} for {real}");
    }
}

#[test]
fn a_recording_shows_what_ngsp_played_and_what_the_server_sent() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let folder = sandbox._directory.path().join("logs");
    let actor = sandbox.actor.clone();
    // Off by default: nothing is kept and no file is made.
    sandbox.start(false);
    let mut stage = toolbox_native::game_model::packet(&sandbox.received(STAGE.0, STAGE.1));
    assert!(actor.save_log("empty").contains("Nothing is recorded"));
    assert!(!folder.exists());
    actor.reset(&mut sandbox.dispatch, false, true).unwrap();
    sandbox.dispatch.emitted_packets.clear();

    assert!(actor.toggle_log(&mut sandbox.dispatch).unwrap());
    sandbox.start(false);
    sandbox.received(STAGE.0, STAGE.1);
    stage["id"] = json!(42);
    stage["speed"] = json!(3.0);
    sandbox.packet(STAGE.0, STAGE.1, Value::Object(stage), false);
    // Another player's skill is not written down.
    let other = json!({"gameId":999,"id":7,"skill":{"id":77777,"type":1},"speed":1.0});
    sandbox.packet(STAGE.0, STAGE.1, other, false);
    assert!(!actor.toggle_log(&mut sandbox.dispatch).unwrap());
    sandbox.packet("C_CANCEL_SKILL", 3, json!({"skill":55555,"type":1}), false);

    for bad in ["../outside", "con", "a:b"] {
        assert!(actor.save_log(bad).contains("simple file name"), "{bad}");
    }
    assert_eq!(actor.save_log(" my fight "), "Saved to modules/ngsp_100/logs/my fight.txt");
    let text = std::fs::read_to_string(folder.join("my fight.txt")).unwrap();
    println!("{text}");
    for part in [
        "character template:10101 class:0 attackSpeed:120 attackSpeedBonus:30",
        "[C_START_SKILL] R-> skill:10100",
        "played skill:10100 speed:",
        "[S_ACTION_STAGE] <-R skill:10100 stage:0 speed:3 ",
        "matched skill:10100",
    ] {
        assert!(text.contains(part), "{part}");
    }
    assert!(!text.contains("77777") && !text.contains("55555"));

    // A new recording starts empty.
    actor.toggle_log(&mut sandbox.dispatch).unwrap();
    actor.save_log("next");
    let next = std::fs::read_to_string(folder.join("next.txt")).unwrap();
    assert_eq!(next.lines().count(), 1, "{next}");
}

#[test]
fn healers_are_not_reminded_of_bravery() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    sandbox.actor.settings.change("notifications", json!(true), true).unwrap();
    let mut now = 10_000;
    let mut wait = |sandbox: &mut Sandbox, time: u64| {
        now += time;
        sandbox.time.store(now, Ordering::Relaxed);
        let mut runtime = sandbox.runtime.clone();
        runtime.advance(&mut sandbox.dispatch, now).unwrap();
    };
    // Chat messages are held back for a moment after the first login.
    wait(&mut sandbox, 0);
    wait(&mut sandbox, 2000);
    for (job, bravery) in [(0, true), (6, false), (7, false), (1, true)] {
        let template = 10101 + job;
        sandbox.packet(
            "S_LOGIN",
            14,
            json!({"gameId":111,"templateId":template,"alive":true,"name":"Fixture"}),
            false,
        );
        sandbox.packet("S_SPAWN_ME", 3, json!({"gameId":111,"alive":true}), false);
        sandbox.library.seed_guide_reference(
            json!({
                "gameId":111,"templateId":template,"job":job,"alive":true,"level":70,
                "inCombat":true,"inven":{"weapon":true}
            }),
            json!({"gameId":222}),
        );
        sandbox.actor.session.lock().unwrap().zone = Some(2100);
        sandbox.dispatch.emitted_packets.clear();
        wait(&mut sandbox, 12_000);
        let chat = sandbox.dispatch.opcode_for_name("S_PRIVATE_CHAT").unwrap();
        let told: Vec<_> = std::mem::take(&mut sandbox.dispatch.emitted_packets)
            .iter()
            .filter(|packet| packet.opcode == chat)
            .map(|packet| {
                let event = sandbox.dispatch.parse_packet("S_PRIVATE_CHAT", Some(1), &packet.data);
                event.unwrap()["message"].clone()
            })
            .collect();
        for (message, expected) in [
            ("[NGSP] Missing nostrum", true),
            ("[NGSP] Missing bravery/cane", bravery),
            ("[NGSP] Missing nocts", true),
        ] {
            assert_eq!(told.contains(&F::String(message.into())), expected, "{job}: {told:?}");
        }
    }
}

#[test]
fn settings_page_changes_apply_to_the_next_packet() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    // The same call the settings page makes while Toolbox runs.
    fn set(sandbox: &Sandbox, key: &str, value: Value) {
        sandbox.actor.settings.change(key, value, true).unwrap();
    }
    fn seen(sandbox: &mut Sandbox, name: &str, version: u32, data: Value, field: &str) -> F {
        let (_, output) = sandbox.packet(name, version, data, false);
        sandbox
            .dispatch
            .parse_packet(name, Some(version), &output.unwrap())
            .unwrap()[field]
            .clone()
    }
    fn cooldown(sandbox: &mut Sandbox) -> u64 {
        let data = json!({"skill":20100,"cooldown":100});
        let value = seen(sandbox, "S_START_COOLTIME_SKILL", 3, data, "cooldown");
        value.as_u64().or_else(|| toolbox_native::game_model::value(&value).as_u64()).unwrap()
    }
    fn turn(sandbox: &mut Sandbox) -> F {
        seen(sandbox, "S_CREATURE_ROTATE", 2, json!({"gameId":333,"w":0,"time":300}), "time")
    }
    fn projectile(sandbox: &mut Sandbox) -> bool {
        let data = json!({"gameId":222,"id":9,"skill":10100,"distance":1000,"speed":2000});
        seen(sandbox, "S_START_USER_PROJECTILE", 9, data, "speed") != F::Float(2000.0)
    }
    assert_eq!(cooldown(&mut sandbox), 50);
    set(&sandbox, "advancedCooldowns", json!(false));
    assert_eq!(cooldown(&mut sandbox), 100);
    set(&sandbox, "advancedCooldowns", json!(true));
    assert_eq!(cooldown(&mut sandbox), 50);

    assert_eq!(turn(&mut sandbox), F::UInt32(250));
    set(&sandbox, "advancedNpcsAttacks", json!(false));
    assert_eq!(turn(&mut sandbox), F::UInt32(300));

    assert!(projectile(&mut sandbox));
    set(&sandbox, "advancedProjectiles", json!(false));
    assert!(!projectile(&mut sandbox));

    // Your own skill ends after the chosen wait plus 210 ms for this ping.
    let end = sandbox.dispatch.opcode_for_name(END.0).unwrap();
    for (at, wait) in [(2000, 150), (4000, 200), (6000, 50)] {
        set(&sandbox, "serverTimeout", json!(wait));
        sandbox.time.store(at, Ordering::Relaxed);
        sandbox.start(false);
        sandbox.received(STAGE.0, STAGE.1);
        for (now, ended) in [(at + wait + 209, false), (at + wait + 210, true)] {
            sandbox.time.store(now, Ordering::Relaxed);
            let mut runtime = sandbox.runtime.clone();
            runtime.advance(&mut sandbox.dispatch, now).unwrap();
            let sent = std::mem::take(&mut sandbox.dispatch.emitted_packets);
            assert_eq!(sent.iter().any(|p| p.opcode == end), ended, "{wait} at {now}");
        }
    }

    // Reminders start from the next check after they are turned on.
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111,"templateId":10101,"job":0,"alive":true,"level":70,"inCombat":true,
            "inven":{"weapon":true},"attackSpeed":120,"attackSpeedBonus":30,"stamina":100
        }),
        json!({"gameId":222}),
    );
    sandbox.actor.session.lock().unwrap().zone = Some(2100);
    for (now, on) in [(20_000, false), (40_000, true), (60_000, false)] {
        set(&sandbox, "notifications", json!(on));
        sandbox.time.store(now, Ordering::Relaxed);
        let mut runtime = sandbox.runtime.clone();
        runtime.advance(&mut sandbox.dispatch, now).unwrap();
        let told = !std::mem::take(&mut sandbox.dispatch.emitted_packets).is_empty();
        assert_eq!(told, on, "{now}");
    }

    set(&sandbox, "enabled", json!(false));
    assert_eq!(cooldown(&mut sandbox), 100);
    sandbox.time.store(70_000, Ordering::Relaxed);
    sandbox.start(false);
    assert!(sandbox.dispatch.emitted_packets.is_empty());
}

/// Speeds that this server gave in recorded fights, but the original files say something else.
#[test]
fn skills_this_server_made_faster_are_played_that_fast() {
    let rules = Rules::load().unwrap();
    let speeds = |template: u32, id: u32, aspd: f64, buffs: &[u32], passives: &[u32], talent: Option<u32>| {
        let book = rules.for_template(template).unwrap().unwrap();
        let motion = timing::Effects {
            rules: &rules.effects,
            abnormalities: buffs,
            passives: &passives.iter().copied().collect(),
            talents: &talent.map(|id| (id, 15)).into_iter().collect(),
            polishing: &HashSet::default(),
        }
        .motion("C_START_SKILL", book.job, id / 10000, aspd, &rules.skill(&book, id).unwrap())
        .unwrap();
        (motion.speed, motion.animation_speed)
    };
    let near = |found: (f64, f64), speed: f64, animation: f64| {
        assert!((found.0 - speed).abs() < 0.001 && (found.1 - animation).abs() < 0.001, "{found:?} for {speed}/{animation}");
    };
    // Archer: Radiant Arrow with Combo Drive, and Rain of Arrows with Velocity, 1.65 times as fast with its glyph.
    let archer = 185.0 / 120.0;
    let (plain, fast) = (speeds(10106, 31100, archer, &[], &[], None), speeds(10106, 31100, archer, &[], &[], Some(860310)));
    near(fast, archer, plain.1 + 0.35 * 1.1);
    let slow = 175.0 / 120.0;
    near(speeds(10106, 51050, slow, &[], &[26077], Some(860540)), slow * 1.65, slow * 1.65);
    // Berserker: the charge talent, only with its buff.
    let berserker = 178.0 / 90.0;
    let charge = |buffs: &[u32], talent| speeds(10104, 31100, berserker, buffs, &[], talent);
    near(charge(&[400105], Some(840330)), berserker, charge(&[400105], None).1 + 0.3 * 1.1);
    assert_eq!(charge(&[], Some(840330)), charge(&[], None));
    // Gunner: this one goes by the attack speed.
    near(speeds(11010, 151101, 1.31, &[], &[], None), 1.31, 1.31);
    near(speeds(11010, 151101, 1.71, &[], &[], None), 1.71, 1.71);
    // Mystic: the chained version has the talent as well.
    for id in [230100, 230130] {
        near(speeds(10108, id, 1.0, &[], &[], Some(882330)), 1.25, 1.25);
    }
}

#[test]
fn movable_charging_stages_keep_the_players_current_location() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let advance = |sandbox: &mut Sandbox, ms: u64| {
        for _ in 0..ms {
            let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
            sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
        }
        let chat = sandbox.dispatch.opcode_for_name("S_JOIN_PRIVATE_CHANNEL");
        sandbox.dispatch.emitted_packets.retain(|p| Some(p.opcode) != chat);
    };
    let assert_at = |packet: &Packet, x: f64, y: f64, z: f64, w: f64| {
        let F::Vec3(loc) = packet["loc"] else { panic!() };
        let F::Angle(angle) = packet["w"] else { panic!() };
        assert!((loc.x - x).abs() < 0.01 && (loc.y - y).abs() < 0.01 && (loc.z - z).abs() < 0.01, "{loc:?}");
        assert!((angle - w).abs() < 0.01, "{angle} vs {w}");
    };

    // Switch to Priest (job 6, template 10107) and cast Divine Charge (280200).
    let login = json!({"gameId":111,"templateId":10107,"alive":true,"name":"Priest"});
    sandbox.packet("S_LOGIN", 14, login, false);
    sandbox.packet("S_SPAWN_ME", 3, json!({"gameId":111,"alive":true}), false);
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111,"templateId":10107,"job":6,"alive":true,
            "inven":{"weapon":true},"attackSpeed":110,"attackSpeedBonus":60,"stamina":1000
        }),
        json!({"gameId":222}),
    );
    sandbox.dispatch.emitted_packets.clear();

    let start = json!({"skill":280200,"press":true,"loc":{"x":100.0,"y":200.0,"z":300.0},"w":1.14});
    assert!(sandbox.packet("C_PRESS_SKILL", 4, start, false).1.is_some());
    let stage0 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(integer(&stage0, "stage"), Some(0));
    assert_at(&stage0, 100.0, 200.0, 300.0, 1.14);

    // Server confirms stage 0.
    let server0 = json!({
        "skill":280200,"gameId":111,"templateId":10107,"id":42,"stage":0,
        "loc":{"x":100.0,"y":200.0,"z":300.0},"dest":{"x":0.0,"y":0.0,"z":0.0},"w":1.14,
        "speed":1.619,"projectileSpeed":1.619,"effectScale":1.0,"animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, server0, false).1.is_none());

    // Walk across stages 0 -> 1 -> 2 -> 3 (each stage is ceil(900 / (170 / 105)) = 556 ms).
    for (stage, x, y, w) in [
        (1u64, 10.0, 120.0, -1.96),
        (2, -140.0, -40.0, -1.95),
        (3, -260.0, -180.0, 0.50),
    ] {
        let moved = json!({"type":0,"loc":{"x":x,"y":y,"z":300.0},"dest":{"x":x,"y":y,"z":300.0},"w":w});
        assert!(sandbox.packet("C_PLAYER_LOCATION", 5, moved, false).1.is_some());
        advance(&mut sandbox, 556);
        let emitted = sandbox.received(STAGE.0, STAGE.1);
        assert_eq!(integer(&emitted, "stage"), Some(stage));
        assert_at(&emitted, x, y, 300.0, w);
        // The server gets to each stage, too. Without that NGSP ends the charge.
        let answer = json!({
            "skill":280200,"gameId":111,"templateId":10107,"id":42,"stage":stage,
            "loc":{"x":x,"y":y,"z":300.0},"dest":{"x":0.0,"y":0.0,"z":0.0},"w":w,
            "speed":1.619,"projectileSpeed":1.619,"effectScale":1.0,"animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, answer, false).1.is_none());
    }

    // Walking further on the held final stage and jumping ends at the latest location.
    let jump = json!({"type":2,"loc":{"x":-320.0,"y":-240.0,"z":300.0},"dest":{"x":-320.0,"y":-240.0,"z":300.0},"w":0.25});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, jump, false).1.is_some());
    let ended = sandbox.received(END.0, END.1);
    assert_eq!(ended["type"], F::Int32(33));
    assert_at(&ended, -320.0, -240.0, 300.0, 0.25);

    // Non-movable skill (280213 release) ignores stray C_PLAYER_LOCATION heading/loc updates.
    let release = json!({"skill":280213,"loc":{"x":-320.0,"y":-240.0,"z":300.0},"w":-0.03});
    assert!(sandbox.packet("C_START_SKILL", 7, release, false).1.is_some());
    let rel0 = sandbox.received(STAGE.0, STAGE.1);
    assert_at(&rel0, -320.0, -240.0, 300.0, -0.03);
    let server_rel = json!({
        "skill":280213,"gameId":111,"templateId":10107,"id":43,"stage":0,
        "loc":{"x":-320.0,"y":-240.0,"z":300.0},"dest":{"x":0.0,"y":0.0,"z":0.0},"w":-0.03,
        "speed":1.619,"projectileSpeed":1.619,"effectScale":1.0,"animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, server_rel, false).1.is_none());
    let stray = json!({"type":7,"loc":{"x":-999.0,"y":-999.0,"z":300.0},"dest":{"x":-999.0,"y":-999.0,"z":300.0},"w":3.11});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, stray, false).1.is_some());
    let cancel = json!({"skill":280213,"type":29});
    assert!(sandbox.packet("C_CANCEL_SKILL", 3, cancel, false).1.is_some());
    let rel_end = sandbox.received(END.0, END.1);
    assert_at(&rel_end, -320.0, -240.0, 300.0, -0.03);
}

#[test]
fn mixed_stage_movable_skill_tracks_position_only_on_movable_stages() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let advance = |sandbox: &mut Sandbox, ms: u64| {
        for _ in 0..ms {
            let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
            sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
        }
        let chat = sandbox.dispatch.opcode_for_name("S_JOIN_PRIVATE_CHANNEL");
        sandbox.dispatch.emitted_packets.retain(|p| Some(p.opcode) != chat);
    };

    // Switch to Mystic (job 7, template 10108): skill 250100 has isStageMovable [true, false], length [1000, 1700].
    let login = json!({"gameId":111,"templateId":10108,"alive":true,"name":"Mystic"});
    sandbox.packet("S_LOGIN", 14, login, false);
    sandbox.packet("S_SPAWN_ME", 3, json!({"gameId":111,"alive":true}), false);
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111,"templateId":10108,"job":7,"alive":true,
            "inven":{"weapon":true},"attackSpeed":105,"attackSpeedBonus":0,"stamina":1000
        }),
        json!({"gameId":222}),
    );
    sandbox.dispatch.emitted_packets.clear();

    let cast = json!({"skill":250100,"loc":{"x":10.0,"y":20.0,"z":30.0},"w":0.5});
    assert!(sandbox.packet("C_START_SKILL", 7, cast, false).1.is_some());
    sandbox.received(STAGE.0, STAGE.1);
    let server0 = json!({
        "skill":250100,"gameId":111,"templateId":10108,"id":44,"stage":0,
        "loc":{"x":10.0,"y":20.0,"z":30.0},"dest":{"x":0.0,"y":0.0,"z":0.0},"w":0.5,
        "speed":1.0,"projectileSpeed":1.0,"effectScale":1.0,"animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, server0, false).1.is_none());

    // Stage 0 is movable: walking updates where stage 1 begins.
    let walked = json!({"type":0,"loc":{"x":250.0,"y":140.0,"z":30.0},"dest":{"x":250.0,"y":140.0,"z":30.0},"w":1.2});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, walked, false).1.is_some());
    advance(&mut sandbox, 1000);
    let stage1 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(integer(&stage1, "stage"), Some(1));
    let F::Vec3(loc1) = stage1["loc"] else { panic!() };
    assert!((loc1.x - 250.0).abs() < 0.01 && (loc1.y - 140.0).abs() < 0.01, "{loc1:?}");

    // Stage 1 is not movable: a stray C_PLAYER_LOCATION must not change S_ACTION_END.
    let stray = json!({"type":7,"loc":{"x":999.0,"y":999.0,"z":30.0},"dest":{"x":999.0,"y":999.0,"z":30.0},"w":-2.0});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, stray, false).1.is_some());
    advance(&mut sandbox, 1700);
    let ended = sandbox.received(END.0, END.1);
    let F::Vec3(loc_end) = ended["loc"] else { panic!() };
    let F::Angle(w_end) = ended["w"] else { panic!() };
    assert!((loc_end.x - 250.0).abs() < 0.01 && (loc_end.y - 140.0).abs() < 0.01, "{loc_end:?}");
    assert!((w_end - 1.2).abs() < 0.01, "{w_end}");
}

#[test]
fn priest_divine_charge_retries_stops_on_release_and_no_retry_rejects_immediately() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let login = json!({"gameId":111,"templateId":10107,"alive":true,"name":"Priest"});
    sandbox.packet("S_LOGIN", 14, login, false);
    sandbox.packet("S_SPAWN_ME", 3, json!({"gameId":111,"alive":true}), false);
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111,"templateId":10107,"job":6,"alive":true,
            "inven":{"weapon":true},"attackSpeed":110,"attackSpeedBonus":95,"stamina":1000
        }),
        json!({"gameId":222}),
    );
    sandbox.dispatch.emitted_packets.clear();

    let press = |sandbox: &mut Sandbox, down: bool| {
        let data = json!({"skill":280200,"press":down,"loc":{"x":100.0,"y":200.0,"z":300.0},"w":0.25});
        sandbox.packet("C_PRESS_SKILL", 4, data, false).1.is_some()
    };
    let reject = |sandbox: &mut Sandbox, id: u32| {
        sandbox.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":id}}), false).1.is_some()
    };

    // 1. Reproduces chargeghost.txt 20:00:00: initial 280200 press is rejected while the prior
    //    skill is finishing on the server, then the 25 ms retry succeeds and confirms the charge.
    assert!(press(&mut sandbox, true));
    assert_eq!(sandbox.shown(), ["play 280200 part 0"]);
    sandbox.wait(14);
    assert!(!reject(&mut sandbox, 280200));
    assert!(sandbox.shown().is_empty());
    assert_eq!(sandbox.wait(11), ["C_PRESS_SKILL 280200"]);
    let server0 = json!({
        "skill":280200,"gameId":111,"templateId":10107,"id":42,"stage":0,
        "loc":{"x":100.0,"y":200.0,"z":300.0},"dest":{"x":0.0,"y":0.0,"z":0.0},"w":0.25,
        "speed":1.952,"projectileSpeed":1.952,"effectScale":1.0,"animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, server0, false).1.is_none());
    // Confirmed: no second retry fires at +50 ms, and no timeout fires later.
    assert!(sandbox.wait(300).is_empty());
    // Clean up cast before next scenario.
    sandbox.actor.reset(&mut sandbox.dispatch, false, true).unwrap();
    sandbox.shown();

    // 2. Safeguard: releasing (press:0) before the 25 ms retry fires cancels pending retries so
    //    no stale press:1 is ever sent after press:0.
    assert!(press(&mut sandbox, true));
    assert_eq!(sandbox.shown(), ["play 280200 part 0"]);
    assert!(sandbox.wait(15).is_empty());
    assert!(press(&mut sandbox, false));
    assert!(sandbox.wait(60).is_empty(), "No C_PRESS_SKILL retry may fire after press:0");
    // A rejection for that initial press now ends the unconfirmed cast immediately.
    assert!(!reject(&mut sandbox, 280200));
    assert_eq!(sandbox.shown(), ["end 280200 type 99"]);

    // 3. Granted release (280213) keeps noRetry: true and ends immediately on rejection rather
    //    than ghosting until NO ANSWER.
    let release = json!({"skill":280213,"loc":{"x":100.0,"y":200.0,"z":300.0},"w":0.25});
    assert!(sandbox.packet("C_START_SKILL", 7, release, false).1.is_some());
    assert_eq!(sandbox.shown(), ["play 280213 part 0"]);
    assert!(!reject(&mut sandbox, 280213));
    assert_eq!(sandbox.shown(), ["end 280213 type 99"]);
}

fn set(sandbox: &Sandbox, key: &str, value: Value) {
    sandbox.actor.settings.change(key, value, false).unwrap();
}
fn buff(sandbox: &mut Sandbox, name: &str, id: u32) {
    let version = match name { "S_ABNORMALITY_BEGIN" => 4, "S_ABNORMALITY_REFRESH" => 2, _ => 1 };
    let data = if version == 1 { json!({"target":111,"id":id}) } else { json!({"target":111,"id":id,"duration":1500,"stacks":1}) };
    sandbox.packet(name, version, data, false);
}
/// Nothing is said before the chat has been open for two seconds.
fn open_chat(sandbox: &mut Sandbox) {
    drunk(sandbox, 2100);
}
fn say(sandbox: &mut Sandbox, line: &str) -> Vec<String> {
    let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
    sandbox.runtime.clone().execute(&mut sandbox.dispatch, &args).unwrap();
    let chat = sandbox.dispatch.opcode_for_name("S_PRIVATE_CHAT");
    let said = std::mem::take(&mut sandbox.dispatch.emitted_packets).into_iter().filter(|packet| Some(packet.opcode) == chat);
    said.map(|packet| {
        let fields = sandbox.dispatch.parse_packet("S_PRIVATE_CHAT", Some(1), &packet.data).unwrap();
        toolbox_native::game_model::value(&fields["message"]).as_str().unwrap().to_owned()
    }).collect()
}

#[test]
fn a_warriors_skill_without_its_chain_is_held_back_only_when_wanted() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    open_chat(&mut sandbox);
    let all = [40100, 280100, 290100, 300100, 360100, 370100, 380100, 390100, 420100];
    let again = |sandbox: &mut Sandbox| {
        sandbox.actor.reset(&mut sandbox.dispatch, false, true).unwrap();
        sandbox.shown();
    };
    for skill in all {
        assert!(sandbox.press(skill), "{skill}: it is off at first");
        again(&mut sandbox);
    }
    set(&sandbox, "warriorChainGuard", json!(true));
    for skill in all {
        assert!(!sandbox.press(skill), "{skill}");
        assert_eq!(sandbox.shown(), [format!("S_CANNOT_START_SKILL {skill}")]);
    }
    // Reaping Slash and everything else work on their own.
    for skill in [310100, 10100, 110100] {
        assert!(sandbox.press(skill), "{skill}");
        again(&mut sandbox);
    }
    // The skill before it goes on, and with the chain it is played as always.
    sandbox.press(110100);
    sandbox.stage(42, 0, 110100);
    sandbox.shown();
    assert!(sandbox.press(280100));
    assert_eq!(sandbox.shown(), ["end 110100 type 4", "play 280130 part 0"]);
    // The server played the slow one. That is counted once.
    for stage in [0, 0, 1] { sandbox.stage(43, stage, 280100); }
    let said = say(&mut sandbox, "wch");
    assert!(said[0].contains("is ON. Held back: 9. Played slower by the server: 1."), "{said:?}");
    say(&mut sandbox, "wch off");
    again(&mut sandbox);
    assert!(sandbox.press(280100));
}

#[test]
fn a_held_back_skill_leaves_the_one_before_it_alone() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    set(&sandbox, "warriorChainGuard", json!(true));
    sandbox.press(310100);
    sandbox.stage(42, 0, 310100);
    let before = sandbox.shown();
    assert!(before[0].starts_with("play 310100"), "{before:?}");
    sandbox.press(420100);
    let shown = sandbox.shown();
    assert!(shown == ["S_CANNOT_START_SKILL 420100"] || shown.iter().any(|line| line == "play 420130 part 0"), "{shown:?}");
    assert_eq!(sandbox.actor.session.lock().unwrap().play.shown_here().is_some(), true);
}

#[test]
fn the_fast_blade_draw_is_asked_for_once() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    // Counts how often the server is asked in 60 ms without an answer.
    let asked = |sandbox: &mut Sandbox| {
        sandbox.actor.reset(&mut sandbox.dispatch, false, true).unwrap();
        sandbox.shown();
        sandbox.press(280100);
        sandbox.stage(42, 0, 280100);
        buff(sandbox, "S_ABNORMALITY_BEGIN", 102010);
        sandbox.shown();
        assert!(sandbox.press(290900));
        let played = sandbox.shown().pop().unwrap();
        let again = sandbox.wait(60).iter().filter(|line| line.starts_with("C_START_SKILL")).count();
        (played, again)
    };
    assert_eq!(asked(&mut sandbox), ("play 290930 part 0".into(), 2));
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 100801);
    assert_eq!(asked(&mut sandbox), ("play 370130 part 0".into(), 0));
    set(&sandbox, "warriorBladeRetry", json!(false));
    assert_eq!(asked(&mut sandbox), ("play 370130 part 0".into(), 2));
}

#[test]
fn an_old_end_never_takes_a_fresh_buff() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    let has = |sandbox: &Sandbox| sandbox.actor.has(&sandbox.actor.session.lock().unwrap().play, 104110);
    let change = |sandbox: &Sandbox, work: &dyn Fn(&mut play::Play)| work(&mut sandbox.actor.session.lock().unwrap().play);
    let lose = |sandbox: &Sandbox, delay| change(sandbox, &|play| sandbox.actor.lose_later(play, 104110, delay));
    // A refresh from the server cancels the end that was planned for the old one.
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 104110);
    lose(&sandbox, 50);
    buff(&mut sandbox, "S_ABNORMALITY_REFRESH", 104110);
    sandbox.wait(60);
    assert!(has(&sandbox));
    // Two ends: the first time counts.
    lose(&sandbox, 20);
    lose(&sandbox, 80);
    sandbox.wait(21);
    assert!(!has(&sandbox));
    buff(&mut sandbox, "S_ABNORMALITY_END", 104110);
    // The server only confirms what was given here, so its end stays planned.
    change(&sandbox, &|play| sandbox.actor.gain(play, &json!({"104110":{"duration":1000}}), 1.0));
    lose(&sandbox, 50);
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 104110);
    assert!(has(&sandbox));
    sandbox.wait(51);
    assert!(!has(&sandbox));
    // One that comes later doesn't bring the used one back until then.
    change(&sandbox, &|play| sandbox.actor.gain(play, &json!({"104110":{"duration":1000,"processTime":100}}), 1.0));
    assert!(!has(&sandbox));
    sandbox.wait(100);
    assert!(has(&sandbox));
    // Nothing comes back after death.
    change(&sandbox, &|play| sandbox.actor.gain(play, &json!({"555":{"duration":1000,"processTime":100}}), 1.0));
    sandbox.packet("S_CREATURE_LIFE", 3, json!({"gameId":111,"alive":false}), false);
    sandbox.wait(150);
    assert!(!sandbox.actor.has(&sandbox.actor.session.lock().unwrap().play, 555));
}

/// Uses an item. True if the server gets it now.
fn drink(sandbox: &mut Sandbox, item: u32, by_mod: bool) -> bool {
    let data = json!({"gameId":111,"id":item,"dbid":77,"amount":1,"loc":{"x":1,"y":2,"z":3},"w":0.5,"unk4":true});
    sandbox.packet("C_USE_ITEM", 3, data, by_mod).1.is_some()
}
/// The items that were sent, with everything that came with them.
fn drunk(sandbox: &mut Sandbox, ms: u64) -> Vec<u64> {
    let code = sandbox.dispatch.opcode_for_name("C_USE_ITEM").unwrap();
    for _ in 0..ms {
        let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
        sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
    }
    std::mem::take(&mut sandbox.dispatch.emitted_packets).into_iter().filter(|packet| packet.opcode == code).map(|packet| {
        assert!(packet.outgoing);
        let fields = sandbox.dispatch.parse_packet("C_USE_ITEM", Some(3), &packet.data).unwrap();
        assert_eq!((integer(&fields, "dbid"), &fields["w"]), (Some(77), &F::Angle(match fields["w"] { F::Angle(w) => w, _ => panic!() })));
        integer(&fields, "id").unwrap()
    }).collect()
}

#[test]
fn potions_wait_until_a_warriors_chain_is_over() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    open_chat(&mut sandbox);
    let parry = |sandbox: &mut Sandbox| buff(sandbox, "S_ABNORMALITY_BEGIN", 102010);
    let parried = |sandbox: &mut Sandbox| buff(sandbox, "S_ABNORMALITY_END", 102010);
    let waltz = |sandbox: &mut Sandbox| buff(sandbox, "S_ABNORMALITY_BEGIN", 104110);
    let waltzed = |sandbox: &mut Sandbox| buff(sandbox, "S_ABNORMALITY_END", 104110);
    parry(&mut sandbox);
    assert!(drink(&mut sandbox, 6553, false), "It is off at first");
    set(&sandbox, "warriorItemQueue", json!(true));
    parried(&mut sandbox);
    drunk(&mut sandbox, 200);
    assert!(drink(&mut sandbox, 6553, false), "No chain");

    // In Blade Waltz: until its buff ends. Pressed twice it is still one. Other items never wait.
    waltz(&mut sandbox);
    assert!(!drink(&mut sandbox, 6553, false));
    assert!(!drink(&mut sandbox, 6553, false));
    assert!(!drink(&mut sandbox, 7219, true), "From another mod, too");
    assert!(drink(&mut sandbox, 130, false));
    assert!(drunk(&mut sandbox, 300).is_empty());
    waltzed(&mut sandbox);
    assert_eq!(drunk(&mut sandbox, 0), [6553, 7219]);
    // Or until the longest wait, counted from the first press.
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    assert!(drunk(&mut sandbox, 900).is_empty());
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    assert!(drunk(&mut sandbox, 199).is_empty());
    assert_eq!(drunk(&mut sandbox, 2), [6553]);
    waltzed(&mut sandbox);

    // After a parry it also waits for the Blade Draw that follows a moment later.
    parry(&mut sandbox);
    drink(&mut sandbox, 6563, false);
    parried(&mut sandbox);
    assert!(drunk(&mut sandbox, 50).is_empty());
    sandbox.stage(50, 0, 290930);
    assert!(drunk(&mut sandbox, 300).is_empty());
    sandbox.server_end(49, 290930, 0);
    assert!(drunk(&mut sandbox, 1).is_empty(), "The end of another one");
    sandbox.server_end(50, 290930, 0);
    assert_eq!(drunk(&mut sandbox, 0), [6563]);
    // Without one it is sent after that moment.
    parry(&mut sandbox);
    drink(&mut sandbox, 6563, false);
    parried(&mut sandbox);
    assert!(drunk(&mut sandbox, 98).is_empty());
    assert_eq!(drunk(&mut sandbox, 3), [6563]);

    // Dropped, never sent later: on cooldown, dead, or in another zone.
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    sandbox.packet("S_START_COOLTIME_ITEM", 1, json!({"item":6553,"cooldown":10}), false);
    waltzed(&mut sandbox);
    assert!(drunk(&mut sandbox, 3000).is_empty());
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    sandbox.packet("S_CREATURE_LIFE", 3, json!({"gameId":111,"alive":false}), false);
    assert!(drunk(&mut sandbox, 3000).is_empty());
    sandbox.packet("S_CREATURE_LIFE", 3, json!({"gameId":111,"alive":true}), false);

    // Turned off, what waits is sent at once. Or it is dropped right away when that is wanted.
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    say(&mut sandbox, "ngpot cancel on");
    assert!(!drink(&mut sandbox, 6553, false));
    waltzed(&mut sandbox);
    assert!(drunk(&mut sandbox, 3000).is_empty());
    say(&mut sandbox, "ngpot cancel off");
    waltz(&mut sandbox);
    drink(&mut sandbox, 6553, false);
    let mut args = vec!["ngpot".to_owned(), "off".to_owned()];
    sandbox.runtime.clone().execute(&mut sandbox.dispatch, &args).unwrap();
    assert_eq!(drunk(&mut sandbox, 0), [6553]);
    args[1] = "status".into();
    assert!(say(&mut sandbox, "ngpot").iter().any(|line| line.contains("OFF")));
    say(&mut sandbox, "ngpot wait parry 2500");
    assert_eq!(sandbox.actor.settings.data_shared()["warriorParryWait"], 2500);
    assert!(say(&mut sandbox, "ngpot wait bw 2500")[0].contains("100 to 2000"));
}

#[test]
fn diagnostics_write_down_what_happened_around_a_mark() {
    let Some(mut sandbox) = Sandbox::new() else { return; };
    open_chat(&mut sandbox);
    let folder = sandbox._directory.path().join("diagnostics");
    assert!(say(&mut sandbox, "ngdiag mark")[0].contains("needs"));
    assert!(!folder.exists());
    assert!(say(&mut sandbox, "ngdiag on")[0].contains("ON"));
    set(&sandbox, "warriorChainGuard", json!(true));
    sandbox.press(420100);
    sandbox.press(10100);
    sandbox.stage(42, 0, 10100);
    sandbox.packet("S_SYSTEM_MESSAGE", 1, json!({"message":"@1234\u{b}UserName\u{b}Secret"}), false);
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 104110);
    drink(&mut sandbox, 6553, false);
    // A server version that NGSP didn't play is found by itself.
    sandbox.stage(43, 0, 400129);
    assert!(say(&mut sandbox, "ngdiag mark too slow")[0].contains("Marked as number 1"));
    sandbox.shown();
    sandbox.wait(4000);
    let status = say(&mut sandbox, "ngdiag");
    // This version of the game has no C_USE_PREMIUM_SLOT.
    assert!(status[0].contains("can't read: 1."), "{status:?}");
    let read = |name: &str| -> Vec<Value> {
        std::fs::read_to_string(folder.join(name)).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    };
    let lines = read("ngdiag-1.jsonl");
    let count = |kind: &str| lines.iter().filter(|line| line["type"] == kind).count();
    assert_eq!((count("session"), count("capture-start"), count("capture-end")), (1, 1, 1));
    let reasons: Vec<_> = lines.iter().filter(|line| line["type"] == "trigger").map(|line| line["reason"].as_str().unwrap()).collect();
    assert!(reasons.contains(&"RARE_SERVER_VARIANT") && reasons.contains(&"USER_MARK"), "{reasons:?}");
    // Every packet once, and what was sent before the mark.
    let numbers: Vec<_> = lines.iter().filter(|line| line["type"] == "event").map(|line| line["seq"].as_u64().unwrap()).collect();
    assert!(numbers.len() > 8 && numbers.windows(2).all(|pair| pair[0] < pair[1]), "{numbers:?}");
    let played = lines.iter().find(|line| line["packet"] == "S_ACTION_STAGE" && line["fake"] == true).unwrap();
    assert_eq!(played["data"]["skill"]["id"], 10100);
    let items = read("consumables/items-1.jsonl");
    assert!(items.iter().any(|line| line["type"] == "guard" && line["requested"] == 420100 && line["input"].is_u64()));
    assert!(items.iter().any(|line| line["packet"] == "C_USE_ITEM" && line["id"] == 6553));
    let all = format!("{lines:?}{items:?}");
    assert!(!all.contains("Secret") && !all.contains("UserName") && !all.contains("Fixture"));
    // Off again, nothing more is written.
    say(&mut sandbox, "ngdiag off");
    let size = || std::fs::metadata(folder.join("ngdiag-1.jsonl")).unwrap().len();
    let before = size();
    sandbox.press(10100);
    sandbox.wait(1000);
    assert_eq!(size(), before);
}

fn brawler_sandbox(template_id: u32, base_aspd: u32, bonus_aspd: u32) -> Option<Sandbox> {
    let mut sandbox = Sandbox::new()?;
    sandbox.packet(
        "S_LOGIN",
        14,
        json!({"gameId":111, "templateId":template_id, "alive":true, "name":"Brawler"}),
        false,
    );
    sandbox.packet(
        "S_SPAWN_ME",
        3,
        json!({"gameId":111, "alive":true, "loc":{"x":500,"y":600,"z":700}}),
        false,
    );
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111, "templateId":template_id, "job":10, "alive":true,
            "inven":{"weapon":true}, "attackSpeed":base_aspd, "attackSpeedBonus":bonus_aspd, "stamina":3000
        }),
        json!({"gameId":222}),
    );
    sandbox.dispatch.emitted_packets.clear();
    Some(sandbox)
}

#[test]
fn brawler_flying_kick_matches_se_dest_race_distance_natural_end_guard_and_slows() {
    // Human M (10111): unchained 220100 moves 245.20863 with dest set and 32 ms natural end guard.
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 25) else { return; };
    assert!(sandbox.press(220100));
    let stage = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage).unwrap().id, 220100);
    let F::Vec3(dest) = stage["dest"] else { panic!() };
    assert!((dest.x - (500.0 + 245.20863)).abs() < 0.02 && dest.y == 600.0, "{dest:?}");
    assert!(matches!(stage.get("animSeq"), Some(F::Array(seq)) if seq.is_empty()));

    // C_PLAYER_LOCATION passes through unsilenced during Flying Kick (SE parity).
    let loc_pkt = json!({
        "loc":{"x":550,"y":600,"z":700}, "w":0, "lookDirection":0,
        "dest":{"x":550,"y":600,"z":700}, "type":0, "jumpDistance":0, "inShuttle":false, "time":1000
    });
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, loc_pkt, false).1.is_some());

    // Confirm server stage at +75 ms (rtt 50 ms -> jitter 25 ms -> adaptive margin 28 ms).
    assert!(sandbox.wait(75).is_empty(), "No blind C_START_SKILL retries for Flying Kick");
    let server_stage = json!({
        "skill":220100, "gameId":111, "templateId":10111, "id":42, "stage":0,
        "loc":{"x":500,"y":600,"z":700}, "dest":{"x":745.2086,"y":600,"z":700}, "w":0,
        "speed":1.25, "projectileSpeed":1.25, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, server_stage, false).1.is_none());
    assert_eq!(sandbox.actor.session.lock().unwrap().play.brawler.buffer_margin(), 28);

    // 1815 / 1.25 = 1452 ms; natural end guard holds S_ACTION_END until 1452 + 32 = 1484 ms.
    assert!(sandbox.wait(1483 - 75).is_empty());
    sandbox.wait_for_end(245.20863);

    // Human F (10211) uses 62.984356 KickerStart -> total 246.01639 (not Human M's 245.21).
    let Some(mut fem) = brawler_sandbox(10211, 100, 0) else { return; };
    assert!(fem.press(220100));
    let fem_stage = fem.received(STAGE.0, STAGE.1);
    let F::Vec3(fem_dest) = fem_stage["dest"] else { panic!() };
    assert!((fem_dest.x - (500.0 + 246.01639)).abs() < 0.02, "{fem_dest:?}");

    // Slowed (2063 = 0.9x -> >8 units lost): dest zeroed and clipped 3-part animSeq emitted.
    let Some(mut slowed) = brawler_sandbox(10111, 100, 0) else { return; };
    buff(&mut slowed, "S_ABNORMALITY_BEGIN", 2063);
    assert!(slowed.press(220100));
    let s_stage = slowed.received(STAGE.0, STAGE.1);
    let F::Vec3(s_dest) = s_stage["dest"] else { panic!() };
    assert_eq!((s_dest.x, s_dest.y, s_dest.z), (0.0, 0.0, 0.0));
    let F::Array(seq) = &s_stage["animSeq"] else { panic!() };
    assert_eq!(seq.len(), 3);
}

#[test]
fn brawler_flying_kick_queues_cancel_windows_interpolates_midflight_and_guards_natural_end() {
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 25) else { return; };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":1.25, "projectileSpeed":1.25, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // 1. Entering Flying Kick during Haymaker (60101, lockTime=500 -> 400 ms @ 1.25 + 16 ms buffer = 416 ms).
    assert!(sandbox.press(60101));
    assert_eq!(sandbox.shown(), ["play 60101 part 0"]);
    confirm(&mut sandbox, 42, 60101);
    assert!(sandbox.wait(200).is_empty());
    // Pressed early at t=200: silenced and queued; Haymaker continues undisturbed.
    assert!(!sandbox.press(220100));
    assert!(sandbox.shown().is_empty());
    assert!(sandbox.wait(215).is_empty());
    // At t=416 ms, queued Flying Kick fires, chaining into 220130.
    let fired = sandbox.wait(1);
    assert_eq!(fired, ["end 60101 type 4", "play 220130 part 0", "C_START_SKILL 220100"]);

    // 2. Exiting chained Flying Kick (220130, lockTime=300 -> 240 ms @ 1.25 + 16 ms = 256 ms).
    assert!(sandbox.wait(100).is_empty());
    assert!(!sandbox.press(90101), "Early Jackhammer queued while Flying Kick is locked");
    assert!(sandbox.shown().is_empty());
    assert!(sandbox.wait(155).is_empty());
    // At elapsed=256 ms, Jackhammer cancels 220130 at its 7-sample interpolated mid-flight position!
    let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
    let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let end_op = sandbox.dispatch.opcode_for_name(END.0).unwrap();
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    let end_pkt = packets.iter().find(|p| p.opcode == end_op).unwrap();
    let end = sandbox.dispatch.parse_packet(END.0, Some(END.1), &end_pkt.data).unwrap();
    assert_eq!(skill(&end).unwrap().id, 220130);
    assert_eq!(end["type"], F::Int32(4));
    let F::Vec3(end_loc) = end["loc"] else { panic!() };
    let expected_dist = f64::from(brawler::interpolated_distance(10111, 220130, 256, 1.25, 351.98465));
    assert!(expected_dist > 70.0 && expected_dist < 150.0, "expected mid-flight dist: {expected_dist}");
    assert!((end_loc.x - (500.0 + expected_dist)).abs() < 0.05, "{end_loc:?} vs {expected_dist}");
    // Replayed Jackhammer starts from that interpolated mid-flight position.
    let next_pkt = packets.iter().find(|p| p.opcode == stage_op).unwrap();
    let next = sandbox.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &next_pkt.data).unwrap();
    assert_eq!(skill(&next).unwrap().id, 90130);
    let F::Vec3(next_loc) = next["loc"] else { panic!() };
    assert!((next_loc.x - end_loc.x).abs() < 0.05, "{next_loc:?} vs {end_loc:?}");

    // 3. Natural end guard (32 ms) + Quick Dash (400100) follow-up.
    let Some(mut guard_box) = brawler_sandbox(10111, 100, 25) else { return; };
    assert!(guard_box.press(60101));
    guard_box.shown();
    confirm(&mut guard_box, 43, 60101);
    guard_box.wait(420);
    assert!(guard_box.press(220100));
    assert_eq!(guard_box.shown(), ["end 60101 type 4", "play 220130 part 0"]);
    confirm(&mut guard_box, 44, 220130);
    // 1222 / 1.25 = 977 ms; enter guard window at t=985 ms (guard ends at 977 + 32 = 1009 ms).
    assert!(guard_box.wait(985).is_empty());
    assert!(!guard_box.press(400100), "Quick Dash queued during Flying Kick's 32 ms natural end guard");
    assert!(guard_box.wait(23).is_empty());
    // At t=1009 ms, Flying Kick ends naturally (type 0) and deferred Quick Dash plays locally & forwards.
    assert_eq!(guard_box.wait(1), ["end 220130 type 0", "play 400100 part 0", "C_START_SKILL 400100"]);

    // 4. MovingSkill (Provoke 130101) is canceled immediately by unchained 220100 (no queue, no connect chain).
    let Some(mut mv_box) = brawler_sandbox(10111, 100, 25) else { return; };
    assert!(mv_box.press(130101));
    assert_eq!(mv_box.shown(), ["play 130101 part 0"]);
    confirm(&mut mv_box, 45, 130101);
    mv_box.wait(50);
    assert!(mv_box.press(220100));
    assert_eq!(mv_box.shown(), ["end 130101 type 6", "play 220100 part 0"]);
}

#[test]
fn brawler_flying_kick_uses_predicted_rhythmic_blows_chain_and_aspd() {
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 20) else { return; };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":1.2, "projectileSpeed":1.2, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // Chain Punch (10100) -> Rhythmic Blows (260100 -> 260102) without server buffs arriving.
    assert!(sandbox.press(10100));
    assert_eq!(sandbox.shown(), ["play 10100 part 0"]);
    confirm(&mut sandbox, 50, 10100);
    assert!(sandbox.wait(100).is_empty());
    assert!(sandbox.press(260100));
    assert_eq!(sandbox.shown(), ["end 10100 type 4", "play 260102 part 0"]);
    confirm(&mut sandbox, 51, 260102);
    // Let 260102 finish naturally (782 / 1.2 = 652 ms) so no skill is active when Flying Kick is pressed.
    assert_eq!(sandbox.wait(660), ["end 260102 type 0"]);

    // Press Flying Kick before server S_ABNORMALITY_BEGIN / S_PLAYER_STAT_UPDATE arrives:
    // resolves to chained 220130 via predicted 10153191 AND runs at predicted +8% ASPD (1.28, not 1.20)!
    assert!(sandbox.press(220100));
    let stage = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage).unwrap().id, 220130);
    let F::Float(speed) = stage["speed"] else { panic!() };
    assert!((speed - 1.28).abs() < 0.005, "expected predicted 1.28 ASPD, got {speed}");

    // Once server S_PLAYER_STAT_UPDATE updates bonus to 28, no double-counting occurs.
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111, "templateId":10111, "job":10, "alive":true,
            "inven":{"weapon":true}, "attackSpeed":100, "attackSpeedBonus":28, "stamina":3000
        }),
        json!({"gameId":222}),
    );
    let now = (sandbox.actor.clock)();
    sandbox
        .actor
        .session
        .lock()
        .unwrap()
        .play
        .attack_speed_known(now, 100.0, 28.0, 1);
    let after = sandbox
        .actor
        .session
        .lock()
        .unwrap()
        .play
        .brawler
        .predicted_aspd(now, 100.0, 28.0, 0.0);
    assert!((after - 1.28).abs() < 0.005, "expected 1.28 without double count, got {after}");
}

#[test]
fn brawler_all_skills_speed_matrix_matches_server_replies() {
    let rules = Rules::load().unwrap();
    let aspd = 1.45;
    let check_motion = |template: u32, skill_id: u32, buffs: &[u32], exp_spd: f64, exp_anim: f64, exp_real: f64| {
        let book = rules.for_template(template).unwrap().unwrap();
        let rule = rules.skill(&book, skill_id).unwrap_or_else(|| panic!("missing rule {skill_id}"));
        assert!(data::played(&rule), "expected {skill_id} to be played");
        let motion = timing::Effects {
            rules: &rules.effects,
            abnormalities: buffs,
            passives: &HashSet::default(),
            talents: &std::collections::BTreeMap::new(),
            polishing: &HashSet::default(),
        }
        .motion("C_START_SKILL", book.job, skill_id / 10000, aspd, &rule)
        .unwrap_or_else(|| panic!("no motion for {skill_id}"));
        assert!(
            (motion.speed - exp_spd).abs() < 0.001
                && (motion.animation_speed - exp_anim).abs() < 0.001
                && (motion.real - exp_real).abs() < 0.001,
            "tpl={template} skill={skill_id}: got ({}, {}, {}), expected ({exp_spd}, {exp_anim}, {exp_real})",
            motion.speed, motion.animation_speed, motion.real
        );
    };

    for template in [10111, 10211, 10911, 11011] {
        // ASPD-scaled skills (including Punch 11130 & Haymaker 60730 with legacy bool fixedSpeed stripped,
        // and Piledriver 81030 / 81101 / 81102 / 81131).
        for id in [
            10100, 10101, 10102, 10103, 11130, 10131, 10132,
            20101, 20102, 20103, 20104,
            40100, 40130,
            60101, 60102, 60730, 61130, 61131,
            70100, 70130,
            81101, 81102, 81030, 81131,
            100100, 100130,
            120100,
            140101, 140102, 140130,
            160101, 160102, 160130,
            180101, 180130,
            220100, 220130,
            240101, 240102, 240130, 240131,
            260100, 260101, 260102, 260103, 260104, 260105, 260106, 260107,
            9010100,
        ] {
            check_motion(template, id, &[], aspd, aspd, aspd);
        }
        // One-Inch Punch with type-235 skill speed buff 10153540 (+20% -> aspd * 1.2).
        for id in [240101, 240102, 240130, 240131] {
            check_motion(template, id, &[10153540], aspd * 1.2, aspd * 1.2, aspd * 1.2);
        }
        // Server ignoreAttackSpeed: true skills -> (1.0, 1.0, 1.0), including Piledriver Rank XI chained (81130)
        // and Quick Dash (400100, 400130).
        for id in [
            20110, 21210, 20111, 21211,
            50100, 50900,
            81130,
            90101, 91201, 90102, 91202, 90130, 91230, 90131, 91231,
            400100, 400130,
        ] {
            check_motion(template, id, &[], 1.0, 1.0, 1.0);
        }
        // movingSkill (`movable: true`): S_ACTION_STAGE sends (1.0, 1.0) while stage timer runs at `aspd`.
        for id in [130101, 130102, 190101, 190102, 210101, 210102, 9020100, 9100100] {
            check_motion(template, id, &[], 1.0, 1.0, aspd);
        }
    }

    // Verify sandbox playback for fixed-speed Piledriver 81130 vs ASPD-scaled 81101,
    // and corrected durations for Punch 2nd hit (10101: 1276.83 ms) and Counterpunch (100100: 1805.83 ms).
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 50) else { return; };
    open_chat(&mut sandbox);
    sandbox.dispatch.emitted_packets.clear();
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32, speed: f32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":speed, "projectileSpeed":speed, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // Unchained Piledriver 81101 plays at 1.5x; chained from Punch 10100 -> 81130 plays at fixed 1.0x (1966 ms)!
    assert!(sandbox.press(81101));
    let unchained = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&unchained).unwrap().id, 81101);
    assert_eq!(unchained["speed"], F::Float(1.5));
    confirm(&mut sandbox, 80, 81101, 1.5);
    assert!(sandbox.press(10100));
    sandbox.shown();
    confirm(&mut sandbox, 81, 10100, 1.5);
    assert!(sandbox.press(81101));
    let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    let chained_pkt = packets.iter().find(|p| p.opcode == stage_op).unwrap();
    let chained = sandbox.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &chained_pkt.data).unwrap();
    assert_eq!(skill(&chained).unwrap().id, 81130);
    assert_eq!(chained["speed"], F::Float(1.0));
    assert_eq!(chained["projectileSpeed"], F::Float(1.0));
    confirm(&mut sandbox, 82, 81130, 1.0);
    // 1966 ms at fixed 1.0x (not 1311 ms at 1.5x!).
    assert!(sandbox.wait(1965).is_empty());
    assert_eq!(sandbox.wait(1), ["end 81130 type 0"]);

    // Punch 2nd hit (10101): 1276.83 / 1.5 = 851.22 -> ceil 852 ms (not 1575 / 1.5 = 1050 ms).
    assert!(sandbox.press(10100));
    sandbox.shown();
    confirm(&mut sandbox, 83, 10100, 1.5);
    assert!(sandbox.press(10100));
    let p2 = sandbox.shown();
    assert_eq!(p2, ["end 10100 type 4", "play 10101 part 0"]);
    confirm(&mut sandbox, 84, 10101, 1.5);
    assert!(sandbox.wait(851).is_empty());
    assert_eq!(sandbox.wait(1), ["end 10101 type 0"]);

    // Counterpunch (100100): 1805.83 / 1.5 = 1203.88 -> ceil 1204 ms (not 1856 / 1.5 = 1238 ms).
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 10153000);
    assert!(sandbox.press(100100));
    sandbox.shown();
    confirm(&mut sandbox, 85, 100100, 1.5);
    assert!(sandbox.wait(1203).is_empty());
    assert_eq!(sandbox.wait(1), ["end 100100 type 0"]);
}

#[test]
fn brawler_rhythmic_blows_predicted_aspd_applies_to_all_skills_and_survives_unrelated_stat_updates() {
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 20) else { return; };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32, speed: f32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":speed, "projectileSpeed":speed, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // 1. Cast Punch (10100) -> Rhythmic Blows (260102) which predicts 1 stack of 10153211 (+8 -> 1.28).
    assert!(sandbox.press(10100));
    sandbox.shown();
    confirm(&mut sandbox, 90, 10100, 1.2);
    assert!(sandbox.press(260100));
    assert_eq!(sandbox.shown(), ["end 10100 type 4", "play 260102 part 0"]);
    confirm(&mut sandbox, 91, 260102, 1.2);

    // Unrelated S_PLAYER_STAT_UPDATE (e.g. Rage tick with unchanged 100+20 ASPD) MUST NOT wipe prediction!
    let now = (sandbox.actor.clock)();
    sandbox
        .actor
        .session
        .lock()
        .unwrap()
        .play
        .attack_speed_known(now, 100.0, 20.0, 0);

    // Follow up with One-Inch Punch (240101 -> 240130) with Haymaker speed buff 10153540 (+20%):
    // must combine predicted 1.28 ASPD * 1.2 = 1.536!
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 10153540);
    assert!(sandbox.press(240101));
    let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    let oip_pkt = packets.iter().find(|p| p.opcode == stage_op).unwrap();
    let oip = sandbox.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &oip_pkt.data).unwrap();
    assert_eq!(skill(&oip).unwrap().id, 240130);
    let F::Float(oip_speed) = oip["speed"] else { panic!() };
    assert!((oip_speed - (1.28 * 1.2)).abs() < 0.005, "expected 1.536, got {oip_speed}");

    // 2. Multi-hit in-flight reconciliation + base=90 truncation accuracy + unknown-ASPD guard.
    let mut state = brawler::State::default();
    assert_eq!(state.predicted_aspd(1000, 0.0, 0.0, 0.0), 0.0, "unknown ASPD returns 0.0");
    // Cast 260102 (stack 0 -> 1) and 260103 (stack 1 -> 2) at base=90, bonus=30 (total=120).
    state.on_rhythmic_blows_cast(260102, 1000, 0, 120.0);
    assert!((state.predicted_aspd(1010, 90.0, 30.0, 0.0) - 1.27).abs() < 1e-6);
    state.on_rhythmic_blows_cast(260103, 1050, 0, 120.0);
    assert!((state.predicted_aspd(1060, 90.0, 30.0, 0.0) - 1.34).abs() < 1e-6);
    // Unrelated stat update leaves both in-flight stacks intact.
    state.on_stat_update(1070, 90.0, 30.0, 0);
    assert!((state.predicted_aspd(1075, 90.0, 30.0, 0.0) - 1.34).abs() < 1e-6);
    // Server confirms stack 1 (+7 -> bonus=37) while stack 2 is still in flight -> still predicts 1.34 (no double-count)!
    state.on_stat_update(1090, 90.0, 37.0, 1);
    assert!((state.predicted_aspd(1095, 90.0, 37.0, 0.0) - 1.34).abs() < 1e-6);
    // Server confirms stack 2 (+7 -> bonus=44) -> clears prediction cleanly, stays 1.34.
    state.on_stat_update(1120, 90.0, 44.0, 2);
    assert!(state.rb_aspd_pred.is_none());
    assert!((state.predicted_aspd(1125, 90.0, 44.0, 0.0) - 1.34).abs() < 1e-6);
    // Stack 4 -> 5 at base=90 jumps by trunc(5*7.2) - trunc(4*7.2) = 36 - 28 = +8 (exact SE match).
    state.on_rhythmic_blows_cast(260106, 2000, 4, 148.0);
    assert!((state.predicted_aspd(2010, 90.0, 58.0, 0.0) - 1.56).abs() < 1e-6);
}

#[test]
fn brawler_flying_kick_handles_disabled_apex_cooldown_rollback_and_early_server_end() {
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 0) else { return; };

    // 1. Disabled Apex category (9710) or buff 425100 rejects locally with S_CANNOT_START_SKILL.
    sandbox.packet("S_SKILL_CATEGORY", 3, json!({"category":9710,"enabled":false}), false);
    assert!(!sandbox.press(220100));
    assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 220100"]);
    sandbox.packet("S_SKILL_CATEGORY", 3, json!({"category":9710,"enabled":true}), false);
    buff(&mut sandbox, "S_ABNORMALITY_BEGIN", 425100);
    assert!(!sandbox.press(220100));
    assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 220100"]);
    buff(&mut sandbox, "S_ABNORMALITY_END", 425100);

    // 2. Server rejection ends Flying Kick with type 2 immediately and restores suspended Haymaker!
    assert!(sandbox.press(60101));
    assert_eq!(sandbox.shown(), ["play 60101 part 0"]);
    let haymaker_srv = json!({
        "skill":60101, "gameId":111, "templateId":10111, "id":60, "stage":0,
        "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, haymaker_srv, false).1.is_none());
    sandbox.wait(520);
    assert!(sandbox.press(220100));
    assert_eq!(sandbox.shown(), ["end 60101 type 4", "play 220130 part 0"]);
    sandbox.wait(30);
    assert!(sandbox
        .packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":220100}}), false)
        .1
        .is_none());
    assert_eq!(sandbox.shown(), ["end 220130 type 2"]);
    // Haymaker's remaining timer (stage 0 length 1022 ms - 550 ms elapsed = 472 ms) was restored!
    assert_eq!(sandbox.wait(472), ["play 60101 part 1"]);

    // 3. Pending cooldown guard & SE local_application cooldown adjustment + early server S_ACTION_END(0).
    let Some(mut cd_box) = brawler_sandbox(10111, 100, 0) else { return; };
    assert!(cd_box.press(220100));
    cd_box.shown();
    // Server confirms at +40 ms and sends S_START_COOLTIME_SKILL(8000): subtracts elapsed 40 ms -> 7960 ms.
    cd_box.wait(40);
    let srv_stage = json!({
        "skill":220100, "gameId":111, "templateId":10111, "id":77, "stage":0,
        "loc":{"x":500,"y":600,"z":700}, "dest":{"x":745.2086,"y":600,"z":700}, "w":0,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(cd_box.packet(STAGE.0, STAGE.1, srv_stage, false).1.is_none());
    let (_, cd_out) = cd_box.packet(
        "S_START_COOLTIME_SKILL",
        3,
        json!({"skill":{"type":1,"id":220100},"cooldown":8000}),
        false,
    );
    let cd_pkt = cd_box
        .dispatch
        .parse_packet("S_START_COOLTIME_SKILL", Some(3), &cd_out.unwrap())
        .unwrap();
    assert_eq!(integer(&cd_pkt, "cooldown"), Some(7960));

    // Early server S_ACTION_END(type 0) while Flying Kick is still active finishes immediately at server loc!
    cd_box.wait(100);
    let srv_end = json!({
        "id":77, "gameId":111, "templateId":10111, "type":0, "skill":220130,
        "loc":{"x":851.98,"y":600,"z":700}, "w":0
    });
    assert!(cd_box.packet(END.0, END.1, srv_end, false).1.is_none());
    let end = cd_box.received(END.0, END.1);
    assert_eq!(end["type"], F::Int32(0));
    let F::Vec3(loc) = end["loc"] else { panic!() };
    assert!((loc.x - 851.98).abs() < 0.05, "{loc:?}");
}

#[test]
fn brawler_punch_counter_chains_locally_from_punch_and_ignores_counter_release() {
    let Some(mut sandbox) = brawler_sandbox(10111, 95, 54) else { return; };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32, speed: f32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":speed, "projectileSpeed":speed, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // 1. Pressing 21212 from idle (no Punch active) must still be left to the server with zero fake packets.
    assert!(sandbox.press(21212));
    assert!(sandbox.shown().is_empty());

    // 2. Punch (11200) -> Punch Counter (21212) chains locally to 21201 at 1.49x with 0 ms delay.
    assert!(sandbox.press(11200));
    assert_eq!(sandbox.shown(), ["play 11200 part 0"]);
    confirm(&mut sandbox, 100, 11200, 1.49);
    assert!(sandbox.wait(200).is_empty());

    assert!(sandbox.press(21212));
    let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let end_op = sandbox.dispatch.opcode_for_name(END.0).unwrap();
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    let end_pkt = packets.iter().find(|p| p.opcode == end_op).unwrap();
    let end = sandbox.dispatch.parse_packet(END.0, Some(END.1), &end_pkt.data).unwrap();
    assert_eq!(skill(&end).unwrap().id, 11200);
    assert_eq!(end["type"], F::Int32(4));
    let pc_pkt = packets.iter().find(|p| p.opcode == stage_op).unwrap();
    let pc = sandbox.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &pc_pkt.data).unwrap();
    assert_eq!(skill(&pc).unwrap().id, 21201);
    let F::Float(pc_speed) = pc["speed"] else { panic!() };
    assert!((pc_speed - 1.49).abs() < 0.005, "expected 1.49x Punch Counter, got {pc_speed}");

    // Releasing Counter hold (`C_PRESS_SKILL 21210 press:0`) before server confirms 21201 must NOT disturb 21201.
    let release = json!({
        "skill":{"type":1,"id":21210}, "press":false,
        "loc":{"x":500,"y":600,"z":700}, "w":0
    });
    assert!(sandbox.packet("C_PRESS_SKILL", 4, release, false).1.is_some());
    assert!(sandbox.shown().is_empty());

    // Server reply for 21201 matches and is silenced.
    confirm(&mut sandbox, 101, 21201, 1.49);

    // Follow-up Punch (11200) chains immediately into 11230, and 21212 chains from 11230 -> 21201 too.
    assert!(sandbox.press(11200));
    assert_eq!(sandbox.shown(), ["end 21201 type 4", "play 11230 part 0"]);
    confirm(&mut sandbox, 102, 11230, 1.49);
    assert!(sandbox.press(21212));
    assert_eq!(sandbox.shown(), ["end 11230 type 4", "play 21201 part 0"]);
    confirm(&mut sandbox, 103, 21201, 1.49);

    // 3. Punch 2nd hit (11201) -> 21212 chains to 21202.
    assert!(sandbox.wait(810).contains(&"end 21201 type 0".to_owned()));
    assert!(sandbox.press(11200));
    sandbox.shown();
    confirm(&mut sandbox, 104, 11200, 1.49);
    assert!(sandbox.press(11200));
    assert_eq!(sandbox.shown(), ["end 11200 type 4", "play 11201 part 0"]);
    confirm(&mut sandbox, 105, 11201, 1.49);
    assert!(sandbox.press(21212));
    assert_eq!(sandbox.shown(), ["end 11201 type 4", "play 21202 part 0"]);
}

#[test]
fn brawler_punch_counter_emits_and_reconciles_client_redirect_buffs() {
    let Some(mut sandbox) = brawler_sandbox(10211, 95, 40) else { return; };
    let drain_names = |sandbox: &mut Sandbox| -> Vec<String> {
        let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
        packets
            .into_iter()
            .filter_map(|packet| {
                let name = sandbox.dispatch.name_for_opcode(packet.opcode).unwrap().to_owned();
                match name.as_str() {
                    "S_ACTION_STAGE" => {
                        let f = sandbox.dispatch.parse_packet(&name, Some(9), &packet.data).unwrap();
                        Some(format!("stage {}", skill(&f).unwrap().id))
                    }
                    "S_ACTION_END" => {
                        let f = sandbox.dispatch.parse_packet(&name, Some(5), &packet.data).unwrap();
                        Some(format!("end {}", skill(&f).unwrap().id))
                    }
                    "S_ABNORMALITY_BEGIN" => {
                        let f = sandbox.dispatch.parse_packet(&name, Some(4), &packet.data).unwrap();
                        assert_eq!(integer(&f, "target"), Some(111));
                        assert_eq!(integer(&f, "source"), Some(111));
                        assert_eq!(integer(&f, "stacks"), Some(1));
                        Some(format!(
                            "buff+ {} dur {}",
                            integer(&f, "id").unwrap(),
                            integer(&f, "duration").unwrap()
                        ))
                    }
                    "S_ABNORMALITY_END" => {
                        let f = sandbox.dispatch.parse_packet(&name, Some(1), &packet.data).unwrap();
                        assert_eq!(integer(&f, "target"), Some(111));
                        Some(format!("buff- {}", integer(&f, "id").unwrap()))
                    }
                    _ => None,
                }
            })
            .collect()
    };
    let srv_buff_begin = |sandbox: &mut Sandbox, id: u32, duration: u64| {
        sandbox
            .packet(
                "S_ABNORMALITY_BEGIN",
                4,
                json!({"target":111, "source":111, "id":id, "duration":duration, "stacks":1}),
                false,
            )
            .1
    };
    let srv_buff_end = |sandbox: &mut Sandbox, id: u32| {
        sandbox
            .packet("S_ABNORMALITY_END", 1, json!({"target":111, "id":id}), false)
            .1
    };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10211, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":1.35, "projectileSpeed":1.35, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // 1. Casting Punch (11200) immediately emits S_ABNORMALITY_BEGIN 10153060 so client RMB routes to 21212.
    assert!(sandbox.press(11200));
    assert_eq!(
        drain_names(&mut sandbox),
        ["stage 11200", "buff+ 10153060 dur 3000"]
    );

    // 2. Chaining immediately into Punch Counter (21212 -> 21201) BEFORE server replies:
    // ends 10153060 and grants 10153001 (2147483647) in server packet order.
    sandbox.wait(40);
    assert!(sandbox.press(21212));
    assert_eq!(
        drain_names(&mut sandbox),
        ["end 11200", "buff- 10153060", "stage 21201", "buff+ 10153001 dur 2147483647"]
    );

    // 3. Delayed server packets for Punch #1 (`BEGIN 10153060`, `END 10153060`) arriving while 21201 is active
    // MUST be silenced so they never re-grant 10153060 or clobber client state!
    confirm(&mut sandbox, 200, 11200);
    assert!(srv_buff_begin(&mut sandbox, 10153060, 3000).is_none());
    assert!(srv_buff_end(&mut sandbox, 10153060).is_none());
    confirm(&mut sandbox, 201, 21201);
    assert!(srv_buff_begin(&mut sandbox, 10153001, 2_147_483_647).is_none());

    // Unrelated server buffs (e.g. 19121) still pass through untouched.
    assert!(srv_buff_begin(&mut sandbox, 19121, 4000).is_some());
    assert!(srv_buff_end(&mut sandbox, 19121).is_some());

    // 4. Server sending slightly-early S_ABNORMALITY_END 10153001 while 21201 is still active locally:
    // silenced without pushing a phantom receipt when local 21201 ends naturally.
    assert!(srv_buff_end(&mut sandbox, 10153001).is_none());
    assert!(sandbox.wait(900).contains(&"end 21201 type 0".to_owned()));
    // Wait until receipt window clears, then verify Punch #1 -> Punch #2 (11201) -> 21202 emits 10153002.
    assert!(sandbox.press(11200));
    assert_eq!(
        drain_names(&mut sandbox),
        ["stage 11200", "buff+ 10153060 dur 3000"]
    );
    confirm(&mut sandbox, 202, 11200);
    assert!(sandbox.press(11200));
    assert_eq!(
        drain_names(&mut sandbox),
        ["end 11200", "buff- 10153060", "stage 11201", "buff+ 10153060 dur 3000"]
    );
    confirm(&mut sandbox, 203, 11201);
    assert!(sandbox.press(21212));
    assert_eq!(
        drain_names(&mut sandbox),
        ["end 11201", "buff- 10153060", "stage 21202", "buff+ 10153002 dur 2147483647"]
    );
    // Delayed server BEGIN/END for both Punches + 21202 BEGIN all silenced cleanly.
    assert!(srv_buff_begin(&mut sandbox, 10153060, 3000).is_none());
    assert!(srv_buff_end(&mut sandbox, 10153060).is_none());
    assert!(srv_buff_begin(&mut sandbox, 10153060, 3000).is_none());
    assert!(srv_buff_end(&mut sandbox, 10153060).is_none());
    assert!(srv_buff_begin(&mut sandbox, 10153002, 2_147_483_647).is_none());

    // 5. Rejected Punch (S_CANNOT_START_SKILL 11200) rolls back 10153060 and clears its begin receipt.
    let Some(mut rej_box) = brawler_sandbox(10211, 95, 40) else { return; };
    assert!(rej_box.press(11200));
    assert_eq!(
        drain_names(&mut rej_box),
        ["stage 11200", "buff+ 10153060 dur 3000"]
    );
    assert!(rej_box
        .packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":11200}}), false)
        .1
        .is_none());
    assert_eq!(
        drain_names(&mut rej_box),
        ["end 11200", "buff- 10153060"]
    );
    // Since begin receipt was rolled back, a real server 10153060 would pass through normally.
    assert!(srv_buff_begin(&mut rej_box, 10153060, 3000).is_some());
}

#[test]
fn brawler_quick_dash_emulates_double_dash_with_dest_exact_loc_and_rollback() {
    let Some(mut sandbox) = brawler_sandbox(10111, 95, 54) else { return; };
    let confirm = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":644,"y":600,"z":700}, "w":0,
            "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };

    // 1. 1st Quick Dash (400100) plays locally at 1.0x with `dest` = start + 144 units and no retries.
    assert!(sandbox.press(400100));
    let stage1 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage1).unwrap().id, 400100);
    assert_eq!(stage1["speed"], F::Float(1.0));
    let F::Vec3(dest1) = stage1["dest"] else { panic!() };
    assert!((dest1.x - 644.0).abs() < 0.05 && (dest1.y - 600.0).abs() < 0.05, "{dest1:?}");
    assert!(sandbox.wait(60).is_empty(), "Quick Dash 400100 must keep noRetry: true");
    confirm(&mut sandbox, 120, 400100);

    // Client wall-clipped position via C_NOTIFY_LOCATION_IN_ACTION is preserved at natural end (589 ms).
    let clip = json!({
        "skill":{"type":1,"id":400100}, "stage":0,
        "loc":{"x":580,"y":600,"z":700}, "w":0
    });
    assert!(sandbox.packet("C_NOTIFY_LOCATION_IN_ACTION", 4, clip, false).1.is_some());
    assert!(sandbox.wait(528).is_empty());
    let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
    let end1 = sandbox.received(END.0, END.1);
    assert_eq!(skill(&end1).unwrap().id, 400100);
    let F::Vec3(end1_loc) = end1["loc"] else { panic!() };
    assert!((end1_loc.x - 580.0).abs() < 0.05, "expected exact wall-clipped loc, got {end1_loc:?}");

    // 2. 2nd Quick Dash chains locally via predicted 10153150 (6000 ms) to 400130 with `dest` +144.
    assert!(sandbox.press(400100));
    let stage2 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage2).unwrap().id, 400130);
    let F::Vec3(dest2) = stage2["dest"] else { panic!() };
    assert!((dest2.x - 644.0).abs() < 0.05, "{dest2:?}");

    // If server rejects 400130, 10153150 is restored and base-40 lock is cleared immediately so retry works.
    assert!(sandbox
        .packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":400100}}), false)
        .1
        .is_none());
    assert_eq!(sandbox.shown(), ["end 400130 type 99"]);
    assert!(sandbox.press(400100));
    let retry2 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&retry2).unwrap().id, 400130, "400130 should remain chainable after rejection");
    confirm(&mut sandbox, 121, 400130);

    // 3. Rejection of 1st Quick Dash rolls back predicted 10153150 so the next cast is still 400100.
    let Some(mut rej_box) = brawler_sandbox(10111, 95, 54) else { return; };
    assert!(rej_box.press(400100));
    assert_eq!(rej_box.shown(), ["play 400100 part 0"]);
    assert!(rej_box
        .packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":400100}}), false)
        .1
        .is_none());
    assert_eq!(rej_box.shown(), ["end 400100 type 99"]);
    assert!(rej_box.press(400100));
    assert_eq!(rej_box.shown(), ["play 400100 part 0"]);

    // 4. Other classes' `forceClip` evades (e.g. Lancer Backstep 260100) remain unplayed.
    let rules = Rules::load().unwrap();
    let lancer = rules.for_template(10102).unwrap().unwrap();
    let backstep = rules.skill(&lancer, 260100).unwrap();
    assert!(!data::played(&backstep), "non-Brawler forceClip evades must stay unplayed");
}

#[test]
fn brawler_quick_dash_preserves_direction_after_flying_kick_and_ledge_falls() {
    use std::f64::consts::{FRAC_PI_2, PI};
    let confirm_fk = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":1.25, "projectileSpeed":1.25, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };
    let start_fk = |sandbox: &mut Sandbox, hay_id: u32, fk_id: u32| {
        assert!(sandbox.press(60101));
        sandbox.shown();
        confirm_fk(sandbox, hay_id, 60101);
        sandbox.wait(420);
        assert!(sandbox.press(220100));
        assert_eq!(sandbox.shown(), ["end 60101 type 4", "play 220130 part 0"]);
        confirm_fk(sandbox, fk_id, 220130);
    };

    // 1. Direct cancel of Flying Kick (w = 0) into Quick Dash holding another direction (w = PI/2).
    let Some(mut sandbox) = brawler_sandbox(10111, 100, 25) else { return; };
    start_fk(&mut sandbox, 140, 141);
    sandbox.wait(300); // past 256 ms cancel window
    let sideways = json!({
        "skill":400100, "loc":{"x":500,"y":600,"z":700}, "w":FRAC_PI_2
    });
    assert!(sandbox.packet("C_START_SKILL", 7, sideways, false).1.is_some());
    let packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let end_op = sandbox.dispatch.opcode_for_name(END.0).unwrap();
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    let end = sandbox
        .dispatch
        .parse_packet(END.0, Some(END.1), &packets.iter().find(|p| p.opcode == end_op).unwrap().data)
        .unwrap();
    assert_eq!(skill(&end).unwrap().id, 220130);
    let F::Vec3(end_loc) = end["loc"] else { panic!() };
    let F::Angle(end_w) = end["w"] else { panic!() };
    assert!(end_w.abs() < 0.01, "Flying Kick should end along its own facing: {end_w}");
    let qd = sandbox
        .dispatch
        .parse_packet(STAGE.0, Some(STAGE.1), &packets.iter().find(|p| p.opcode == stage_op).unwrap().data)
        .unwrap();
    assert_eq!(skill(&qd).unwrap().id, 400100);
    let F::Angle(qd_w) = qd["w"] else { panic!() };
    assert!((qd_w - FRAC_PI_2).abs() < 0.01, "Quick Dash must keep held-key w, got {qd_w}");
    let F::Vec3(qd_dest) = qd["dest"] else { panic!() };
    assert!(
        (qd_dest.x - end_loc.x).abs() < 0.1 && (qd_dest.y - (end_loc.y + 144.0)).abs() < 0.1,
        "Quick Dash dest must travel +144 along PI/2, got {qd_dest:?} from {end_loc:?}"
    );

    // 2. Queued cancel of Flying Kick (w = 0) into Quick Dash holding backwards (w = PI).
    let Some(mut q_box) = brawler_sandbox(10111, 100, 25) else { return; };
    start_fk(&mut q_box, 142, 143);
    q_box.wait(100); // inside 256 ms cancel window -> queued
    let back = json!({
        "skill":400100, "loc":{"x":500,"y":600,"z":700}, "w":PI
    });
    assert!(!q_box.packet("C_START_SKILL", 7, back, false).1.is_some());
    assert!(q_box.wait(155).is_empty());
    let now = q_box.time.fetch_add(1, Ordering::Relaxed) + 1;
    q_box.runtime.clone().advance(&mut q_box.dispatch, now).unwrap();
    let packets = std::mem::take(&mut q_box.dispatch.emitted_packets);
    let end = q_box
        .dispatch
        .parse_packet(END.0, Some(END.1), &packets.iter().find(|p| p.opcode == end_op).unwrap().data)
        .unwrap();
    let F::Vec3(fk_loc) = end["loc"] else { panic!() };
    let qd = q_box
        .dispatch
        .parse_packet(STAGE.0, Some(STAGE.1), &packets.iter().find(|p| p.opcode == stage_op).unwrap().data)
        .unwrap();
    assert_eq!(skill(&qd).unwrap().id, 400100);
    let F::Angle(qd_w) = qd["w"] else { panic!() };
    assert!((qd_w.abs() - PI).abs() < 0.01, "Queued Quick Dash must keep backward w, got {qd_w}");
    let F::Vec3(qd_dest) = qd["dest"] else { panic!() };
    assert!(
        (qd_dest.x - (fk_loc.x - 144.0)).abs() < 0.1 && (qd_dest.y - fk_loc.y).abs() < 0.1,
        "Queued Quick Dash dest must travel -144 along PI, got {qd_dest:?} from {fk_loc:?}"
    );

    // 3. Falling off a ledge during Quick Dash (`C_PLAYER_LOCATION type: 2`) ends at the fall coords.
    let fall_at = json!({"x":560,"y":600,"z":640});
    q_box.packet("C_PLAYER_LOCATION", 5, json!({"type":2,"loc":fall_at,"dest":fall_at,"w":PI}), false);
    let fall_end = q_box.received(END.0, END.1);
    let F::Vec3(fall_loc) = fall_end["loc"] else { panic!() };
    assert_eq!((fall_loc.x, fall_loc.z, fall_end["type"].clone()), (560.0, 640.0, F::Int32(33)));
}

#[test]
fn brawler_bull_rush_emits_anim_seq_keeps_retries_on_tap_and_survives_fk_queue_release() {
    let Some(mut sandbox) = brawler_sandbox(10111, 95, 54) else { return; };
    let press_bull = |sandbox: &mut Sandbox, press: bool| {
        let data = json!({
            "skill":{"type":1,"id":50800}, "press":press,
            "loc":{"x":500,"y":600,"z":700}, "w":0
        });
        sandbox.packet("C_PRESS_SKILL", 4, data, false).1.is_some()
    };

    // 1. Bull Rush stage 0 emits server-matched animSeq (339.997 / 2950 ms) and keeps retries alive after quick tap release!
    assert!(press_bull(&mut sandbox, true));
    let stage = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage).unwrap().id, 50800);
    assert_eq!(stage["speed"], F::Float(1.0));
    let F::Array(seq) = &stage["animSeq"] else { panic!() };
    assert_eq!(seq.len(), 1);
    let F::Object(step) = &seq[0] else { panic!() };
    assert_eq!(step["duration"], F::Int32(2950));
    let F::Float(dist) = step["distance"] else { panic!() };
    assert!((dist - 339.997).abs() < 0.01, "expected 339.997 bulldozer speed, got {dist}");

    // Tap release at t=10 ms before server confirm must NOT cancel Bull Rush retries!
    assert!(sandbox.wait(10).is_empty());
    assert!(press_bull(&mut sandbox, false));
    assert!(sandbox.shown().is_empty());
    assert_eq!(sandbox.wait(15), ["C_PRESS_SKILL 50800"]);
    assert_eq!(sandbox.wait(25), ["C_PRESS_SKILL 50800"]);

    // Server confirms on retry -> matched cleanly.
    let srv = json!({
        "skill":50800, "gameId":111, "templateId":10111, "id":130, "stage":0,
        "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());

    // 2. Tapping Bull Rush (`press:1` then `press:0`) during Flying Kick's lock window must NOT swallow the queued cast.
    let Some(mut fk_box) = brawler_sandbox(10111, 100, 25) else { return; };
    assert!(fk_box.press(60101));
    fk_box.shown();
    let confirm_fk = |sandbox: &mut Sandbox, id: u32, skill_id: u32| {
        let srv = json!({
            "skill":skill_id, "gameId":111, "templateId":10111, "id":id, "stage":0,
            "loc":{"x":500,"y":600,"z":700}, "dest":{"x":0,"y":0,"z":0}, "w":0,
            "speed":1.25, "projectileSpeed":1.25, "effectScale":1.0, "animSeq":[]
        });
        assert!(sandbox.packet(STAGE.0, STAGE.1, srv, false).1.is_none());
    };
    confirm_fk(&mut fk_box, 131, 60101);
    fk_box.wait(420);
    assert!(fk_box.press(220100));
    assert_eq!(fk_box.shown(), ["end 60101 type 4", "play 220130 part 0"]);
    confirm_fk(&mut fk_box, 132, 220130);
    // At t=100 ms into Flying Kick (locked until 240 + 16 = 256 ms), tap Bull Rush (`press:1` then `press:0`).
    fk_box.wait(100);
    assert!(!press_bull(&mut fk_box, true), "Bull Rush queued while Flying Kick is locked");
    fk_box.wait(30);
    assert!(press_bull(&mut fk_box, false), "Release passes through without clearing queued Bull Rush");
    assert!(fk_box.wait(125).is_empty());
    // At t=256 ms, queued Bull Rush fires cleanly!
    assert_eq!(fk_box.wait(1), ["end 220130 type 6", "play 50800 part 0", "C_PRESS_SKILL 50800"]);
}

fn priest_sandbox(template_id: u32, attack_speed: u32, bonus_speed: u32) -> Option<Sandbox> {
    priest_sandbox_with_ping(template_id, attack_speed, bonus_speed, 50.0, 10.0)
}

fn priest_sandbox_with_ping(
    template_id: u32,
    attack_speed: u32,
    bonus_speed: u32,
    ping_ms: f64,
    jitter_ms: f64,
) -> Option<Sandbox> {
    let mut sandbox = Sandbox::with_ping(ping_ms, jitter_ms)?;
    sandbox.packet(
        "S_LOGIN",
        14,
        json!({"gameId":111, "templateId":template_id, "alive":true, "name":"Priest"}),
        false,
    );
    sandbox.packet(
        "S_SPAWN_ME",
        3,
        json!({"gameId":111, "alive":true, "loc":{"x":500,"y":600,"z":700}}),
        false,
    );
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111, "templateId":template_id, "job":6, "alive":true,
            "inven":{"weapon":true}, "attackSpeed":attack_speed, "attackSpeedBonus":bonus_speed,
            "stamina":1000
        }),
        json!({"gameId":222}),
    );
    sandbox.dispatch.emitted_packets.clear();
    Some(sandbox)
}

#[test]
fn priest_energy_stars_fast_double_tap_locks_casts_and_matches_server() {
    let Some(mut sandbox) = priest_sandbox(11007, 110, 55) else { return; };
    open_chat(&mut sandbox);

    // 1. Separate cast verifies `350400` keeps its fixed 4900 ms lockon window (not shortened by ASPD).
    let loc0 = json!({"type":0, "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":500.0,"y":600.0,"z":700.0}, "w":1.569});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, loc0, false).1.is_some());
    let start0 = json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0});
    assert!(sandbox.packet("C_START_SKILL", 7, start0, false).1.is_some());
    let stage_fixed = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&stage_fixed).unwrap().id, 350400);
    assert_eq!(stage_fixed["speed"], F::Float(1.0));
    assert_eq!(stage_fixed["projectileSpeed"], F::Float(1.0));
    let F::Angle(w) = stage_fixed["w"] else { panic!() };
    assert!((w - 1.569).abs() < 0.01, "expected preserved heading 1.569, got {w}");
    // Confirm stage 0 so timeout doesn't end it, then verify 350400 is still active past 3500 ms.
    let srv_fixed = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":10, "stage":0,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":1.569,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, srv_fixed, false).1.is_none());
    assert!(sandbox.wait(3500).is_empty(), "350400 lockon window must stay fixed at 4900 ms");
    assert_eq!(sandbox.wait(1400), ["end 350400 type 0"]);
    let srv_fixed_end = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":10, "type":0,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":1.569
    });
    assert!(sandbox.packet(END.0, END.1, srv_fixed_end, false).1.is_none());

    // 2. Fast double-tap (like estars.txt): lockon + cast happen before server replies to 350400.
    let loc1 = json!({"type":0, "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":500.0,"y":600.0,"z":700.0}, "w":1.569});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, loc1, false).1.is_some());
    let start1 = json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0});
    assert!(sandbox.packet("C_START_SKILL", 7, start1, false).1.is_some());
    let st1 = sandbox.received(STAGE.0, STAGE.1);
    assert_eq!(skill(&st1).unwrap().id, 350400);
    assert_eq!(st1["speed"], F::Float(1.0));
    assert_eq!(st1["projectileSpeed"], F::Float(1.0));
    let F::Angle(w1) = st1["w"] else { panic!() };
    assert!((w1 - 1.569).abs() < 0.01, "expected preserved heading 1.569, got {w1}");

    // +100 ms: first C_CAN_LOCKON_TARGET is forwarded AND answered immediately with success:true.
    assert!(sandbox.wait(100).is_empty());
    let query = json!({"skill":350400, "unk":0, "target":777});
    assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, query.clone(), false).1.is_some());
    assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"]);
    // Repeated C_CAN_LOCKON_TARGET for the same target is forwarded without duplicate fake reply.
    assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, query, false).1.is_some());
    assert!(sandbox.shown().is_empty());

    // +120 ms: cast 350410 before server S_ACTION_STAGE 350400 arrives.
    assert!(sandbox.wait(20).is_empty());
    let cast10 = json!({"skill":350410, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":1.609});
    assert!(sandbox.packet("C_START_SKILL", 7, cast10, false).1.is_some());
    let cast_packets = std::mem::take(&mut sandbox.dispatch.emitted_packets);
    let end_op = sandbox.dispatch.opcode_for_name(END.0).unwrap();
    let stage_op = sandbox.dispatch.opcode_for_name(STAGE.0).unwrap();
    assert_eq!(cast_packets.len(), 2);
    assert_eq!(cast_packets[0].opcode, end_op);
    assert_eq!(cast_packets[1].opcode, stage_op);
    let end35 = sandbox.dispatch.parse_packet(END.0, Some(END.1), &cast_packets[0].data).unwrap();
    assert_eq!(skill(&end35).unwrap().id, 350400);
    assert_eq!(end35["type"], F::Int32(36));
    let st35_10 = sandbox.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &cast_packets[1].data).unwrap();
    assert_eq!(skill(&st35_10).unwrap().id, 350410);
    assert_eq!(st35_10["speed"], F::Float(1.0));
    assert_eq!(st35_10["projectileSpeed"], F::Float(1.0));

    // +140 ms: server S_ACTION_STAGE 350400 silenced.
    assert!(sandbox.wait(20).is_empty());
    let srv_35_0 = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":20, "stage":0,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":1.569,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, srv_35_0, false).1.is_none());

    // +240 ms: both delayed server S_CAN_LOCKON_TARGET success:true replies are silenced.
    assert!(sandbox.wait(100).is_empty());
    let srv_lock = json!({"skill":350400, "unk":0, "target":777, "success":true});
    assert!(sandbox.packet("S_CAN_LOCKON_TARGET", 3, srv_lock.clone(), false).1.is_none());
    assert!(sandbox.packet("S_CAN_LOCKON_TARGET", 3, srv_lock, false).1.is_none());

    // +260 ms: server S_ACTION_END 350400 type:36 and S_ACTION_STAGE 350410 are silenced and confirm local 350410.
    assert!(sandbox.wait(20).is_empty());
    let srv_end_35_0 = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":20, "type":36,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":1.569
    });
    assert!(sandbox.packet(END.0, END.1, srv_end_35_0, false).1.is_none());
    let srv_35_10 = json!({
        "skill":350410, "gameId":111, "templateId":11007, "id":21, "stage":0,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":1.609,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, srv_35_10, false).1.is_none());

    // Walk during 350410 (140 ms already elapsed out of ceil(1433 / (165 / 105)) = 912 ms).
    let walked = json!({"type":0, "loc":{"x":560.0,"y":680.0,"z":700.0}, "dest":{"x":560.0,"y":680.0,"z":700.0}, "w":1.2});
    assert!(sandbox.packet("C_PLAYER_LOCATION", 5, walked, false).1.is_some());
    assert!(sandbox.wait(771).is_empty());
    let _ = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
    let now = sandbox.time.load(Ordering::Relaxed);
    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
    let end_10 = sandbox.received(END.0, END.1);
    assert_eq!(skill(&end_10).unwrap().id, 350410);
    assert_eq!(end_10["type"], F::Int32(0));
    let F::Vec3(end_loc) = end_10["loc"] else { panic!() };
    assert!((end_loc.x - 560.0).abs() < 0.01 && (end_loc.y - 680.0).abs() < 0.01, "{end_loc:?}");

    let srv_end_10 = json!({
        "skill":350410, "gameId":111, "templateId":11007, "id":21, "type":0,
        "loc":{"x":560.0,"y":680.0,"z":700.0}, "w":1.2
    });
    assert!(sandbox.packet(END.0, END.1, srv_end_10, false).1.is_none());
}

#[test]
fn priest_energy_stars_cancel_denial_rejection_and_scope_guards() {
    // 1. C_CANCEL_SKILL 350410 type:1 ends local 350400 with type 1 and silences late server packets.
    let Some(mut sandbox) = priest_sandbox(11007, 110, 55) else { return; };
    assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500,"y":600,"z":700}, "w":0.0}), false).1.is_some());
    assert_eq!(sandbox.shown(), ["play 350400 part 0"]);
    assert!(sandbox.packet("C_CANCEL_SKILL", 3, json!({"skill":350410, "type":1}), false).1.is_some());
    assert_eq!(sandbox.shown(), ["end 350400 type 1"]);
    let srv_35_0 = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":30, "stage":0,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":0.0,
        "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
    });
    assert!(sandbox.packet(STAGE.0, STAGE.1, srv_35_0, false).1.is_none());
    let srv_cancel_end = json!({
        "skill":350400, "gameId":111, "templateId":11007, "id":30, "type":1,
        "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0
    });
    assert!(sandbox.packet(END.0, END.1, srv_cancel_end, false).1.is_none());

    // 2. Server S_CAN_LOCKON_TARGET success:false passes through to the client.
    assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500,"y":600,"z":700}, "w":0.0}), false).1.is_some());
    assert_eq!(sandbox.shown(), ["play 350400 part 0"]);
    assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":888}), false).1.is_some());
    assert_eq!(sandbox.shown(), ["lock 350400 target 888 ok true"]);
    assert!(sandbox
        .packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":888, "success":false}), false)
        .1
        .is_some(), "server lockon denial must pass through");

    // 3. Server S_CANNOT_START_SKILL 350400 ends local 350400 immediately with type 99.
    let Some(mut rej_box) = priest_sandbox(11007, 110, 55) else { return; };
    assert!(rej_box.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500,"y":600,"z":700}, "w":0.0}), false).1.is_some());
    assert_eq!(rej_box.shown(), ["play 350400 part 0"]);
    assert!(rej_box
        .packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":350400}}), false)
        .1
        .is_none());
    assert_eq!(rej_box.shown(), ["end 350400 type 99"]);

    // 4. Scope guards: all Priest lock-ons (19/30/33/35/37/41) and evades (26/38) are played locally;
    // Priest Retaliate (25) and other classes' lock-on / forceClip skills remain untouched.
    let rules = Rules::load().unwrap();
    let priest = rules.for_template(11007).unwrap().unwrap();
    for id in [
        190900, 190910, 193000, 193010, 193100, 193110, 193200, 193210,
        261000, 300800, 300810, 330300, 330310, 350400, 350410, 370200, 370210,
        380100, 410200, 410210,
    ] {
        assert!(data::played(&rules.skill(&priest, id).unwrap()), "Priest {id} must be played");
    }
    assert!(rules.skill(&priest, 250100).is_none(), "Priest Retaliate stays disabled in preset");
    let slayer = rules.for_template(10103).unwrap().unwrap();
    assert!(!data::played(&rules.skill(&slayer, 150100).unwrap()), "Slayer forceClip stays unplayed");
    let sorcerer = rules.for_template(10105).unwrap().unwrap();
    assert!(!data::played(&rules.skill(&sorcerer, 70100).unwrap()), "Sorcerer forceClip stays unplayed");
    assert!(!data::played(&rules.skill(&sorcerer, 200100).unwrap()), "Sorcerer lockon stays unplayed");
    let mystic = rules.for_template(10108).unwrap().unwrap();
    assert!(!data::played(&rules.skill(&mystic, 50100).unwrap()), "Mystic lockon stays unplayed");
}

#[test]
fn priest_energy_stars_works_across_10_to_200ms_ping() {
    let Some(_probe) = Sandbox::with_ping(10.0, 2.0) else { return; };

    enum Event {
        LockQuery,
        Cast10,
        Walk,
        CancelLockon,
        PressStart,
        ServerStage { id: u32, skill: u32, w: f64 },
        ServerEnd { id: u32, skill: u32, reason: i32, w: f64 },
        ServerLockon { target: u64, success: bool },
        ServerCooldown { skill: u32, cooldown: u32 },
        LocalEndCheck,
    }

    let server_stage_json = |id: u32, skill_id: u32, w: f64| {
        json!({
            "skill":skill_id, "gameId":111, "templateId":11007, "id":id, "stage":0,
            "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":w,
            "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
        })
    };
    let server_end_json = |id: u32, skill_id: u32, reason: i32, w: f64| {
        json!({
            "skill":skill_id, "gameId":111, "templateId":11007, "id":id, "type":reason,
            "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":w
        })
    };

    // 1. Double-tap & hold matrix across 10..=200 ms ping (including same-ms tie orderings at 100 ms).
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (30, 5), (50, 8), (100, 10), (140, 10), (200, 20)] {
        for cast_at_ms in [120u64, 160, 600] {
            let server_first_orders: &[bool] = if ping_ms == 100 { &[false, true] } else { &[false] };
            for &server_first in server_first_orders {
                let mut sandbox = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
                open_chat(&mut sandbox);

                let ctx = format!("ping={ping_ms} jitter={jitter_ms} cast_at={cast_at_ms} server_first={server_first}");
                let loc0 = json!({"type":0, "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":500.0,"y":600.0,"z":700.0}, "w":1.569});
                assert!(sandbox.packet("C_PLAYER_LOCATION", 5, loc0, false).1.is_some(), "{ctx}");
                let start0 = json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0});
                assert!(sandbox.packet("C_START_SKILL", 7, start0, false).1.is_some(), "{ctx}");
                let st0 = sandbox.received(STAGE.0, STAGE.1);
                assert_eq!(skill(&st0).unwrap().id, 350400, "{ctx}");
                assert_eq!(st0["speed"], F::Float(1.0), "{ctx}");
                assert_eq!(st0["projectileSpeed"], F::Float(1.0), "{ctx}");
                let F::Angle(w0) = st0["w"] else { panic!("{ctx}") };
                assert!((w0 - 1.569).abs() < 0.01, "{ctx}: expected heading 1.569, got {w0}");

                let mut events = vec![
                    (ping_ms, if server_first { 0u8 } else { 2 }, Event::ServerStage { id: 10, skill: 350400, w: 1.569 }),
                    (100, 1, Event::LockQuery),
                    (100 + ping_ms, 1, Event::ServerLockon { target: 777, success: true }),
                    (cast_at_ms, 1, Event::Cast10),
                    (cast_at_ms + ping_ms, 1, Event::ServerCooldown { skill: 350400, cooldown: 13300 }),
                    (cast_at_ms + ping_ms, 2, Event::ServerEnd { id: 10, skill: 350400, reason: 36, w: 1.569 }),
                    (cast_at_ms + ping_ms, 3, Event::ServerStage { id: 11, skill: 350410, w: 1.609 }),
                    (cast_at_ms + 300, 1, Event::Walk),
                    (cast_at_ms + 912, 0, Event::LocalEndCheck),
                    (cast_at_ms + ping_ms + 912, 1, Event::ServerEnd { id: 11, skill: 350410, reason: 0, w: 1.2 }),
                    (cast_at_ms + ping_ms + 950, 9, Event::LocalEndCheck),
                ];
                events.sort_by_key(|(t, prio, _)| (*t, *prio));

                let mut t = 0u64;
                let mut saw_local_end = false;
                let mut idx = 0;
                while idx < events.len() {
                    let next_t = events[idx].0;
                    if next_t > t {
                        let emitted = sandbox.wait(next_t - t);
                        assert!(emitted.is_empty(), "{ctx} at t={next_t}: unexpected {emitted:?}");
                        t = next_t;
                    }
                    match &events[idx].2 {
                        Event::LockQuery => {
                            let query = json!({"skill":350400, "unk":0, "target":777});
                            assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, query, false).1.is_some(), "{ctx}");
                            assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"], "{ctx}");
                        }
                        Event::Cast10 => {
                            let cast10 = json!({"skill":350410, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":1.609});
                            assert!(sandbox.packet("C_START_SKILL", 7, cast10, false).1.is_some(), "{ctx}");
                            assert_eq!(sandbox.shown(), ["end 350400 type 36", "play 350410 part 0"], "{ctx}");
                        }
                        Event::Walk => {
                            let walked = json!({"type":0, "loc":{"x":560.0,"y":680.0,"z":700.0}, "dest":{"x":560.0,"y":680.0,"z":700.0}, "w":1.2});
                            assert!(sandbox.packet("C_PLAYER_LOCATION", 5, walked, false).1.is_some(), "{ctx}");
                            assert!(sandbox.shown().is_empty(), "{ctx}");
                        }
                        Event::ServerStage { id, skill: s, w } => {
                            assert!(sandbox.packet(STAGE.0, STAGE.1, server_stage_json(*id, *s, *w), false).1.is_none(), "{ctx}");
                            assert!(sandbox.shown().is_empty(), "{ctx}");
                        }
                        Event::ServerEnd { id, skill: s, reason, w } => {
                            assert!(sandbox.packet(END.0, END.1, server_end_json(*id, *s, *reason, *w), false).1.is_none(), "{ctx}");
                            assert!(sandbox.shown().is_empty(), "{ctx}");
                        }
                        Event::ServerLockon { target, success } => {
                            let srv_lock = json!({"skill":350400, "unk":0, "target":target, "success":success});
                            assert!(sandbox.packet("S_CAN_LOCKON_TARGET", 3, srv_lock, false).1.is_none(), "{ctx}");
                            assert!(sandbox.shown().is_empty(), "{ctx}");
                        }
                        Event::ServerCooldown { skill: s, cooldown } => {
                            let cd = json!({"skill":s, "cooldown":cooldown});
                            let (_, forwarded) = sandbox.packet("S_START_COOLTIME_SKILL", 3, cd, false);
                            let raw = forwarded.expect("cooldown must pass through");
                            let parsed = sandbox.dispatch.parse_packet("S_START_COOLTIME_SKILL", Some(3), &raw).unwrap();
                            assert_eq!(integer(&parsed, "cooldown"), Some(u64::from(*cooldown) - ping_ms), "{ctx}");
                        }
                        Event::LocalEndCheck if !saw_local_end => {
                            let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
                            let _ = now;
                            // LocalEndCheck fires at exact cast_at_ms + 912 via sandbox.wait(1) check above?
                            // Undo wait already ran to next_t: check via direct advance without double-ticking.
                            unreachable!("handled below");
                        }
                        Event::LocalEndCheck => {
                            assert!(sandbox.shown().is_empty(), "{ctx}");
                        }
                        Event::CancelLockon | Event::PressStart => unreachable!(),
                    }
                    // When the next event is the exact LocalEndCheck for cast_at_ms + 912, advance to it explicitly.
                    if let Some((end_t, _, Event::LocalEndCheck)) = events.get(idx + 1) {
                        if !saw_local_end {
                            if *end_t > t + 1 {
                                let emitted = sandbox.wait(*end_t - t - 1);
                                assert!(emitted.is_empty(), "{ctx} before local end at {end_t}: {emitted:?}");
                                t = *end_t - 1;
                            }
                            if *end_t > t {
                                let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
                                sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
                                t += 1;
                            }
                            let end10 = sandbox.received(END.0, END.1);
                            assert_eq!(skill(&end10).unwrap().id, 350410, "{ctx}");
                            assert_eq!(end10["type"], F::Int32(0), "{ctx}");
                            let F::Vec3(end_loc) = end10["loc"] else { panic!("{ctx}") };
                            assert!((end_loc.x - 560.0).abs() < 0.01 && (end_loc.y - 680.0).abs() < 0.01, "{ctx}: {end_loc:?}");
                            saw_local_end = true;
                            idx += 2;
                            continue;
                        }
                    }
                    idx += 1;
                }
                assert!(saw_local_end, "{ctx}");

                // Cooldown gating check on the estars.txt double-tap timing (160 ms) for every ping.
                if cast_at_ms == 160 && !server_first {
                    let cd_expiry = cast_at_ms + 13300;
                    let jump_to_before = cd_expiry - 1 - t;
                    let now = sandbox.time.fetch_add(jump_to_before, Ordering::Relaxed) + jump_to_before;
                    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
                    let early = json!({"skill":350400, "loc":{"x":560.0,"y":680.0,"z":700.0}, "w":0.0});
                    assert!(sandbox.packet("C_START_SKILL", 7, early.clone(), false).1.is_none(), "{ctx}: must block 1ms before cd expiry");
                    assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 350400"], "{ctx}");

                    let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
                    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
                    assert!(sandbox.packet("C_START_SKILL", 7, early, false).1.is_some(), "{ctx}: must allow at cd expiry");
                    assert_eq!(sandbox.shown(), ["play 350400 part 0"], "{ctx}");
                }
            }
        }
    }

    // 2. Cancel + immediate recast race across 10, 100, and 200 ms ping.
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (100, 10), (200, 20)] {
        let mut sandbox = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
        open_chat(&mut sandbox);
        let ctx = format!("cancel-recast ping={ping_ms}");

        assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0}), false).1.is_some(), "{ctx}");
        assert_eq!(sandbox.shown(), ["play 350400 part 0"], "{ctx}");

        let mut events = vec![
            (ping_ms, 0u8, Event::ServerStage { id: 20, skill: 350400, w: 0.0 }),
            (50, 1, Event::CancelLockon),
            (50 + ping_ms, 2, Event::ServerEnd { id: 20, skill: 350400, reason: 1, w: 0.0 }),
            (100, 1, Event::PressStart),
            (100 + ping_ms, 2, Event::ServerStage { id: 21, skill: 350400, w: 0.0 }),
            (200, 1, Event::LockQuery),
            (200 + ping_ms, 2, Event::ServerLockon { target: 777, success: true }),
            (260, 1, Event::Cast10),
            (260 + ping_ms, 2, Event::ServerEnd { id: 21, skill: 350400, reason: 36, w: 0.0 }),
            (260 + ping_ms, 3, Event::ServerStage { id: 22, skill: 350410, w: 1.609 }),
            (260 + 912, 0, Event::LocalEndCheck),
            (260 + ping_ms + 912, 2, Event::ServerEnd { id: 22, skill: 350410, reason: 0, w: 1.609 }),
        ];
        events.sort_by_key(|(t, prio, _)| (*t, *prio));

        let mut t = 0u64;
        let mut saw_local_end = false;
        let mut idx = 0;
        while idx < events.len() {
            if let Event::LocalEndCheck = events[idx].2 {
                let end_t = events[idx].0;
                if end_t > t + 1 {
                    let emitted = sandbox.wait(end_t - t - 1);
                    assert!(emitted.is_empty(), "{ctx} before local end at {end_t}: {emitted:?}");
                    t = end_t - 1;
                }
                if end_t > t {
                    let now = sandbox.time.fetch_add(1, Ordering::Relaxed) + 1;
                    sandbox.runtime.clone().advance(&mut sandbox.dispatch, now).unwrap();
                    t += 1;
                }
                assert_eq!(sandbox.shown(), ["end 350410 type 0"], "{ctx}");
                saw_local_end = true;
                idx += 1;
                continue;
            }
            let next_t = events[idx].0;
            if next_t > t {
                let emitted = sandbox.wait(next_t - t);
                assert!(emitted.is_empty(), "{ctx} at t={next_t}: unexpected {emitted:?}");
                t = next_t;
            }
            match &events[idx].2 {
                Event::CancelLockon => {
                    assert!(sandbox.packet("C_CANCEL_SKILL", 3, json!({"skill":350410, "type":1}), false).1.is_some(), "{ctx}");
                    assert_eq!(sandbox.shown(), ["end 350400 type 1"], "{ctx}");
                }
                Event::PressStart => {
                    assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0}), false).1.is_some(), "{ctx}");
                    assert_eq!(sandbox.shown(), ["play 350400 part 0"], "{ctx}");
                }
                Event::LockQuery => {
                    assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":777}), false).1.is_some(), "{ctx}");
                    assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"], "{ctx}");
                }
                Event::Cast10 => {
                    assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350410, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":1.609}), false).1.is_some(), "{ctx}");
                    assert_eq!(sandbox.shown(), ["end 350400 type 36", "play 350410 part 0"], "{ctx}");
                }
                Event::ServerStage { id, skill: s, w } => {
                    assert!(sandbox.packet(STAGE.0, STAGE.1, server_stage_json(*id, *s, *w), false).1.is_none(), "{ctx}");
                    assert!(sandbox.shown().is_empty(), "{ctx}");
                }
                Event::ServerEnd { id, skill: s, reason, w } => {
                    assert!(sandbox.packet(END.0, END.1, server_end_json(*id, *s, *reason, *w), false).1.is_none(), "{ctx}");
                    assert!(sandbox.shown().is_empty(), "{ctx}");
                }
                Event::ServerLockon { target, success } => {
                    assert!(sandbox.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":target, "success":success}), false).1.is_none(), "{ctx}");
                    assert!(sandbox.shown().is_empty(), "{ctx}");
                }
                Event::Walk | Event::ServerCooldown { .. } | Event::LocalEndCheck => unreachable!(),
            }
            idx += 1;
        }
        assert!(saw_local_end, "{ctx}");
    }

    // 3. Server lockon denial + re-lock recovery across 10, 100, and 200 ms ping.
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (100, 10), (200, 20)] {
        let mut sandbox = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
        open_chat(&mut sandbox);
        let ctx = format!("denial-relock ping={ping_ms}");

        assert!(sandbox.packet("C_START_SKILL", 7, json!({"skill":350400, "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":0.0}), false).1.is_some(), "{ctx}");
        assert_eq!(sandbox.shown(), ["play 350400 part 0"], "{ctx}");
        let srv_stage_t = ping_ms;
        if srv_stage_t < 100 {
            assert!(sandbox.wait(srv_stage_t).is_empty(), "{ctx}");
            assert!(sandbox.packet(STAGE.0, STAGE.1, server_stage_json(30, 350400, 0.0), false).1.is_none(), "{ctx}");
            assert!(sandbox.wait(100 - srv_stage_t).is_empty(), "{ctx}");
            assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":777}), false).1.is_some(), "{ctx}");
            assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"], "{ctx}");
        } else {
            assert!(sandbox.wait(100).is_empty(), "{ctx}");
            assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":777}), false).1.is_some(), "{ctx}");
            assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"], "{ctx}");
            if srv_stage_t > 100 {
                assert!(sandbox.wait(srv_stage_t - 100).is_empty(), "{ctx}");
            }
            assert!(sandbox.packet(STAGE.0, STAGE.1, server_stage_json(30, 350400, 0.0), false).1.is_none(), "{ctx}");
        }
        assert!(sandbox.wait(100).is_empty(), "{ctx}");
        assert!(
            sandbox
                .packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":777, "success":false}), false)
                .1
                .is_some(),
            "{ctx}: denial must pass through"
        );
        assert!(sandbox.wait(50).is_empty(), "{ctx}");
        assert!(sandbox.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":350400, "unk":0, "target":777}), false).1.is_some(), "{ctx}");
        assert_eq!(sandbox.shown(), ["lock 350400 target 777 ok true"], "{ctx}: re-lock after denial must emit success:true");
    }
}

#[test]
fn priest_all_lockons_work_across_10_to_200ms_ping() {
    let Some(_probe) = Sandbox::with_ping(10.0, 2.0) else { return; };

    let srv_stage = |id: u32, skill_id: u32, stage: u32, speed: f64, w: f64| {
        json!({
            "skill":skill_id, "gameId":111, "templateId":11007, "id":id, "stage":stage,
            "loc":{"x":500.0,"y":600.0,"z":700.0}, "dest":{"x":0.0,"y":0.0,"z":0.0}, "w":w,
            "speed":speed, "projectileSpeed":speed, "effectScale":1.0, "animSeq":[]
        })
    };
    let srv_end = |id: u32, skill_id: u32, reason: i32, w: f64| {
        json!({
            "skill":skill_id, "gameId":111, "templateId":11007, "id":id, "type":reason,
            "loc":{"x":500.0,"y":600.0,"z":700.0}, "w":w
        })
    };
    let aspd = 165.0_f64 / 105.0; // 110 + 55

    // 1. Healing Immersion (370200/370210 with cooldown:0 reset), Plague (300800/300810 multi-target + denial),
    //    Lullaby (330300/330310 2-stage [300, 1433]), Mass Divine Intervention (410200/410210 stationary),
    //    and regular Focus Heal (190900/190910 stationary + chain to Healing Circle 30730) across 10..=200 ms ping.
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (30, 5), (50, 8), (100, 10), (140, 10), (200, 20)] {
        // --- A. Healing Immersion (370200 -> 370210) with cooldown reset (`cooldown: 13300` then `cooldown: 0`) ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            sb.packet(
                "S_PARTY_MEMBER_LIST",
                7,
                json!({"members":[{"serverId":1,"playerId":7770,"gameId":777,"name":"Ally","class":0,"online":true}]}),
                false,
            );
            let ctx = format!("immersion ping={ping_ms}");
            assert!(sb.packet("C_PLAYER_LOCATION", 5, json!({"type":0,"loc":{"x":500,"y":600,"z":700},"dest":{"x":500,"y":600,"z":700},"w":-0.439}), false).1.is_some());
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            let st0 = sb.received(STAGE.0, STAGE.1);
            assert_eq!(skill(&st0).unwrap().id, 370200, "{ctx}");
            let F::Angle(w0) = st0["w"] else { panic!("{ctx}") };
            assert!((w0 - (-0.439)).abs() < 0.01, "{ctx}: preserved heading");

            // At 160 ms double-tap with lock-on at 100 ms; server 370200 stage arrives at `ping_ms`.
            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 0, 1),                // srv stage 370200
                (100, 1, 2),                    // C_CAN_LOCKON_TARGET
                (100 + ping_ms, 1, 3),          // srv lockon true
                (160, 1, 4),                    // C_START_SKILL 370210
                (160 + ping_ms, 1, 5),          // srv cd 13300 + end 36 + cd 0 + stage 370210
                (160 + 971, 0, 6),              // local end 370210 (ceil(1433 / (155/105)) = 971)
                (160 + ping_ms + 971, 1, 7),    // srv end 370210
            ];
            events.sort_by_key(|e| (e.0, e.1));
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 6 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["end 370210 type 0"], "{ctx}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(10, 370200, 0, 1.0, -0.439), false).1.is_none(), "{ctx}"),
                    2 => {
                        assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":777}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["lock 370200 target 777 ok true"], "{ctx}");
                    }
                    3 => assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":777,"success":true}), false).1.is_none(), "{ctx}"),
                    4 => {
                        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370210,"loc":{"x":500,"y":600,"z":700},"w":0.291}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["end 370200 type 36", "play 370210 part 0"], "{ctx}");
                    }
                    5 => {
                        assert!(sb.packet("S_START_COOLTIME_SKILL", 3, json!({"skill":370200,"cooldown":13300}), false).1.is_some(), "{ctx}");
                        assert!(sb.packet(END.0, END.1, srv_end(10, 370200, 36, -0.439), false).1.is_none(), "{ctx}");
                        assert!(sb.packet("S_START_COOLTIME_SKILL", 3, json!({"skill":370200,"cooldown":0}), false).1.is_some(), "{ctx}");
                        assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(11, 370210, 0, 1.0, -0.439), false).1.is_none(), "{ctx}");
                    }
                    7 => assert!(sb.packet(END.0, END.1, srv_end(11, 370210, 0, -0.439), false).1.is_none(), "{ctx}"),
                    _ => unreachable!(),
                }
            }
            // Cooldown reset (`cooldown: 0`) lets the player immediately recast 370200 locally.
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some(), "{ctx}");
            assert_eq!(sb.shown(), ["play 370200 part 0"], "{ctx}: recast after reset must succeed");
            // `disableOnAbnormal: 805800` leaves 370200 to the server.
            assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":370210,"type":1}), false).1.is_some());
            assert_eq!(sb.shown(), ["end 370200 type 1"]);
            buff(&mut sb, "S_ABNORMALITY_BEGIN", 805800);
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert!(sb.shown().is_empty(), "{ctx}: buff 805800 must leave 370200 to server");
        }

        // --- B. Plague (300800 -> 300810) multi-target lock-on with mixed allow/deny ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("plague ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":300800,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["play 300800 part 0"], "{ctx}");

            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 0, 1),
                (100, 1, 2),                    // lock 701, 702, 703
                (100 + ping_ms, 1, 3),          // srv 701:true, 702:true, 703:false
                (160, 1, 4),                    // cast 300810
                (160 + ping_ms, 1, 5),          // srv end 36 + stage 300810
                (160 + 912, 0, 6),              // local end 300810
                (160 + ping_ms + 912, 1, 7),    // srv end 300810
            ];
            events.sort_by_key(|e| (e.0, e.1));
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 6 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["end 300810 type 0"], "{ctx}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(20, 300800, 0, 1.0, 0.0), false).1.is_none(), "{ctx}"),
                    2 => {
                        for target in [701u64, 702, 703] {
                            assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":300800,"unk":0,"target":target}), false).1.is_some(), "{ctx}");
                        }
                        assert_eq!(
                            sb.shown(),
                            [
                                "lock 300800 target 701 ok true",
                                "lock 300800 target 702 ok true",
                                "lock 300800 target 703 ok true",
                            ],
                            "{ctx}"
                        );
                    }
                    3 => {
                        assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":300800,"unk":0,"target":701,"success":true}), false).1.is_none(), "{ctx}");
                        assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":300800,"unk":0,"target":702,"success":true}), false).1.is_none(), "{ctx}");
                        assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":300800,"unk":0,"target":703,"success":false}), false).1.is_some(), "{ctx}: denial passes through");
                    }
                    4 => {
                        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":300810,"loc":{"x":500,"y":600,"z":700},"w":0.284}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["end 300800 type 36", "play 300810 part 0"], "{ctx}");
                    }
                    5 => {
                        assert!(sb.packet(END.0, END.1, srv_end(20, 300800, 36, 0.0), false).1.is_none(), "{ctx}");
                        assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(21, 300810, 0, 1.0, 0.284), false).1.is_none(), "{ctx}");
                    }
                    7 => assert!(sb.packet(END.0, END.1, srv_end(21, 300810, 0, 0.284), false).1.is_none(), "{ctx}"),
                    _ => unreachable!(),
                }
            }
        }

        // --- C. Ishara's Lullaby (330300 -> 330310, 2-stage cast [300, 1433] = 191 + 912 ms at 110+55) ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("lullaby ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":330300,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["play 330300 part 0"], "{ctx}");

            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 0, 1),
                (100, 1, 2),
                (100 + ping_ms, 1, 3),
                (160, 1, 4),                       // cast 330310 stage 0
                (160 + ping_ms, 1, 5),             // srv end 36 + stage 0
                (160 + 191, 0, 6),                 // local stage 1
                (160 + ping_ms + 191, 1, 7),       // srv stage 1
                (160 + 191 + 912, 0, 8),           // local end 330310
                (160 + ping_ms + 191 + 912, 1, 9), // srv end 330310
            ];
            events.sort_by_key(|e| (e.0, e.1));
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 6 || kind == 8 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    let expected = if kind == 6 { "play 330310 part 1" } else { "end 330310 type 0" };
                    assert_eq!(sb.shown(), [expected], "{ctx}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(30, 330300, 0, 1.0, 0.0), false).1.is_none(), "{ctx}"),
                    2 => {
                        assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":330300,"unk":0,"target":777}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["lock 330300 target 777 ok true"], "{ctx}");
                    }
                    3 => assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":330300,"unk":0,"target":777,"success":true}), false).1.is_none(), "{ctx}"),
                    4 => {
                        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":330310,"loc":{"x":500,"y":600,"z":700},"w":0.284}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["end 330300 type 36", "play 330310 part 0"], "{ctx}");
                    }
                    5 => {
                        assert!(sb.packet(END.0, END.1, srv_end(30, 330300, 36, 0.0), false).1.is_none(), "{ctx}");
                        assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(31, 330310, 0, 1.0, 0.284), false).1.is_none(), "{ctx}");
                    }
                    7 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(31, 330310, 1, 1.0, 0.284), false).1.is_none(), "{ctx}"),
                    9 => assert!(sb.packet(END.0, END.1, srv_end(31, 330310, 0, 0.284), false).1.is_none(), "{ctx}"),
                    _ => unreachable!(),
                }
            }
        }

        // --- D. Mass Divine Intervention (410200 -> 410210: stationary ASPD-scaled cast, 615 ms) ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            sb.packet(
                "S_PARTY_MEMBER_LIST",
                7,
                json!({"members":[{"serverId":1,"playerId":8010,"gameId":801,"name":"Tank","class":1,"online":true}]}),
                false,
            );
            let ctx = format!("mdi ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":410200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["play 410200 part 0"], "{ctx}");

            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 0, 1),
                (100, 1, 2),
                (100 + ping_ms, 1, 3),
                (160, 1, 4),
                (160 + ping_ms, 1, 5),
                (160 + 615, 0, 6),           // ceil(966 / (165/105)) = 615
                (160 + ping_ms + 615, 1, 7),
            ];
            events.sort_by_key(|e| (e.0, e.1));
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 6 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["end 410210 type 0"], "{ctx}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(40, 410200, 0, 1.0, 0.0), false).1.is_none(), "{ctx}"),
                    2 => {
                        assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":410200,"unk":0,"target":801}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["lock 410200 target 801 ok true"], "{ctx}");
                    }
                    3 => assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":410200,"unk":0,"target":801,"success":true}), false).1.is_none(), "{ctx}"),
                    4 => {
                        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":410210,"loc":{"x":500,"y":600,"z":700},"w":0.5}), false).1.is_some(), "{ctx}");
                        let packets = std::mem::take(&mut sb.dispatch.emitted_packets);
                        assert_eq!(packets.len(), 2, "{ctx}");
                        let st10 = sb.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &packets[1].data).unwrap();
                        assert_eq!(skill(&st10).unwrap().id, 410210, "{ctx}");
                        let F::Float(spd) = st10["speed"] else { panic!("{ctx}") };
                        assert!((f64::from(spd) - aspd).abs() < 0.005, "{ctx}: expected {aspd}, got {spd}");
                    }
                    5 => {
                        assert!(sb.packet(END.0, END.1, srv_end(40, 410200, 36, 0.0), false).1.is_none(), "{ctx}");
                        assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(41, 410210, 0, aspd, 0.5), false).1.is_none(), "{ctx}");
                    }
                    7 => assert!(sb.packet(END.0, END.1, srv_end(41, 410210, 0, 0.5), false).1.is_none(), "{ctx}"),
                    _ => unreachable!(),
                }
            }
        }

        // --- E. Focus Heal Velocity (193000 -> 193010): auto-cast after 701/aspd, fast double-tap, and stale 193010 guard ---
            // E1. Single-tap auto-cast matching focusheal.txt (4 targets, repeated lockon scan ticks,
            //     193000 ends at ceil(701 / 1.47619) = 475 ms, client auto-sends 193010 at +1 ms,
            //     cooldown 1662 on 193000/193010/190900/190910, 193010 ends at ceil(1360 / 1.47619) = 922 ms).
            {
                let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
                open_chat(&mut sb);
                let ctx = format!("fh-velocity-auto ping={ping_ms}");
                assert!(sb.packet("C_PLAYER_LOCATION", 5, json!({"type":0,"loc":{"x":500,"y":600,"z":700},"dest":{"x":500,"y":600,"z":700},"w":-0.439}), false).1.is_some());
                assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
                let st0 = sb.received(STAGE.0, STAGE.1);
                assert_eq!(skill(&st0).unwrap().id, 193000, "{ctx}");
                assert_eq!(st0["speed"], F::Float(1.0), "{ctx}");
                let F::Angle(w0) = st0["w"] else { panic!("{ctx}") };
                assert!((w0 - (-0.439)).abs() < 0.01, "{ctx}: preserved heading");

                let mut events: Vec<(u64, u8, u8)> = vec![
                    (ping_ms, 0, 1),                 // srv stage 193000
                    (100, 1, 2),                     // 1st scan: 4 targets
                    (200, 1, 10),                    // 2nd scan: repeated 4 targets (no duplicate fake reply)
                    (100 + ping_ms, 2, 3),           // srv lockon true x4 (once per target)
                    (475, 0, 4),                     // local end 193000 type 0 (ceil(701 / 1.47619) = 475)
                    (476, 1, 5),                     // auto C_START_SKILL 193010
                    (475 + ping_ms, 1, 6),           // srv end 193000 type 0
                    (476 + ping_ms, 1, 7),           // srv stage 193010
                    (476 + 760 + ping_ms, 1, 11),    // srv cooldowns (1662 on 193010/190900/190910/193000)
                    (476 + 922, 0, 8),               // local end 193010 (ceil(1360 / 1.47619) = 922)
                    (476 + ping_ms + 922, 1, 9),     // srv end 193010
                ];
                events.sort_by_key(|e| (e.0, e.1));
                let mut t = 0u64;
                for (at, _, kind) in events {
                    if kind == 4 || kind == 8 {
                        if at > t + 1 {
                            assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                            t = at - 1;
                        }
                        if at > t {
                            let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                            sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                            t += 1;
                        }
                        let expected = if kind == 4 { "end 193000 type 0" } else { "end 193010 type 0" };
                        assert_eq!(sb.shown(), [expected], "{ctx}");
                        continue;
                    }
                    if at > t {
                        assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                        t = at;
                    }
                    match kind {
                        1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(50, 193000, 0, 1.0, -0.439), false).1.is_none(), "{ctx}"),
                        2 => {
                            for target in [901u64, 902, 903, 904] {
                                assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":target}), false).1.is_some(), "{ctx}");
                            }
                            assert_eq!(
                                sb.shown(),
                                [
                                    "lock 193000 target 901 ok true",
                                    "lock 193000 target 902 ok true",
                                    "lock 193000 target 903 ok true",
                                    "lock 193000 target 904 ok true",
                                ],
                                "{ctx}"
                            );
                        }
                        10 => {
                            for target in [901u64, 902, 903, 904] {
                                assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":target}), false).1.is_some(), "{ctx}");
                            }
                            assert!(sb.shown().is_empty(), "{ctx}: repeat scan ticks must not emit duplicate fake lockons");
                        }
                        3 => {
                            for target in [901u64, 902, 903, 904] {
                                assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":target,"success":true}), false).1.is_none(), "{ctx}");
                            }
                        }
                        5 => {
                            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193010,"loc":{"x":500,"y":600,"z":700},"w":-0.314}), false).1.is_some(), "{ctx}");
                            let st10 = sb.received(STAGE.0, STAGE.1);
                            assert_eq!(skill(&st10).unwrap().id, 193010, "{ctx}");
                            assert_eq!(st10["speed"], F::Float(1.0), "{ctx}");
                        }
                        6 => assert!(sb.packet(END.0, END.1, srv_end(50, 193000, 0, -0.439), false).1.is_none(), "{ctx}"),
                        7 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(51, 193010, 0, 1.0, -0.439), false).1.is_none(), "{ctx}"),
                        11 => {
                            for cd_skill in [193010u32, 190900, 190910, 193000] {
                                let (_, raw) = sb.packet("S_START_COOLTIME_SKILL", 3, json!({"skill":cd_skill,"cooldown":1662}), false);
                                let parsed = sb.dispatch.parse_packet("S_START_COOLTIME_SKILL", Some(3), &raw.unwrap()).unwrap();
                                assert_eq!(integer(&parsed, "cooldown"), Some(1662 - ping_ms), "{ctx}");
                            }
                        }
                        9 => assert!(sb.packet(END.0, END.1, srv_end(51, 193010, 0, -0.439), false).1.is_none(), "{ctx}"),
                        _ => unreachable!(),
                    }
                }
                // Cooldown gating matches focusheal.txt: blocked 1 ms before expiry, allowed at expiry.
                let cd_expiry = 476 + 760 + 1662;
                let jump = cd_expiry - 1 - t;
                let now = sb.time.fetch_add(jump, Ordering::Relaxed) + jump;
                sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_none(), "{ctx}");
                assert_eq!(sb.shown(), ["S_CANNOT_START_SKILL 193000"], "{ctx}");
                let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some(), "{ctx}");
                assert_eq!(sb.shown(), ["play 193000 part 0"], "{ctx}");
            }

        // E2. Focus Heal Velocity fast double-tap at 160 ms + chain to Healing Circle (30700 -> 30730).
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 55, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("fh-velocity-fast ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["play 193000 part 0"], "{ctx}");

            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 0, 1),
                (100, 1, 2),
                (100 + ping_ms, 1, 3),
                (160, 1, 4),
                (160 + ping_ms, 1, 5),
                (160 + 866, 0, 6),
                (160 + ping_ms + 866, 1, 7),
            ];
            events.sort_by_key(|e| (e.0, e.1));
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 6 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["end 193010 type 0"], "{ctx}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(52, 193000, 0, 1.0, 0.0), false).1.is_none(), "{ctx}"),
                    2 => {
                        assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":901}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["lock 193000 target 901 ok true"], "{ctx}");
                    }
                    3 => assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":901,"success":true}), false).1.is_none(), "{ctx}"),
                    4 => {
                        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193010,"loc":{"x":500,"y":600,"z":700},"w":0.4}), false).1.is_some(), "{ctx}");
                        assert_eq!(sb.shown(), ["end 193000 type 36", "play 193010 part 0"], "{ctx}");
                    }
                    5 => {
                        assert!(sb.packet(END.0, END.1, srv_end(52, 193000, 36, 0.0), false).1.is_none(), "{ctx}");
                        assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(53, 193010, 0, 1.0, 0.4), false).1.is_none(), "{ctx}");
                    }
                    7 => assert!(sb.packet(END.0, END.1, srv_end(53, 193010, 0, 0.4), false).1.is_none(), "{ctx}"),
                    _ => unreachable!(),
                }
            }
        }

        // E3. Interrupting 193000 with Backstep (380100) followed 7 ms later by stale 193010 must NOT cancel Backstep!
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("fh-stale-193010 ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["play 193000 part 0"], "{ctx}");
            assert!(sb.wait(200).is_empty(), "{ctx}");
            // Player interrupts 193000 with Backstep 380100.
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some(), "{ctx}");
            assert_eq!(sb.shown(), ["end 193000 type 6", "play 380100 part 0"], "{ctx}");
            // 7 ms later, client fires stale C_START_SKILL 193010: left to server, Backstep stays alive!
            assert!(sb.wait(7).is_empty(), "{ctx}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193010,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some(), "{ctx}");
            assert!(sb.shown().is_empty(), "{ctx}: stale 193010 must not cancel active Backstep");
            // Server rejects stale 193010 without affecting Backstep.
            assert!(sb.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":193010}}), false).1.is_none());
            assert!(sb.shown().is_empty(), "{ctx}");
            // Confirm Backstep so retries stop and Backstep completes naturally at 446 ms after start.
            assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(60, 380100, 0, 155.0 / 105.0, 0.0), false).1.is_none(), "{ctx}");
            assert!(sb.wait(438).is_empty(), "{ctx}");
            assert_eq!(sb.wait(1), ["end 380100 type 0"], "{ctx}");
        }
    }

    // 2. Regular Focus Heal (190900 -> 190910) keeps fixed 54.5s lock-on window, scales 190910 speed with ASPD,
    //    and chains into fast Healing Circle (30700 -> 30730).
    let mut sb = priest_sandbox_with_ping(11007, 110, 55, 140.0, 10.0).unwrap();
    open_chat(&mut sb);
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":190900,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    assert_eq!(sb.shown(), ["play 190900 part 0"]);
    assert!(sb.packet(STAGE.0, STAGE.1, srv_stage(70, 190900, 0, 1.0, 0.0), false).1.is_none());
    // Still active at +40000 ms (fixed 54545.45 ms, NOT divided by 1.571x = 34711 ms!).
    assert!(sb.wait(40_000).is_empty(), "190900 lock-on window must not shrink with ASPD");
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":190910,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    let packets = std::mem::take(&mut sb.dispatch.emitted_packets);
    assert_eq!(packets.len(), 2);
    let st10 = sb.dispatch.parse_packet(STAGE.0, Some(STAGE.1), &packets[1].data).unwrap();
    assert_eq!(skill(&st10).unwrap().id, 190910);
    let F::Float(spd) = st10["speed"] else { panic!() };
    assert!((f64::from(spd) - aspd).abs() < 0.005, "190910 expected {aspd}, got {spd}");
    // Pressing Healing Circle (30700) chains out of 190910 to 30730 locally!
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":30700,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    assert_eq!(sb.shown(), ["end 190910 type 4", "play 30730 part 0"]);
}

#[test]
fn priest_party_lockons_ignore_non_party_targets_and_track_membership() {
    let Some(mut sb) = priest_sandbox_with_ping(11007, 110, 45, 50.0, 5.0) else { return; };
    open_chat(&mut sb);

    // 1. Solo Priest: Healing Immersion (370200) must NOT fake-lock onto outsiders or self.
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    assert_eq!(sb.shown(), ["play 370200 part 0"]);
    for target in [999u64, 111] {
        assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":target}), false).1.is_some());
        assert!(sb.shown().is_empty(), "solo Healing Immersion must not fake-lock target {target}");
        assert!(
            sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":target,"success":false}), false)
                .1
                .is_some(),
            "server denial for target {target} must pass through"
        );
    }
    assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":370200,"type":1}), false).1.is_some());
    assert_eq!(sb.shown(), ["end 370200 type 1"]);

    // Same for Mass Divine Intervention (410200) when solo.
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":410200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    assert_eq!(sb.shown(), ["play 410200 part 0"]);
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":410200,"unk":0,"target":999}), false).1.is_some());
    assert!(sb.shown().is_empty(), "solo MDI must not fake-lock non-party targets");
    assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":410200,"type":1}), false).1.is_some());
    assert_eq!(sb.shown(), ["end 410200 type 1"]);

    // 2. Join a party/raid: member 777 has direct gameId, member 778 already spawned before list sent gameId=0.
    sb.packet(
        "S_SPAWN_USER",
        15,
        json!({"serverId":1,"playerId":7780,"gameId":778,"loc":{"x":510,"y":600,"z":700},"templateId":10101,"name":"LateId","alive":true}),
        false,
    );
    sb.packet(
        "S_PARTY_MEMBER_LIST",
        7,
        json!({"members":[
            {"serverId":1,"playerId":1110,"gameId":111,"name":"Me","class":6,"online":true},
            {"serverId":1,"playerId":7770,"gameId":777,"name":"Ally","class":0,"online":true},
            {"serverId":1,"playerId":7780,"gameId":0,"name":"LateId","class":0,"online":true}
        ]}),
        false,
    );

    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    assert_eq!(sb.shown(), ["play 370200 part 0"]);
    // Party members 777 and 778 lock immediately; outsider 999 and self 111 do not.
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":777}), false).1.is_some());
    assert_eq!(sb.shown(), ["lock 370200 target 777 ok true"]);
    assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":777,"success":true}), false).1.is_none());

    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":778}), false).1.is_some());
    assert_eq!(sb.shown(), ["lock 370200 target 778 ok true"]);
    assert!(sb.packet("S_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":778,"success":true}), false).1.is_none());

    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":999}), false).1.is_some());
    assert!(sb.shown().is_empty(), "outsider 999 must not lock during Healing Immersion");
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":111}), false).1.is_some());
    assert!(sb.shown().is_empty(), "self 111 must not lock during Healing Immersion");

    // 3. Removing a member (`S_LEAVE_PARTY_MEMBER`) and leaving party (`S_LEAVE_PARTY`) revoke lock-on immediately.
    sb.packet("S_LEAVE_PARTY_MEMBER", 2, json!({"serverId":1,"playerId":7770,"name":"Ally"}), false);
    assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":370200,"type":1}), false).1.is_some());
    sb.shown();
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    sb.shown();
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":777}), false).1.is_some());
    assert!(sb.shown().is_empty(), "departed member 777 must no longer fake-lock");
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":778}), false).1.is_some());
    assert_eq!(sb.shown(), ["lock 370200 target 778 ok true"]);

    sb.packet("S_LEAVE_PARTY", 1, json!({}), false);
    assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":370200,"type":1}), false).1.is_some());
    sb.shown();
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":370200,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    sb.shown();
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":370200,"unk":0,"target":778}), false).1.is_some());
    assert!(sb.shown().is_empty(), "after S_LEAVE_PARTY no one fake-locks on Healing Immersion");
    assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":370200,"type":1}), false).1.is_some());
    sb.shown();

    // 4. Focus Heal (193000) is NOT party-restricted and still locks on non-party allies.
    assert!(sb.packet("C_START_SKILL", 7, json!({"skill":193000,"loc":{"x":500,"y":600,"z":700},"w":0.0}), false).1.is_some());
    sb.shown();
    assert!(sb.packet("C_CAN_LOCKON_TARGET", 3, json!({"skill":193000,"unk":0,"target":999}), false).1.is_some());
    assert_eq!(sb.shown(), ["lock 193000 target 999 ok true"]);
}

#[test]
fn priest_backstep_and_fiery_escape_work_across_10_to_200ms_ping() {
    let Some(_probe) = Sandbox::with_ping(10.0, 2.0) else { return; };

    let aspd = 155.0_f64 / 105.0; // backstep.txt: attackSpeed 110 + bonus 45 = 1.47619

    // 1. Race-specific Backstep distances: Human M (10107: -211.52), Amani M (10507: -215.3), Elin (11007: -200).
    for (template_id, expected_dist) in [(10107u32, -211.52_f64), (10507, -215.3), (11007, -200.0)] {
        let mut sb = priest_sandbox_with_ping(template_id, 110, 45, 50.0, 5.0).unwrap();
        open_chat(&mut sb);
        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":{"x":500.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some());
        let st = sb.received(STAGE.0, STAGE.1);
        assert_eq!(skill(&st).unwrap().id, 380100);
        let F::Vec3(dest) = st["dest"] else { panic!() };
        assert!((dest.x - (500.0 + expected_dist)).abs() < 0.05 && (dest.y - 600.0).abs() < 0.05, "tpl={template_id} dest={dest:?}");
    }

    // 2. Full Backstep (380100) + Fiery Escape (261000) lifecycle across 10..=200 ms ping.
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (30, 5), (50, 8), (100, 10), (140, 10), (200, 20)] {
        // --- A. Backstep (380100): exact dest (matching backstep.txt w=-1.879), noInterrupt double-tap,
        //        C_CANCEL_SKILL type:2, C_PLAYER_LOCATION silencing, wall-clipped C_NOTIFY_LOCATION_IN_ACTION,
        //        retry rejection silencing, and cooldown gating. ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("backstep ping={ping_ms}");
            let start_loc = json!({"x": -130311.0, "y": -113525.0, "z": 248.0});
            let w = -1.879_f64;
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"moving":true,"loc":start_loc,"w":w}), false).1.is_some(), "{ctx}");
            let st = sb.received(STAGE.0, STAGE.1);
            assert_eq!(skill(&st).unwrap().id, 380100, "{ctx}");
            let F::Float(spd) = st["speed"] else { panic!("{ctx}") };
            assert!((f64::from(spd) - aspd).abs() < 0.005, "{ctx}: expected {aspd}, got {spd}");
            let F::Vec3(dest) = st["dest"] else { panic!("{ctx}") };
            let exp_x = -130311.0 - 200.0 * w.cos();
            let exp_y = -113525.0 - 200.0 * w.sin();
            assert!((dest.x - exp_x).abs() < 0.1 && (dest.y - exp_y).abs() < 0.1, "{ctx}: dest={dest:?}");

            // Immediate double-tap 380100 is refused by `noInterrupt: [26, 38]`.
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":start_loc,"w":w}), false).1.is_none(), "{ctx}");
            assert_eq!(sb.shown(), ["S_CANNOT_START_SKILL 380100"], "{ctx}");

            // Stray C_PLAYER_LOCATION during Backstep is silenced so client does not fight predicted slide.
            assert!(sb.packet("C_PLAYER_LOCATION", 5, json!({"type":0,"loc":start_loc,"dest":start_loc,"w":w}), false).1.is_none(), "{ctx}");

            // Scheduled timeline across retries (25, 50 ms), server confirm (`ping_ms`), retry rejections,
            // wall-clipped C_NOTIFY_LOCATION_IN_ACTION (180 ms), C_CANCEL_SKILL type:2 (350 ms),
            // cooldown (`120 + ping_ms`), local end (`446 ms`), and server end (`446 + ping_ms`).
            let retries = if ping_ms < 25 { 0 } else if ping_ms < 50 { 1 } else { 2 };
            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 2, 1),                // srv stage 380100 (at ping=50, retry timer at 50 fires before packet arrives)
                (120 + ping_ms, 1, 2),          // srv cooldown 3390
                (180, 1, 3),                    // wall-clipped C_NOTIFY_LOCATION_IN_ACTION
                (350, 1, 4),                    // C_CANCEL_SKILL type:2 (must pass through & not end early)
                (446, 0, 5),                    // local end 380100 at wall-clipped loc
                (446 + ping_ms, 1, 6),          // srv end 380100
            ];
            if retries >= 1 {
                events.push((25, 0, 10));
                events.push((25 + ping_ms, 3, 11));
            }
            if retries >= 2 {
                events.push((50, 0, 10));
                events.push((50 + ping_ms, 3, 11));
            }
            events.sort_by_key(|e| (e.0, e.1));

            let clip_x = -130280.0_f64;
            let clip_y = -113430.0_f64;
            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 10 {
                    // Retry timer fires at exact 25 / 50 ms.
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["C_START_SKILL 380100"], "{ctx}");
                    continue;
                }
                if kind == 5 {
                    if at > t + 1 {
                        assert!(sb.wait(at - t - 1).is_empty(), "{ctx}");
                        t = at - 1;
                    }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    let end = sb.received(END.0, END.1);
                    assert_eq!(skill(&end).unwrap().id, 380100, "{ctx}");
                    assert_eq!(end["type"], F::Int32(0), "{ctx}");
                    let F::Vec3(end_loc) = end["loc"] else { panic!("{ctx}") };
                    assert!((end_loc.x - clip_x).abs() < 0.1 && (end_loc.y - clip_y).abs() < 0.1, "{ctx}: wall-clipped loc {end_loc:?}");
                    continue;
                }
                if at > t {
                    assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}");
                    t = at;
                }
                match kind {
                    1 => {
                        let srv = json!({
                            "skill":380100,"gameId":111,"templateId":11007,"id":80,"stage":0,
                            "loc":start_loc,"dest":{"x":exp_x,"y":exp_y,"z":249.0},"w":w,
                            "speed":aspd,"projectileSpeed":aspd,"effectScale":1.0,"animSeq":[]
                        });
                        assert!(sb.packet(STAGE.0, STAGE.1, srv, false).1.is_none(), "{ctx}");
                    }
                    2 => {
                        let (_, raw) = sb.packet("S_START_COOLTIME_SKILL", 3, json!({"skill":380100,"cooldown":3390}), false);
                        let parsed = sb.dispatch.parse_packet("S_START_COOLTIME_SKILL", Some(3), &raw.unwrap()).unwrap();
                        assert_eq!(integer(&parsed, "cooldown"), Some(3390 - ping_ms), "{ctx}");
                    }
                    3 => {
                        let clip = json!({"skill":{"type":1,"id":380100},"stage":0,"loc":{"x":clip_x,"y":clip_y,"z":248.0},"w":w});
                        assert!(sb.packet("C_NOTIFY_LOCATION_IN_ACTION", 4, clip, false).1.is_some(), "{ctx}");
                    }
                    4 => {
                        assert!(sb.packet("C_CANCEL_SKILL", 3, json!({"skill":380100,"type":2}), false).1.is_some(), "{ctx}");
                        assert!(sb.shown().is_empty(), "{ctx}: type 2 cancel must not end local Backstep");
                    }
                    6 => {
                        let srv = json!({
                            "skill":380100,"gameId":111,"templateId":11007,"id":80,"type":0,
                            "loc":{"x":clip_x,"y":clip_y,"z":248.0},"w":w
                        });
                        assert!(sb.packet(END.0, END.1, srv, false).1.is_none(), "{ctx}");
                    }
                    11 => {
                        // Retry rejection after server confirmed 380100 must be silenced!
                        assert!(sb.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":380100}}), false).1.is_none(), "{ctx}");
                        assert!(sb.shown().is_empty(), "{ctx}");
                    }
                    _ => unreachable!(),
                }
            }

            // Cooldown gating: blocked 1 ms before expiry, allowed at expiry.
            let cd_expiry = 120 + 3390;
            let jump = cd_expiry - 1 - t;
            let now = sb.time.fetch_add(jump, Ordering::Relaxed) + jump;
            sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":start_loc,"w":w}), false).1.is_none(), "{ctx}");
            assert_eq!(sb.shown(), ["S_CANNOT_START_SKILL 380100"], "{ctx}");
            let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
            sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":start_loc,"w":w}), false).1.is_some(), "{ctx}");
            assert_eq!(sb.shown(), ["play 380100 part 0"], "{ctx}");
        }

        // --- B. Fiery Escape (261000): -250.5 dest, 753 ms natural end loc without C_NOTIFY_LOCATION_IN_ACTION,
        //        server confirmation across 10..=200 ms ping, and chain to Healing Circle (30700 -> 30730). ---
        {
            let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
            open_chat(&mut sb);
            let ctx = format!("fiery-escape ping={ping_ms}");
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":261000,"loc":{"x":500.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some(), "{ctx}");
            let st = sb.received(STAGE.0, STAGE.1);
            assert_eq!(skill(&st).unwrap().id, 261000, "{ctx}");
            let F::Vec3(dest) = st["dest"] else { panic!("{ctx}") };
            assert!((dest.x - 249.5).abs() < 0.05 && (dest.y - 600.0).abs() < 0.05, "{ctx}: dest={dest:?}");

            let retries = if ping_ms < 25 { 0 } else if ping_ms < 50 { 1 } else { 2 };
            let mut events: Vec<(u64, u8, u8)> = vec![
                (ping_ms, 2, 1),                // srv stage 261000
                (753, 0, 2),                    // local end (ceil(1111 / (155/105)) = 753)
                (753 + ping_ms, 1, 3),          // srv end 261000
            ];
            if retries >= 1 { events.push((25, 0, 10)); }
            if retries >= 2 { events.push((50, 0, 10)); }
            events.sort_by_key(|e| (e.0, e.1));

            let mut t = 0u64;
            for (at, _, kind) in events {
                if kind == 10 {
                    if at > t + 1 { assert!(sb.wait(at - t - 1).is_empty(), "{ctx}"); t = at - 1; }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    assert_eq!(sb.shown(), ["C_START_SKILL 261000"], "{ctx}");
                    continue;
                }
                if kind == 2 {
                    if at > t + 1 { assert!(sb.wait(at - t - 1).is_empty(), "{ctx}"); t = at - 1; }
                    if at > t {
                        let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                        sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                        t += 1;
                    }
                    let end = sb.received(END.0, END.1);
                    assert_eq!(skill(&end).unwrap().id, 261000, "{ctx}");
                    let F::Vec3(loc) = end["loc"] else { panic!("{ctx}") };
                    assert!((loc.x - 249.5).abs() < 0.05 && (loc.y - 600.0).abs() < 0.05, "{ctx}: end loc {loc:?}");
                    continue;
                }
                if at > t { assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}"); t = at; }
                match kind {
                    1 => {
                        let srv = json!({
                            "skill":261000,"gameId":111,"templateId":11007,"id":90,"stage":0,
                            "loc":{"x":500.0,"y":600.0,"z":700.0},"dest":{"x":249.5,"y":600.0,"z":700.0},"w":0.0,
                            "speed":aspd,"projectileSpeed":aspd,"effectScale":1.0,"animSeq":[]
                        });
                        assert!(sb.packet(STAGE.0, STAGE.1, srv, false).1.is_none(), "{ctx}");
                    }
                    3 => {
                        let srv = json!({
                            "skill":261000,"gameId":111,"templateId":11007,"id":90,"type":0,
                            "loc":{"x":249.5,"y":600.0,"z":700.0},"w":0.0
                        });
                        assert!(sb.packet(END.0, END.1, srv, false).1.is_none(), "{ctx}");
                    }
                    _ => unreachable!(),
                }
            }

            // Chaining Healing Circle (30700 -> 30730) out of Fiery Escape ends 261000 at current loc with type 4!
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":261000,"loc":{"x":500.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some());
            sb.shown();
            assert!(sb.packet("C_START_SKILL", 7, json!({"skill":30700,"loc":{"x":380.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some());
            assert_eq!(sb.shown(), ["end 261000 type 4", "play 30730 part 0"], "{ctx}");
        }
    }

    // 3. Slowed Fiery Escape (50% slow buff 18806): emits clipped animSeq (125.25) and zeroed dest.
    {
        let mut sb = priest_sandbox_with_ping(11007, 110, 45, 100.0, 10.0).unwrap();
        open_chat(&mut sb);
        buff(&mut sb, "S_ABNORMALITY_BEGIN", 18806);
        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":261000,"loc":{"x":500.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some());
        let st = sb.received(STAGE.0, STAGE.1);
        assert_eq!(skill(&st).unwrap().id, 261000);
        let F::Vec3(dest) = st["dest"] else { panic!() };
        assert_eq!((dest.x, dest.y, dest.z), (0.0, 0.0, 0.0), "slowed evade must zero dest");
        let F::Array(seq) = &st["animSeq"] else { panic!() };
        assert_eq!(seq.len(), 1);
        let F::Object(step) = &seq[0] else { panic!() };
        let F::Float(dist) = step["distance"] else { panic!() };
        assert!((dist - 125.25).abs() < 0.05, "expected 125.25 slowed distance, got {dist}");
    }

    // 4. Full server rejection of Backstep (all 3 attempts rejected) ends local Backstep with type 99 across 10, 100, 200 ms.
    for (ping_ms, jitter_ms) in [(10u64, 2u64), (100, 10), (200, 20)] {
        let mut sb = priest_sandbox_with_ping(11007, 110, 45, ping_ms as f64, jitter_ms as f64).unwrap();
        open_chat(&mut sb);
        let ctx = format!("backstep-reject ping={ping_ms}");
        assert!(sb.packet("C_START_SKILL", 7, json!({"skill":380100,"loc":{"x":500.0,"y":600.0,"z":700.0},"w":0.0}), false).1.is_some(), "{ctx}");
        assert_eq!(sb.shown(), ["play 380100 part 0"], "{ctx}");

        let mut events: Vec<(u64, u8, u8)> = vec![
            (25, 0, 1),          // retry #2
            (50, 0, 1),          // retry #3
            (ping_ms, 1, 2),     // reject #1
            (25 + ping_ms, 1, 2),// reject #2
            (50 + ping_ms, 1, 3),// reject #3 -> ends local 380100 type 99!
        ];
        events.sort_by_key(|e| (e.0, e.1));
        let mut t = 0u64;
        for (at, _, kind) in events {
            if kind == 1 {
                if at > t + 1 { assert!(sb.wait(at - t - 1).is_empty(), "{ctx}"); t = at - 1; }
                if at > t {
                    let now = sb.time.fetch_add(1, Ordering::Relaxed) + 1;
                    sb.runtime.clone().advance(&mut sb.dispatch, now).unwrap();
                    t += 1;
                }
                assert_eq!(sb.shown(), ["C_START_SKILL 380100"], "{ctx}");
                continue;
            }
            if at > t { assert!(sb.wait(at - t).is_empty(), "{ctx} at t={at}"); t = at; }
            assert!(sb.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":380100}}), false).1.is_none(), "{ctx}");
            if kind == 3 {
                assert_eq!(sb.shown(), ["end 380100 type 99"], "{ctx}");
            } else {
                assert!(sb.shown().is_empty(), "{ctx}");
            }
        }
    }
}

fn warrior_sandbox(template: u32, bonus: u32, ping_ms: f64) -> Option<Sandbox> {
    let mut sandbox = Sandbox::with_ping(ping_ms, 3.0)?;
    sandbox.library.seed_guide_reference(
        json!({
            "gameId":111,"templateId":template,"job":0,"alive":true,
            "inven":{"weapon":true},"attackSpeed":120,"attackSpeedBonus":bonus,"stamina":1500
        }),
        json!({"gameId":222}),
    );
    open_chat(&mut sandbox);
    Some(sandbox)
}

/// Charging Slash as the game asked for it in a recorded fight, and what the server answered.
mod slash {
    use super::*;

    pub const DASH: u32 = 161000;
    pub const STRIKE: u32 = 161001;
    const W: f64 = -1.43110820129806;
    const TARGET: u64 = 333;
    const TO_GAME: &str = "S_INSTANT_DASH -130546 -114059 263 target 333";

    pub fn from() -> Value { json!({"x":-130614.25,"y":-113570.16,"z":248.26}) }

    pub fn dash(sandbox: &mut Sandbox) -> bool {
        sandbox.packet("C_START_TARGETED_SKILL", 7, json!({
            "skill":DASH, "loc":from(), "w":W, "dest":{"x":-130545.58,"y":-114059.38,"z":263.26},
            "targets":[{"gameId":TARGET,"hitCylinderId":0}]
        }), false).1.is_some()
    }
    pub fn press(sandbox: &mut Sandbox, skill: u32) -> bool {
        sandbox.packet("C_START_SKILL", 7, json!({"skill":skill,"loc":from(),"w":W}), false).1.is_some()
    }
    pub fn stage(sandbox: &mut Sandbox, id: u32, skill: u32) -> bool {
        sandbox.packet(STAGE.0, STAGE.1, json!({
            "skill":skill, "gameId":111, "templateId":10101, "id":id, "stage":0, "loc":from(), "dest":from(),
            "w":W, "speed":1.0, "projectileSpeed":1.0, "effectScale":1.0, "animSeq":[]
        }), false).1.is_some()
    }
    pub fn moves(sandbox: &mut Sandbox, x: f64) -> bool {
        sandbox.packet("S_INSTANT_DASH", 3, json!({
            "gameId":111, "target":TARGET, "loc":{"x":x,"y":-114059.59,"z":249}, "w":W
        }), false).1.is_some()
    }
    pub fn end(sandbox: &mut Sandbox, id: u32, skill: u32, reason: i32) -> bool {
        sandbox.packet(END.0, END.1, json!({
            "id":id, "gameId":111, "templateId":10101, "type":reason, "skill":skill,
            "loc":{"x":-130611.37,"y":-113590.65,"z":249}, "w":W
        }), false).1.is_some()
    }
    pub fn reject(sandbox: &mut Sandbox, skill: u32) -> bool {
        sandbox.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":0,"id":skill}}), false).1.is_some()
    }
    /// Pressed, and 45 ms later the game was told to move.
    pub fn dashing(sandbox: &mut Sandbox) {
        assert!(dash(sandbox));
        assert_eq!(sandbox.shown(), ["play 161000 part 0"]);
        assert_eq!(sandbox.wait(45), ["C_START_TARGETED_SKILL 161000", TO_GAME]);
    }
    /// The place of the only end that was shown.
    pub fn ended_at(sandbox: &mut Sandbox, reason: i32) -> Vec3 {
        let end = sandbox.received(END.0, END.1);
        assert_eq!(end["type"], F::Int32(reason));
        let F::Vec3(loc) = end["loc"] else { panic!() };
        loc
    }

    #[test]
    fn it_is_played_at_once_and_goes_on_with_the_strike_at_any_ping() {
        for ping in [25_u64, 44, 70, 120, 200] {
            let Some(mut sandbox) = warrior_sandbox(10101, 115, ping as f64) else { return; };
            assert!(dash(&mut sandbox));
            let shown = sandbox.received(STAGE.0, STAGE.1);
            assert_eq!((skill(&shown).unwrap().id, &shown["speed"], &shown["projectileSpeed"]), (DASH, &F::Float(1.0), &F::Float(1.0)));
            // As the server sends it, too: the character stays until it is told to move.
            let (F::Vec3(loc), F::Vec3(dest)) = (&shown["loc"], &shown["dest"]) else { panic!() };
            assert_eq!((loc.x, loc.y), (dest.x, dest.y));

            // What happens in which millisecond, each answer as long after its press as the ping.
            let mut due: Vec<(u64, u8)> = vec![
                (25, 0), (40, 1), (50, 2), (75, 3), (100, 3),
                (ping, 10), (25 + ping, 11), (22 + ping, 12), (50 + ping, 13), (51 + ping, 14), (75 + ping, 15),
            ];
            due.sort_unstable();
            let mut answered = false;
            let mut now = 0;
            for (at, what) in due {
                let mut shown = sandbox.wait(at - now);
                now = at;
                let context = format!("ping {ping} at {at}: {what}");
                match what {
                    0 => assert_eq!(shown, ["C_START_TARGETED_SKILL 161000"], "{context}"),
                    1 => assert_eq!(shown, [TO_GAME], "{context}"),
                    2 => {
                        // The last try of the dash is due now as well.
                        shown.retain(|line| line != "C_START_TARGETED_SKILL 161000");
                        assert!(shown.is_empty(), "{context} {shown:?}");
                        assert!(press(&mut sandbox, STRIKE), "{context}");
                        assert_eq!(sandbox.shown(), ["end 161000 type 6", "play 161001 part 0"], "{context}");
                    }
                    3 => assert_eq!(shown, ["C_START_SKILL 161001"].repeat(usize::from(!answered)), "{context}"),
                    _ => {
                        shown.retain(|line| !line.starts_with("C_START"));
                        assert!(shown.is_empty(), "{context} {shown:?}");
                        assert!(!match what {
                            10 => stage(&mut sandbox, 70, DASH),
                            11 => reject(&mut sandbox, DASH),
                            12 => moves(&mut sandbox, -130545.44),
                            13 => end(&mut sandbox, 70, DASH, 6),
                            14 => { answered = true; stage(&mut sandbox, 71, STRIKE) }
                            _ => reject(&mut sandbox, STRIKE),
                        }, "{context}: the game knows already");
                        assert!(sandbox.shown().is_empty(), "{context}");
                    }
                }
            }
            // 800 at a speed of 235 / 120.
            assert_eq!(sandbox.wait(50 + 409 - now), ["end 161001 type 0"], "ping {ping}");
        }
    }

    #[test]
    fn with_a_tiny_ping_the_servers_own_move_is_shown() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 5.0) else { return; };
        assert!(dash(&mut sandbox));
        sandbox.shown();
        sandbox.wait(5);
        assert!(!stage(&mut sandbox, 70, DASH));
        sandbox.wait(22);
        assert!(moves(&mut sandbox, -130545.44));
        assert!(sandbox.wait(40).is_empty(), "Not a second time");
        assert!(press(&mut sandbox, STRIKE));
        assert_eq!(sandbox.shown(), ["end 161000 type 6", "play 161001 part 0"]);
    }

    #[test]
    fn nothing_else_starts_before_the_game_moves_and_no_second_dash_before_the_answer() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        assert!(dash(&mut sandbox));
        sandbox.shown();
        sandbox.wait(5);
        assert!(!dash(&mut sandbox), "Pressed twice");
        assert!(!press(&mut sandbox, 20100));
        // Not even one that the server plays.
        assert!(!press(&mut sandbox, 130100));
        assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 161000", "S_CANNOT_START_SKILL 20100", "S_CANNOT_START_SKILL 130100"]);
        assert_eq!(sandbox.wait(38), ["C_START_TARGETED_SKILL 161000", TO_GAME]);
        assert!(!dash(&mut sandbox));
        assert_eq!(sandbox.shown(), ["S_CANNOT_START_SKILL 161000"]);
        // An evade out of it works.
        assert!(press(&mut sandbox, 20100));
        assert_eq!(sandbox.shown(), ["end 161000 type 6", "play 20100 part 0"]);
    }

    #[test]
    fn without_the_strike_the_server_says_where_it_ends() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        assert_eq!(sandbox.wait(5), ["C_START_TARGETED_SKILL 161000"]);
        assert!(!stage(&mut sandbox, 70, DASH));
        assert!(!moves(&mut sandbox, -130545.44));
        // The game says on the way where it is, and the server has to know.
        let way = |skill: u32| json!({"skill":{"type":1,"id":skill},"stage":0,"loc":from(),"w":W});
        assert!(sandbox.packet("C_NOTIFY_LOCATION_IN_DASH", 4, way(DASH), false).1.is_some());
        assert!(sandbox.wait(1100).is_empty());
        assert!(!end(&mut sandbox, 70, DASH, 39));
        let loc = ended_at(&mut sandbox, 39);
        assert!((loc.x + 130611.37).abs() < 0.1 && (loc.y + 113590.65).abs() < 0.1, "{loc:?}");
        // Another class's dash, or one that the server plays, is not touched.
        assert!(stage(&mut sandbox, 72, DASH));
        assert!(moves(&mut sandbox, -130545.44));
        assert!(sandbox.packet("C_NOTIFY_LOCATION_IN_DASH", 4, way(DASH), false).1.is_some());
        assert!(end(&mut sandbox, 72, DASH, 39));
    }

    #[test]
    fn a_server_that_dashes_somewhere_else_is_followed() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        sandbox.wait(5);
        assert!(!stage(&mut sandbox, 70, DASH));
        assert!(moves(&mut sandbox, -130645.0));
        // Once the strike is there, the server has the place from the game.
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        press(&mut sandbox, STRIKE);
        assert!(!stage(&mut sandbox, 70, DASH));
        assert!(!moves(&mut sandbox, -130645.0));
    }

    #[test]
    fn a_dash_that_the_server_does_not_take_is_undone() {
        let back = "S_INSTANT_MOVE -130614 -113570 248";
        // Refused as often as it was sent.
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        sandbox.wait(10);
        for _ in 0..3 {
            assert!(sandbox.shown().is_empty());
            assert!(!reject(&mut sandbox, DASH));
        }
        assert_eq!(sandbox.shown(), ["end 161000 type 99", back]);
        assert!(dash(&mut sandbox), "It can be used again at once");

        // The strike was already there. The answers to the dash don't count for it.
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        sandbox.packet("C_START_SKILL", 7, json!({"skill":STRIKE,"loc":{"x":-130550,"y":-114000,"z":249},"w":W}), false);
        sandbox.wait(55);
        for _ in 0..3 { assert!(!reject(&mut sandbox, DASH)); }
        for _ in 0..3 {
            assert!(sandbox.shown().is_empty());
            assert!(!reject(&mut sandbox, STRIKE));
        }
        assert_eq!(sandbox.shown(), ["end 161001 type 99", back]);

        // No answer at all, and it comes much too late.
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        let shown = sandbox.wait(2000);
        assert_eq!(shown, ["C_START_TARGETED_SKILL 161000", "end 161000 type 99", back]);
        assert!(stage(&mut sandbox, 70, DASH));
        assert!(moves(&mut sandbox, -130545.44));
        assert!(end(&mut sandbox, 70, DASH, 39));
    }

    #[test]
    fn being_hit_and_falling_end_it_where_the_character_is() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        dashing(&mut sandbox);
        sandbox.wait(5);
        stage(&mut sandbox, 70, DASH);
        let here = json!({"x":-130580,"y":-113800,"z":240});
        assert!(sandbox.packet("C_PLAYER_LOCATION", 5, json!({"type":0,"loc":here,"dest":here,"w":W}), false).1.is_none());
        assert!(sandbox.packet("C_PLAYER_LOCATION", 5, json!({"type":2,"loc":here,"dest":here,"w":W}), false).1.is_some());
        let loc = ended_at(&mut sandbox, 33);
        assert_eq!((loc.x, loc.y), (-130580.0, -113800.0));
    }

    #[test]
    fn turned_off_or_without_a_place_everything_comes_from_the_server() {
        let Some(mut sandbox) = warrior_sandbox(10101, 115, 50.0) else { return; };
        let from_server = |sandbox: &mut Sandbox| {
            assert!(sandbox.wait(60).is_empty());
            assert!(stage(sandbox, 70, DASH));
            assert!(moves(sandbox, -130545.44));
            assert!(end(sandbox, 70, DASH, 39));
            assert!(sandbox.shown().is_empty());
        };
        sandbox.actor.settings.change(crate::SKILLS_OFF, json!({"Warrior":[16]}), true).unwrap();
        assert!(dash(&mut sandbox));
        from_server(&mut sandbox);
        sandbox.actor.settings.change(crate::SKILLS_OFF, json!({}), true).unwrap();
        let nowhere = json!({"skill":DASH,"loc":from(),"w":W,"dest":{"x":0,"y":0,"z":0},"targets":[]});
        assert!(sandbox.packet("C_START_TARGETED_SKILL", 7, nowhere, false).1.is_some());
        from_server(&mut sandbox);
        assert!(dash(&mut sandbox));
        assert_eq!(sandbox.shown(), ["play 161000 part 0"]);
    }
}

/// Evasive Roll and Death From Above, for every race: how long and how far, as in the original.
#[test]
fn warrior_evades_are_played_at_once() {
    // The template, the attack speed bonus, and how long each takes at a speed of 1.
    for (template, bonus, roll, above) in [(10101, 0, 839.0, 2066.0), (10201, 90, 839.0, 2100.0), (10801, 50, 837.0, 2066.0), (11001, 51, 839.0, 2033.0)] {
        let Some(mut sandbox) = warrior_sandbox(template, bonus, 50.0) else { return; };
        let speed = f64::from(120 + bonus) / 120.0;
        for (id, length, distance) in [(20100, roll, 150.0), (100700, above, 0.0)] {
            let context = format!("{id} of {template}");
            assert!(sandbox.press(id), "{context}");
            let shown = sandbox.received(STAGE.0, STAGE.1);
            assert_eq!(skill(&shown).unwrap().id, id, "{context}");
            let F::Float(played) = shown["speed"] else { panic!() };
            assert!((f64::from(played) - speed).abs() < 0.001, "{context}: {played}");
            let F::Vec3(dest) = shown["dest"] else { panic!() };
            assert_eq!(dest.x, if distance > 0.0 { 500.0 + distance } else { 0.0 }, "{context}");
            sandbox.wait(20);
            assert!(sandbox.stage(80 + id, 0, id).1.is_none(), "{context}");
            // It can't be stopped by another evade.
            for other in [20100, 100700] { assert!(!sandbox.press(other), "{context}"); }
            sandbox.shown();
            let lasts = (length / speed).ceil() as u64;
            assert!(sandbox.wait(lasts - 21).is_empty(), "{context}");
            sandbox.wait_for_end(distance);
            assert!(!sandbox.server_end(80 + id, id, 0), "{context}");
        }
    }
}

#[test]
fn a_warriors_roll_stops_where_the_game_says_and_needs_stamina() {
    let Some(mut sandbox) = warrior_sandbox(10101, 90, 50.0) else { return; };
    assert!(sandbox.press(20100));
    sandbox.wait(20);
    sandbox.stage(80, 0, 20100);
    // Stopped by a wall.
    let at = json!({"skill":{"type":1,"id":20100},"stage":0,"loc":{"x":540,"y":600,"z":700},"w":0});
    assert!(sandbox.packet("C_NOTIFY_LOCATION_IN_ACTION", 4, at, false).1.is_some());
    sandbox.wait(459);
    sandbox.wait_for_end(40.0);
    assert!(!sandbox.server_end(80, 20100, 0));

    // Fell off an edge.
    assert!(sandbox.press(20100));
    sandbox.wait(20);
    sandbox.stage(81, 0, 20100);
    sandbox.shown();
    let at = json!({"x":560,"y":600,"z":640});
    sandbox.packet("C_PLAYER_LOCATION", 5, json!({"type":2,"loc":at,"dest":at,"w":0}), false);
    let end = sandbox.received(END.0, END.1);
    let F::Vec3(loc) = end["loc"] else { panic!() };
    assert_eq!((loc.x, loc.z), (560.0, 640.0));
    sandbox.server_end(81, 20100, 33);

    // Refused by the server, the character is back where it was.
    assert!(sandbox.press(20100));
    sandbox.wait(55);
    for _ in 0..3 { slash::reject(&mut sandbox, 20100); }
    let end = sandbox.received(END.0, END.1);
    let F::Vec3(loc) = end["loc"] else { panic!() };
    assert_eq!((loc.x, end["type"].clone()), (500.0, F::Int32(99)));

    // Without enough stamina the server decides.
    sandbox.packet("S_PLAYER_CHANGE_STAMINA", 1, json!({"current":100,"max":1500}), false);
    assert!(sandbox.press(20100));
    assert!(sandbox.shown().is_empty());
}

/// Backstep and Fiery Escape in a lag spike: the server's messages come late, and are not shown a second time.
mod late_evades {
    use super::*;

    /// The skill, how long it takes at 155 / 105 of the speed, and where it ends.
    type Evade = (u32, u64, f64);
    const EVADES: [Evade; 2] = [(380100, 446, 300.0), (261000, 753, 249.5)];

    fn sandbox((id, lasts, _): Evade) -> Option<Sandbox> {
        let mut sandbox = priest_sandbox_with_ping(11007, 110, 45, 50.0, 5.0)?;
        open_chat(&mut sandbox);
        assert!(sandbox.actor.timeout() < lasts, "The usual wait is over before the skill is");
        assert!(sandbox.press(id));
        assert_eq!(sandbox.shown(), [format!("play {id} part 0")]);
        Some(sandbox)
    }
    fn stage(sandbox: &mut Sandbox, id: u32) -> bool {
        sandbox.packet(STAGE.0, STAGE.1, json!({
            "skill":id, "gameId":111, "templateId":11007, "id":80, "stage":0, "loc":{"x":500,"y":600,"z":700},
            "dest":{"x":300,"y":600,"z":700}, "w":0, "speed":1.476, "projectileSpeed":1.476, "effectScale":1.0, "animSeq":[]
        }), false).1.is_some()
    }
    fn refuse(sandbox: &mut Sandbox, id: u32) -> bool {
        sandbox.packet("S_CANNOT_START_SKILL", 4, json!({"skill":{"type":1,"id":id}}), false).1.is_some()
    }
    fn is_at(sandbox: &mut Sandbox, id: u32, x: f64) {
        sandbox.packet("C_NOTIFY_LOCATION_IN_ACTION", 4, json!({"skill":{"type":1,"id":id},"stage":0,"loc":{"x":x,"y":600,"z":700},"w":0}), false);
    }
    /// Plays it to the end without an answer, and checks where that is.
    fn to_the_end(sandbox: &mut Sandbox, (id, lasts, _): Evade, reports: bool, x: f64) {
        assert_eq!(sandbox.wait(60), [format!("C_START_SKILL {id}"), format!("C_START_SKILL {id}")]);
        for step in 1..=11 {
            if reports { is_at(sandbox, id, 500.0 + (x - 500.0) * f64::from(step) / 11.0); }
            assert!(sandbox.wait(30).is_empty());
        }
        assert!(sandbox.wait(lasts - 391).is_empty(), "It isn't stopped before its end");
        sandbox.wait_for_end(x - 500.0);
    }

    #[test]
    fn it_ends_where_it_got_to_and_the_late_answer_is_not_shown() {
        for evade @ (id, _, end) in EVADES {
            for (reports, x) in [(false, end), (true, end), (true, 420.0)] {
                for late in [0, 200, 1200] {
                    let Some(mut sandbox) = sandbox(evade) else { return; };
                    to_the_end(&mut sandbox, evade, reports, x);
                    assert!(sandbox.wait(late).is_empty());
                    assert!(!stage(&mut sandbox, id), "{reports} {late}");
                    assert!(!refuse(&mut sandbox, id) && !refuse(&mut sandbox, id), "The presses after the first");
                    assert!(!sandbox.server_end(80, id, 0));
                    assert!(sandbox.shown().is_empty(), "{reports} {late}");
                    // Answered: now only the cooldown counts.
                    sandbox.packet("S_START_COOLTIME_SKILL", 3, json!({"skill":id,"cooldown":3390}), false);
                    assert!(!sandbox.press(id));
                    sandbox.shown();
                    sandbox.wait(3390);
                    assert!(sandbox.press(id));
                    assert_eq!(sandbox.shown(), [format!("play {id} part 0")]);
                }
            }
        }
    }

    #[test]
    fn an_answer_before_its_end_counts_as_always() {
        for evade @ (id, lasts, _) in EVADES {
            let Some(mut sandbox) = sandbox(evade) else { return; };
            sandbox.wait(400);
            assert!(!stage(&mut sandbox, id));
            assert_eq!(sandbox.wait(lasts - 400), [format!("end {id} type 0")]);
            assert!(!sandbox.server_end(80, id, 0));
        }
    }

    #[test]
    fn it_waits_for_the_answer_before_it_can_be_used_again() {
        for evade @ (id, _, end) in EVADES {
            let Some(mut sandbox) = sandbox(evade) else { return; };
            to_the_end(&mut sandbox, evade, false, end);
            assert!(!sandbox.press(id));
            assert_eq!(sandbox.shown(), [format!("S_CANNOT_START_SKILL {id}")]);
            // Every press was refused, so it isn't on cooldown.
            for _ in 0..3 { assert!(!refuse(&mut sandbox, id)); }
            assert!(sandbox.shown().is_empty(), "The character stays where it is");
            assert!(sandbox.press(id));
            assert_eq!(sandbox.shown(), [format!("play {id} part 0")]);
            // No answer at all.
            sandbox.wait(1900);
            assert!(!sandbox.press(id));
            sandbox.wait(101);
            assert!(sandbox.press(id));
        }
    }

    #[test]
    fn a_refusal_before_its_end_still_stops_it() {
        for evade @ (id, ..) in EVADES {
            let Some(mut sandbox) = sandbox(evade) else { return; };
            sandbox.wait(400);
            for _ in 0..3 { assert!(!refuse(&mut sandbox, id)); }
            assert_eq!(sandbox.shown(), [format!("end {id} type 99")]);
            assert!(sandbox.press(id));
        }
    }

    #[test]
    fn the_next_skill_is_not_disturbed_by_the_late_answer() {
        for evade @ (id, ..) in EVADES {
            for refused in [false, true] {
                let Some(mut sandbox) = sandbox(evade) else { return; };
                sandbox.wait(300);
                assert!(sandbox.press(100100));
                assert_eq!(sandbox.shown(), [format!("end {id} type 6"), "play 100100 part 0".into()]);
                sandbox.wait(100);
                if refused { for _ in 0..3 { assert!(!refuse(&mut sandbox, id)); } } else { assert!(!stage(&mut sandbox, id)); }
                assert!(!sandbox.packet(STAGE.0, STAGE.1, json!({
                    "skill":100100, "gameId":111, "templateId":11007, "id":81, "stage":0, "loc":{"x":500,"y":600,"z":700},
                    "dest":{"x":500,"y":600,"z":700}, "w":0, "speed":1.476, "projectileSpeed":1.476, "effectScale":1.0, "animSeq":[]
                }), false).1.is_some());
                assert!(sandbox.shown().is_empty());
                assert_eq!(sandbox.wait(1000), ["end 100100 type 0"]);
            }
        }
    }

    #[test]
    fn one_that_the_server_plays_after_a_hit_is_shown() {
        for evade @ (id, ..) in EVADES {
            let Some(mut sandbox) = sandbox(evade) else { return; };
            sandbox.wait(200);
            sandbox.packet("S_EACH_SKILL_RESULT", 14, json!({"target":111,"reaction":{"enable":true,"id":77,"skill":{"type":2,"id":1100701},"loc":{"x":450,"y":600,"z":700},"w":0}}), false);
            assert_eq!(sandbox.shown(), [format!("end {id} type 9")]);
            assert!(stage(&mut sandbox, id));
        }
    }

    /// Each has its own answer, in the order they were pressed.
    #[test]
    fn one_after_the_other_both_wait_for_their_answers() {
        for refused in [false, true] {
            let Some(mut sandbox) = sandbox(EVADES[0]) else { return; };
            to_the_end(&mut sandbox, EVADES[0], false, 300.0);
            assert!(sandbox.press(261000));
            assert_eq!(sandbox.shown(), ["play 261000 part 0"]);
            sandbox.wait(1000);
            assert!(!sandbox.press(380100) && !sandbox.press(261000));
            sandbox.shown();
            if refused {
                for _ in 0..3 { assert!(!refuse(&mut sandbox, 380100)); }
            } else {
                assert!(!stage(&mut sandbox, 380100));
            }
            assert!(!sandbox.press(261000), "Only the first was answered");
            sandbox.shown();
            assert!(!stage(&mut sandbox, 261000));
            assert!(sandbox.shown().is_empty());
            assert!(sandbox.press(380100));
        }
    }
}
