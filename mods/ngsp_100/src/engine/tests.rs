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
        for feature in ["me.abnormalities", "inventory", "glyphs", "talents"] {
            model.initialize(&mut dispatch, feature).unwrap();
        }
        let ping = Ping::prediction_fixture(
            library.clone(),
            runtime.clone(),
            core,
            clock.clone(),
            50.0,
            10.0,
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
            let version = match name.as_str() {
                "S_ACTION_STAGE" => 9,
                "S_ACTION_END" => 5,
                "S_CANNOT_START_SKILL" => 4,
                "S_CONNECT_SKILL_ARROW" => 3,
                "C_START_SKILL" => 7,
                "C_PRESS_SKILL" => 4,
                name => panic!("{name}"),
            };
            let fields = self.dispatch.parse_packet(&name, Some(version), &packet.data).unwrap();
            let id = skill(&fields).unwrap().id;
            Some(match name.as_str() {
                "S_ACTION_STAGE" => format!("play {id} part {}", integer(&fields, "stage").unwrap()),
                "S_ACTION_END" => format!("end {id} type {}", toolbox_native::game_model::value(&fields["type"])),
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

    // 4. Other classes' `forceClip` evades (e.g. Warrior Evasive Roll 20100) remain unplayed.
    let rules = Rules::load().unwrap();
    let warrior = rules.for_template(10101).unwrap().unwrap();
    let roll = rules.skill(&warrior, 20100).unwrap();
    assert!(!data::played(&roll), "non-Brawler forceClip evades must stay unplayed");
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
