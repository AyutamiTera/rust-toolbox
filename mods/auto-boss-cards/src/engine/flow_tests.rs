//! Whole swaps, from packets in to packets out.
use super::{
    catalog::{Buff, Card, Combination, Limits, Passive, Query},
    damage::{Skill, Stat},
    tests::{fixture, Fixture},
    *,
};
use std::time::{Duration, Instant};

const ME: u64 = 100;
const GIANT: Id = 1;
const DRAGON: Id = 3;
const ADD: &str = "C_ACTIVATE_CARD_COMBINE_LIST";
const REMOVE: &str = "C_DEACTIVATE_CARD_COMBINE_LIST";

fn passive(stat: Id, amount: f64, species: Id) -> Passive {
    Passive {
        kind: 0,
        method: 2,
        stat,
        amount,
        condition: 0,
        condition_value: 0.,
        species,
        size: "all".into(),
        probability: 1.,
        cooldown: None,
    }
}

/// Collections 10 and 11 fit giants, 20 and 21 fit dragons, 30 and 31 are weak but fit all.
fn small_catalog() -> Catalog {
    let mut catalog = Catalog::default();
    for (id, amount, species) in [
        (10, 3000., GIANT),
        (11, 3000., GIANT),
        (20, 3000., DRAGON),
        (21, 3000., DRAGON),
        (30, 100., 0),
        (31, 100., 0),
    ] {
        // A replacing bonus and an adding one, so that two together count in full.
        let stat = if id % 10 == 0 { 1101 } else { 152 };
        let mut bonus = passive(stat, amount, species);
        if stat == 152 {
            (bonus.method, bonus.amount, bonus.condition) = (3, 1. + amount / 100_000., 25);
        }
        catalog.passives.insert(id, bonus);
        catalog.combinations.insert(
            id,
            Combination {
                categories: vec![1],
                passives: vec![(id, 0)],
            },
        );
    }
    catalog.cards.insert(
        1,
        Card {
            category: 1,
            property: 1,
            level: 1,
            cost: 1,
            activation: 1,
            passives: vec![],
        },
    );
    catalog.levels.insert(
        1,
        Limits {
            slots: 1,
            duplicates: 1,
            cost: 1,
            combinations: 2,
        },
    );
    for template in [1000, 2000, 3000] {
        catalog.bosses.insert((dreadspire::ZONE, template));
    }
    catalog
}

fn npc(species: Id) -> Npc {
    Npc {
        species,
        size: "large".into(),
    }
}

struct Game {
    f: Fixture,
    now: Arc<AtomicU64>,
}

impl Game {
    /// A warrior whose cards, stats and skills are known, just after entering `continent`.
    fn new(continent: Id) -> Option<Self> {
        let now = Arc::new(AtomicU64::new(10_000));
        let clock = now.clone();
        let mut f = fixture(Arc::new(move || clock.load(Ordering::Relaxed)))?;
        let actor = &mut f.actor;
        actor.me = Character {
            id: ME,
            template: 10101,
            alive: true,
            loc: Some([0., 0., 0.]),
            ranks: Some(BTreeMap::from([(1, 1)])),
            ..Default::default()
        };
        actor.cards = Collection {
            cards_ready: true,
            combines_ready: true,
            owned: BTreeMap::from([(1, 1)]),
            presets: BTreeMap::from([(0, Selected::from([1]))]),
            active: Selected::from([30, 31]),
            preset: 0,
            level: 1,
        };
        actor.lookup.finish_with(small_catalog());
        actor.lookup.skills.insert(
            10101,
            vec![Skill {
                id: 10100,
                magical: false,
                physical_factor: 1.,
                magical_factor: 0.,
                weight: 100.,
            }],
        );
        actor.lookup.zones.insert(
            dreadspire::ZONE,
            BTreeMap::from([
                (1000, npc(GIANT)),
                (2000, npc(DRAGON)),
                (3000, npc(GIANT)),
                (201, npc(DRAGON)),
            ]),
        );
        let mut game = Self { f, now };
        game.see("S_LOAD_TOPO", json!({"zone": continent}));
        game.see("S_SPAWN_ME", json!({"gameId": ME, "alive": true, "loc": {"x":0.,"y":0.,"z":0.}}));
        game.see(
            "S_PLAYER_STAT_UPDATE",
            json!({
                "power": 300, "critPower": 2.0,
                "attackPhysicalMax": 60_000, "attackMagicalMax": 0,
                "critPowerPhysical": 1.5, "critPowerMagical": 1.0,
                "piercingPhysical": 3000, "piercingMagical": 0,
                "defenseReductionPhysical": 1000, "defenseReductionMagical": 0,
                "defensePhysical": 1000, "defenseMagical": 1000,
            }),
        );
        Some(game)
    }
    fn see(&mut self, name: &str, e: Value) {
        self.f.actor.observe(&mut self.f.d, name, &e).unwrap();
    }
    fn spawn(&mut self, game: u64, template: Id) {
        self.see(
            "S_SPAWN_NPC",
            json!({
                "gameId": game, "huntingZoneId": dreadspire::ZONE, "templateId": template,
                "aggressive": true, "loc": {"x": 100., "y": 0., "z": 0.},
            }),
        );
    }
    fn say(&mut self, line: Id) {
        self.see("S_DUNGEON_EVENT_MESSAGE", json!({"message": format!("@dungeon:{line}")}));
    }
    fn pass(&mut self, ms: u64) {
        self.now.fetch_add(ms, Ordering::Relaxed);
        self.poll();
    }
    fn poll(&mut self) {
        self.f.actor.poll(&mut self.f.d).unwrap();
    }
    /// Polls until no calculation is running.
    fn think(&mut self) {
        let started = Instant::now();
        self.poll();
        while self.f.actor.computing.is_some() {
            assert!(started.elapsed() < Duration::from_secs(20), "never finished");
            std::thread::sleep(Duration::from_millis(1));
            self.poll();
        }
    }
    /// The changes sent since the last call.
    fn sent(&mut self) -> Vec<(String, Id)> {
        let packets = self.f.d.drain_emitted_packets();
        packets
            .into_iter()
            .filter_map(|p| {
                let name = self.f.d.name_for_opcode(p.opcode)?.to_owned();
                let change = ["C_MOUNT_CARD", "C_UNMOUNT_CARD", ADD, REMOVE].contains(&&*name);
                change.then(|| {
                    let fields = self.f.d.parse_packet(&name, Some(1), &p.data).unwrap();
                    let e = Value::Object(toolbox_plugin::game_model::packet(&fields));
                    (name, id(&e["id"]))
                })
            })
            .collect()
    }
    fn answer(&mut self, (name, id): &(String, Id)) {
        self.see(&name.replacen("C_", "S_", 1), json!({"id": id}));
    }
    /// Answers everything until nothing more is sent, and returns what was sent.
    fn finish(&mut self) -> Vec<(String, Id)> {
        let mut all = Vec::new();
        loop {
            let sent = self.sent();
            assert!(sent.len() <= 1, "more than one change at a time: {sent:?}");
            let Some(change) = sent.into_iter().next() else {
                return all;
            };
            self.answer(&change);
            all.push(change);
            assert!(all.len() < 10, "swaps never end");
        }
    }
    fn active(&self) -> Vec<Id> {
        self.f.actor.cards.active.iter().copied().collect()
    }
    /// Lets the mod plan ahead for all it knows.
    fn prepare(&mut self) {
        for _ in 0..40 {
            self.f.actor.next_prepare = 0;
            self.think();
        }
    }
    fn dungeon(&mut self, kinds: &[Id]) {
        self.f.actor.lookup.dungeon.continent = self.f.actor.continent;
        self.f.actor.lookup.dungeon.bosses = kinds.iter().map(|&species| npc(species)).collect();
    }
}

fn change(name: &str, id: Id) -> (String, Id) {
    (name.into(), id)
}

#[test]
fn each_confirmation_sends_the_next_change_at_once() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    game.spawn(7, 1000);
    game.poll();
    assert!(game.sent().is_empty(), "several bosses can still appear");
    game.pass(config::SETTLE_MS);
    game.think();
    assert_eq!(game.sent(), [change(REMOVE, 30)]);
    // Nothing more goes out before the answer.
    game.pass(50);
    game.poll();
    assert!(game.sent().is_empty());
    // The answer sends the next one without a poll and without the clock moving.
    game.answer(&change(REMOVE, 30));
    assert_eq!(game.sent(), [change(REMOVE, 31)]);
    // The same answer again, or an unrelated one, sends nothing.
    game.answer(&change(REMOVE, 30));
    game.answer(&change(ADD, 77));
    game.see("S_DEACTIVATE_CARD_COMBINE_LIST", json!({"id": 77}));
    game.f.actor.cards.active.remove(&77);
    game.poll();
    assert!(game.sent().is_empty());
    game.answer(&change(REMOVE, 31));
    let rest = game.finish();
    assert_eq!(rest, [change(ADD, 10), change(ADD, 11)]);
    assert_eq!(game.active(), [10, 11]);
    game.pass(1000);
    assert!(game.sent().is_empty());
}

#[test]
fn a_snapshot_confirms_and_sends_only_once() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    game.spawn(7, 1000);
    game.pass(config::SETTLE_MS);
    game.think();
    assert_eq!(game.sent(), [change(REMOVE, 30)]);
    let snapshot = json!({"gameId": ME, "combineList": [{"id": 31}]});
    game.see("S_ACTIVATE_CARD_COMBINE_LIST_DATA", snapshot.clone());
    assert_eq!(game.sent(), [change(REMOVE, 31)]);
    // The late normal answer and a second snapshot belong to the first change.
    game.answer(&change(REMOVE, 30));
    game.see("S_ACTIVATE_CARD_COMBINE_LIST_DATA", snapshot);
    game.poll();
    assert!(game.sent().is_empty());
}

#[test]
fn swaps_stop_for_combat_death_zone_change_and_manual_edits() {
    for stop in ["combat", "death", "zone", "manual", "timeout"] {
        let Some(mut game) = Game::new(9000) else {
            return;
        };
        game.spawn(7, 1000);
        game.pass(config::SETTLE_MS);
        game.think();
        assert_eq!(game.sent(), [change(REMOVE, 30)], "{stop}");
        match stop {
            "combat" => game.see("S_USER_STATUS", json!({"gameId": ME, "status": 1})),
            "death" => game.see("S_CREATURE_LIFE", json!({"gameId": ME, "alive": false})),
            "zone" => game.see("S_LOAD_TOPO", json!({"zone": 1})),
            "manual" => game.see(ADD, json!({"id": 21})),
            _ => {
                game.pass(config::ACK_TIMEOUT_MS - 1);
                assert!(game.f.actor.pending.is_some());
                game.pass(1);
                assert!(game.f.actor.blocked);
            }
        }
        game.answer(&change(REMOVE, 30));
        game.pass(1000);
        game.think();
        assert!(game.sent().is_empty(), "{stop} did not stop the swap");
        if stop == "combat" {
            game.see("S_USER_STATUS", json!({"gameId": ME, "status": 0}));
            game.pass(config::SETTLE_MS);
            game.think();
            game.finish();
            assert_eq!(game.active(), [10, 11], "goes on after combat");
        }
    }
}

#[test]
fn plans_made_ahead_are_used_at_once_and_equal_fresh_ones() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    game.dungeon(&[GIANT, DRAGON]);
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), 2);
    assert!(game.sent().is_empty(), "planning ahead changes nothing");
    for species in [GIANT, DRAGON] {
        let (catalog, request) = game.f.actor.request(&npc(species)).unwrap();
        let kept = game.f.actor.plans.get(&catalog, &request).unwrap();
        assert_eq!(*kept, request.plan(&catalog, &AtomicBool::new(false)).unwrap());
    }
    game.spawn(8, 2000);
    game.pass(config::SETTLE_MS);
    assert!(game.f.actor.computing.is_none(), "calculated again");
    assert_eq!(game.sent(), [change(REMOVE, 30)]);
    game.answer(&change(REMOVE, 30));
    game.finish();
    assert_eq!(game.active(), [20, 21]);
}

#[test]
fn a_kept_plan_is_only_used_while_everything_it_was_made_from_is_the_same() {
    type Change = fn(&mut Actor);
    let changes: [(&str, Change); 10] = [
        ("owned", |a| {
            a.cards.owned.insert(2, 1);
        }),
        ("equipped", |a| {
            a.cards.presets.insert(0, Selected::new());
        }),
        ("active", |a| {
            a.cards.active.remove(&30);
        }),
        ("limits", |a| {
            let mut catalog = small_catalog();
            let mut limits = catalog.levels[&1];
            limits.combinations = 1;
            catalog.levels.insert(1, limits);
            a.lookup.catalog = Some(Arc::new(catalog));
        }),
        ("healer", |a| a.cfg.healer_mresist = 90_000.),
        ("pinned", |a| a.cfg.fixed_collection_effect = Some(30)),
        ("deck", |a| a.cfg.change_deck = true),
        ("stats", |a| a.me.stats.as_mut().unwrap().stats.values[Stat::Power as usize] += 5.),
        ("class", |a| {
            a.me.template = 10103;
            let skills = a.lookup.skills.remove(&10101).unwrap();
            a.lookup.skills.insert(10103, skills);
        }),
        ("size", |_| {}),
    ];
    for (what, edit) in changes {
        let Some(mut game) = Game::new(9000) else {
            return;
        };
        game.dungeon(&[GIANT]);
        game.prepare();
        assert_eq!(game.f.actor.plans.len(), 1);
        edit(&mut game.f.actor);
        let mut kind = npc(GIANT);
        if what == "size" {
            kind.size = "small".into();
        }
        let (catalog, request) = game.f.actor.request(&kind).unwrap();
        assert!(game.f.actor.plans.get(&catalog, &request).is_none(), "{what}");
    }
}

#[test]
fn planning_ahead_waits_its_turn() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    // Not in combat, not while loading, not without stats, not for another dungeon.
    game.dungeon(&[GIANT, DRAGON]);
    game.see("S_USER_STATUS", json!({"gameId": ME, "status": 1}));
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), 0);
    game.see("S_USER_STATUS", json!({"gameId": ME, "status": 0}));
    game.f.actor.cfg.enabled = false;
    game.f.actor.next_config_read = u64::MAX;
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), 0);
    game.f.actor.cfg.enabled = true;
    game.f.actor.lookup.dungeon.continent = 1;
    game.f.actor.next_prepare = 0;
    let now = (game.f.actor.clock)();
    game.f.actor.prepare(now).unwrap();
    assert!(game.f.actor.computing.is_none());
    let stats = game.f.actor.me.stats.take();
    game.dungeon(&[GIANT, DRAGON]);
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), 0);
    game.f.actor.me.stats = stats;

    // A real boss ends the plan being made ahead and goes first.
    let slow = Arc::new(AtomicBool::new(false));
    let (send, result) = mpsc::sync_channel(1);
    let (catalog, request) = game.f.actor.request(&npc(DRAGON)).unwrap();
    game.f.actor.computing = Some(Job {
        revision: None,
        catalog,
        request: Arc::new(request),
        stop: slow.clone(),
        result,
    });
    game.spawn(7, 1000);
    game.pass(config::SETTLE_MS);
    assert!(slow.load(Ordering::Relaxed), "kept the boss waiting");
    assert!(game.f.actor.computing.as_ref().unwrap().revision.is_none(), "two at once");
    send.send(Err(anyhow::anyhow!("stopped"))).unwrap();
    game.poll();
    assert_eq!(
        game.f.actor.computing.as_ref().map(|job| job.revision),
        Some(Some(game.f.actor.revision))
    );
    game.think();
    assert_eq!(game.sent(), [change(REMOVE, 30)]);
    assert!(!game.f.actor.blocked);
}

#[test]
fn a_boss_waits_for_its_own_plan_already_being_made() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let (send, result) = mpsc::sync_channel(1);
    let (catalog, request) = game.f.actor.request(&npc(GIANT)).unwrap();
    let plan = request.plan(&catalog, &stop).unwrap();
    game.f.actor.computing = Some(Job {
        revision: None,
        catalog,
        request: Arc::new(request),
        stop: stop.clone(),
        result,
    });
    game.spawn(7, 1000);
    game.pass(config::SETTLE_MS);
    assert!(!stop.load(Ordering::Relaxed));
    send.send(Ok(plan)).unwrap();
    game.poll();
    assert!(game.f.actor.computing.is_none());
    assert_eq!(game.sent(), [change(REMOVE, 30)]);
}

#[test]
fn leaving_the_zone_ends_planning_and_drops_late_results() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    game.spawn(7, 1000);
    game.pass(config::SETTLE_MS);
    let stop = game.f.actor.computing.as_ref().unwrap().stop.clone();
    game.see("S_LOAD_TOPO", json!({"zone": 1}));
    assert!(stop.load(Ordering::Relaxed));
    game.think();
    assert!(game.f.actor.plan.is_none() && !game.f.actor.apply && !game.f.actor.blocked);
    game.pass(1000);
    assert!(game.sent().is_empty());
}

#[test]
fn kept_plans_stay_few() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let many: Vec<Id> = (1..=40).collect();
    game.dungeon(&many);
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), plans::KINDS);
    for power in 0..4 {
        game.f.actor.me.stats.as_mut().unwrap().stats.values[0] = 300. + f64::from(power);
        game.prepare();
    }
    assert_eq!(game.f.actor.plans.len(), 2 * plans::KINDS);
}

#[test]
fn a_stopped_plan_ends_with_an_error() {
    let Some(game) = Game::new(9000) else {
        return;
    };
    let (catalog, request) = game.f.actor.request(&npc(GIANT)).unwrap();
    assert!(request.plan(&catalog, &AtomicBool::new(true)).is_err());
}

#[test]
fn phantoms_and_their_lines_name_the_boss() {
    use dreadspire::{boss_of_message, boss_of_phantom};
    assert_eq!(boss_of_phantom(201), Some(1000));
    assert_eq!(boss_of_phantom(210), Some(10_000));
    assert_eq!(boss_of_phantom(200), None);
    assert_eq!(boss_of_phantom(211), None);
    assert_eq!(boss_of_message("@dungeon:9034010"), Some(1000));
    assert_eq!(boss_of_message("@Dungeon:9034044\u{b}x"), Some(10_000));
    assert_eq!(boss_of_message("@dungeon:9034011"), None);
    assert_eq!(boss_of_message("@dungeon:"), None);
    assert_eq!(boss_of_message("9034010"), None);
}

#[test]
fn an_announced_boss_gets_its_cards_before_it_appears_and_not_again() {
    for by_line in [false, true] {
        let Some(mut game) = Game::new(dreadspire::CONTINENT) else {
            return;
        };
        if by_line {
            game.say(9034015);
        } else {
            game.spawn(50, 202);
        }
        game.pass(config::SETTLE_MS);
        game.think();
        let first = game.sent();
        assert_eq!(first, [change(REMOVE, 30)]);
        // The boss appears in the middle of the swap, which simply goes on.
        game.spawn(51, 2000);
        assert_eq!(game.f.actor.target, Some(51));
        assert!(game.f.actor.expected.is_none());
        game.answer(&first[0]);
        game.finish();
        assert_eq!(game.active(), [20, 21]);
        // Hearing the line again during the fight does nothing.
        game.say(9034015);
        game.pass(1000);
        game.think();
        assert!(game.sent().is_empty());
        assert!(game.f.actor.expected.is_none());
        assert_eq!(game.f.actor.target, Some(51));
    }
}

#[test]
fn a_different_boss_than_announced_gets_its_own_cards() {
    let Some(mut game) = Game::new(dreadspire::CONTINENT) else {
        return;
    };
    game.say(9034015);
    game.pass(config::SETTLE_MS);
    game.think();
    assert_eq!(game.finish().len(), 4);
    assert_eq!(game.active(), [20, 21]);
    game.spawn(51, 1000);
    game.pass(config::SETTLE_MS);
    game.think();
    game.finish();
    assert_eq!(game.active(), [10, 11]);
    // A new line replaces an older one once no boss is there.
    game.see("S_DESPAWN_NPC", json!({"gameId": 51}));
    game.say(9034018);
    game.say(9034015);
    assert_eq!(game.f.actor.mobs[&EXPECTED].template, 2000);
    game.pass(config::SETTLE_MS);
    game.think();
    game.finish();
    assert_eq!(game.active(), [20, 21]);
}

#[test]
fn announcements_respect_every_stop() {
    // Another dungeon.
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    game.say(9034010);
    assert!(game.f.actor.expected.is_none() && game.f.actor.target.is_none());

    let announced = || {
        let mut game = Game::new(dreadspire::CONTINENT).unwrap();
        game.say(9034010);
        assert_eq!(game.f.actor.target, Some(EXPECTED));
        game
    };
    let quiet = |game: &mut Game, why: &str| {
        game.pass(1000);
        game.think();
        assert!(game.sent().is_empty(), "{why}");
    };

    // The player changes cards: hands off, also when the boss appears.
    let mut game = announced();
    game.see(ADD, json!({"id": 21}));
    quiet(&mut game, "manual edit");
    game.spawn(51, 1000);
    quiet(&mut game, "manual edit, boss here");

    // The same while the zone is still being read.
    let mut game = Game::new(dreadspire::CONTINENT).unwrap();
    let zone = game.f.actor.lookup.zones.shift_remove(&dreadspire::ZONE).unwrap();
    game.say(9034010);
    assert!(game.f.actor.target.is_none() && game.f.actor.expected.is_some());
    game.see("S_CHANGE_CARD_PRESET", json!({"preset": 1}));
    game.see("S_CHANGE_CARD_PRESET", json!({"preset": 0}));
    game.f.actor.lookup.zones.insert(dreadspire::ZONE, zone);
    game.f.actor.choose_target(true);
    assert_eq!(game.f.actor.target, Some(EXPECTED));
    quiet(&mut game, "manual edit before the zone is known");
    game.spawn(51, 1000);
    quiet(&mut game, "manual edit before the zone is known, boss here");

    // Combat: waits until it ends.
    let mut game = announced();
    game.see("S_USER_STATUS", json!({"gameId": ME, "status": 1}));
    quiet(&mut game, "combat");
    game.see("S_USER_STATUS", json!({"gameId": ME, "status": 0}));
    game.pass(config::SETTLE_MS);
    game.think();
    assert_eq!(game.finish().len(), 4);

    // Death: forgotten. The boss itself counts after reviving.
    let mut game = announced();
    game.see("S_CREATURE_LIFE", json!({"gameId": ME, "alive": false}));
    assert!(game.f.actor.expected.is_none() && game.f.actor.target.is_none());
    game.say(9034010);
    assert!(game.f.actor.expected.is_none());
    quiet(&mut game, "death");
    game.see("S_CREATURE_LIFE", json!({"gameId": ME, "alive": true}));
    game.spawn(51, 1000);
    game.pass(config::SETTLE_MS);
    game.think();
    assert_eq!(game.finish().len(), 4);

    // Another zone.
    let mut game = announced();
    game.see("S_LOAD_TOPO", json!({"zone": 1}));
    assert!(game.f.actor.expected.is_none() && game.f.actor.mobs.is_empty());
    quiet(&mut game, "zone change");

    // The boss never comes.
    let mut game = announced();
    game.pass(dreadspire::WAIT_MS);
    assert!(game.f.actor.expected.is_none() && game.f.actor.target.is_none());
    quiet(&mut game, "expired");

    // A Phantom is not a target, its health bar neither.
    let mut game = announced();
    let bar = json!({"id": 60, "huntingZoneId": dreadspire::ZONE, "templateId": 201, "curHp": 5});
    game.see("S_BOSS_GAGE_INFO", bar);
    assert_eq!(game.f.actor.target, Some(EXPECTED));
}

#[test]
fn zone_and_dungeon_messages_are_read_from_real_packets() {
    let Some(mut game) = Game::new(1) else {
        return;
    };
    for (name, version, data) in [
        ("S_LOAD_TOPO", 3, json!({"zone": 9034, "loc": {"x":0,"y":0,"z":0}, "quick": false})),
        ("S_SPAWN_ME", 3, json!({"gameId": ME, "alive": true, "loc": {"x":0,"y":0,"z":0}})),
        (
            "S_DUNGEON_EVENT_MESSAGE",
            2,
            json!({"type": 33, "chat": false, "channel": 0, "message": "@dungeon:9034015"}),
        ),
    ] {
        let d = &mut game.f.d;
        assert_eq!(d.get_compiled_definition(name, None).unwrap().0, version);
        let event = packet::event(d, name, version, &data).unwrap();
        let bytes = d.write_packet_bytes(name, Some(version), &event).unwrap();
        let fields = d.parse_packet(name, Some(version), &bytes).unwrap();
        let e = Value::Object(toolbox_plugin::game_model::packet(&fields));
        game.see(name, e);
    }
    assert_eq!(game.f.actor.continent, dreadspire::CONTINENT);
    assert_eq!(game.f.actor.mobs[&EXPECTED].template, 2000);
}

#[test]
fn a_dungeon_is_read_once_from_the_client() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let row = |id: Id, species: Id| {
        json!({"attributes": {"id": id, "speciesId": species, "size": "Large", "showAggroTarget": true}})
    };
    let mut asked = Vec::new();
    for _ in 0..40 {
        game.think();
        let questions = std::mem::take(&mut *game.f.asked.lock().unwrap());
        for question in questions {
            let query = question["query"].as_str().unwrap().to_owned();
            let argument = question["arguments"][0].clone();
            let data = match &*query {
                "/ContinentData/Continent@id=?" => json!([{
                    "name": "Continent",
                    "attributes": {"id": 9000, "channelType": "dungeon"},
                    "children": [
                        {"name": "HuntingZone", "attributes": {"id": 434}},
                        {"name": "HuntingZone", "attributes": {"id": 500}},
                        {"name": "Other", "attributes": {"id": 501}},
                    ],
                }]),
                // Two of one kind, and one more kind.
                "/NpcData@huntingZoneId=?/Template@showAggroTarget=?" => {
                    json!([row(1, GIANT), row(2, 7), row(3, 7)])
                }
                _ => json!([]),
            };
            if query.contains("Continent") || query.contains("Npc") {
                asked.push((query, argument));
            }
            game.f
                .broker
                .receive(1, json!({"id": question["id"], "success": true, "data": data}))
                .unwrap();
        }
    }
    // Zone 434 was known already.
    assert_eq!(
        asked,
        [
            ("/ContinentData/Continent@id=?".into(), json!(9000)),
            ("/NpcData@huntingZoneId=?/Template@showAggroTarget=?".into(), json!(500)),
        ]
    );
    let dungeon = &game.f.actor.lookup.dungeon;
    assert_eq!(dungeon.bosses, [npc(GIANT), npc(DRAGON)]);
    assert_eq!(dungeon.others, [npc(DRAGON), npc(GIANT), npc(7)]);
    game.prepare();
    assert_eq!(game.f.actor.plans.len(), 3);
}

#[test]
fn only_dungeons_have_zones_to_read_ahead() {
    let value = |kind: &str, id: Id| {
        json!([{
            "attributes": {"id": id, "channelType": kind},
            "children": [{"name": "HuntingZone", "attributes": {"id": 434}}],
        }])
    };
    assert_eq!(catalog::dungeon_zones(&value("dungeon", 5), 5), [434].into());
    assert!(catalog::dungeon_zones(&value("channelingZone", 5), 5).is_empty());
    assert!(catalog::dungeon_zones(&value("dungeon", 6), 5).is_empty());
    assert!(catalog::dungeon_zones(&Value::Null, 5).is_empty());
}

#[test]
fn cooldowns_come_from_the_number_or_the_name() {
    let mut catalog = Catalog::default();
    let row = |id: Id, extra: Value| {
        let mut attributes = json!({"id": id, "type": 224, "method": 4, "value": 31, "prob": 0.1});
        attributes
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({"attributes": attributes})
    };
    catalog
        .load(
            &Query::Passives(vec![]),
            &json!([
                row(1, json!({"passivityCoolTime": 30000})),
                row(2, json!({"name": "치명타 쿨타임 45 초 지속"})),
                row(3, json!({"name": "쿨타임 없음, 쿨타임20초"})),
                row(4, json!({"name": "쿨타임"})),
                row(5, json!({})),
                row(6, json!({"passivityCoolTime": -1, "name": "쿨타임 5초"})),
                row(7, json!({"passivityCoolTime": 0, "name": "쿨타임 5초"})),
            ]),
        )
        .unwrap();
    let cooldowns: Vec<_> = catalog.passives.values().map(|p| p.cooldown).collect();
    assert_eq!(
        cooldowns,
        [Some(30_000.), Some(45_000.), Some(20_000.), None, None, Some(5000.), Some(0.)]
    );
    let request = Query::Passives(vec![1]).request();
    for field in ["passivityCoolTime", "name"] {
        assert!(request.attribute_filter.as_array().unwrap().contains(&json!(field)));
    }
}

#[test]
fn temporary_bonuses_count_by_their_share_of_the_fight() {
    use planner::proc_uptime;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 5e-4, "{a} {b}");
    near(proc_uptime(0.1, 0.95, 10_000., Some(30_000.)), 0.261);
    // Starts at the first hit: once, or again and again.
    near(proc_uptime(1., 1., 21_000., None), 0.1);
    near(proc_uptime(1., 1., 21_000., Some(42_000.)), 0.5);
    near(proc_uptime(1., 1., 21_000., Some(0.)), 1.);
    near(proc_uptime(1., 1., 900_000., None), 1.);
    assert_eq!(proc_uptime(0., 1., 5000., None), 0.);
    assert_eq!(proc_uptime(1., 0., 5000., None), 0.);
    assert_eq!(proc_uptime(1., 1., 0., None), 0.);
    assert_eq!(proc_uptime(1., 1., f64::NAN, None), 0.);
    assert!(proc_uptime(1., 1., 5000., Some(f64::INFINITY)) > 0.);
}

#[test]
fn a_rare_strong_bonus_loses_to_a_steady_one_but_healers_want_its_full_defense() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let mut catalog = small_catalog();
    catalog.combinations.clear();
    for (id, bonus) in [
        (40, Passive { method: 4, probability: 0.1, ..passive(224, 90., 0) }),
        (41, passive(1001, 2000., 0)),
        (42, passive(1004, 2000., 0)),
    ] {
        catalog.passives.insert(id, bonus);
        catalog.combinations.insert(
            id,
            Combination { categories: vec![1], passives: vec![(id, 0)] },
        );
    }
    catalog.abnormalities.insert(
        90,
        Buff { kind: 0, duration: 10_000., effects: vec![(1001, 5000.), (1004, 5000.)] },
    );
    catalog.levels.get_mut(&1).unwrap().combinations = 1;
    game.f.actor.lookup.catalog = Some(Arc::new(catalog));
    let plan = |game: &Game| {
        let (catalog, request) = game.f.actor.request(&npc(GIANT)).unwrap();
        request.plan(&catalog, &AtomicBool::new(false)).unwrap()
    };
    assert_eq!(plan(&game).collections, Some(vec![41]));

    game.f.actor.me.template = 10107;
    let mut skills = game.f.actor.lookup.skills.remove(&10101).unwrap();
    skills[0].magical = true;
    game.f.actor.lookup.skills.insert(10107, skills);
    let healer = plan(&game);
    assert_eq!(healer.collections, Some(vec![40]));
    assert_eq!(healer.primary_gain, 5000.);
}

#[test]
fn the_class_decides_how_often_hits_are_critical() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let (_, request) = game.f.actor.request(&npc(GIANT)).unwrap();
    assert_eq!(request.model.crit_rate, 0.95);
    assert_eq!(request.mode.crit_rate, 0.95);
    // The average of normal and critical hits, worked out directly.
    let denom = 100_000. + 80_000. * (1. - 3000. / 13_000.) - 1000. - 11_800.;
    let hit = 1. + 60_000. / denom;
    let crit = 2. + 60_000. * 1.5 / denom;
    let expected = 4. * (0.05 * hit + 0.95 * crit);
    assert!((request.model.score(&[0.; damage::STATS.len()]) - expected).abs() < 1e-9);
    // A crit power bonus only helps the critical hits.
    let mut bonus = [0.; damage::STATS.len()];
    bonus[Stat::PhysicalCrit as usize] = 0.2;
    let expected = 4. * (0.05 * hit + 0.95 * (crit + 60_000. * 0.2 / denom));
    assert!((request.model.score(&bonus) - expected).abs() < 1e-9);
    game.f.actor.cfg.healer_mresist = 100_000.;
    let (_, request) = game.f.actor.request(&npc(GIANT)).unwrap();
    assert_eq!(request.model.healer.unwrap().flat(), 41_800.);
}

#[test]
fn lie_like_a_rug_counts_and_is_taken_out_of_the_stats_it_is_part_of() {
    let Some(mut game) = Game::new(9000) else {
        return;
    };
    let crit = |game: &Game| {
        let (_, request) = game.f.actor.request(&npc(GIANT)).unwrap();
        request.model.stats.values[Stat::PhysicalCrit as usize]
    };
    assert_eq!(crit(&game), 1.5);
    let mut catalog = small_catalog();
    catalog.passives.insert(35003301, passive(1005, 0.0369, GIANT));
    catalog.combinations.insert(
        35,
        Combination { categories: vec![1], passives: vec![(35003301, 0)] },
    );
    let counted = Effects::from_passives(&catalog, &[35003301], &npc(GIANT), true, false);
    assert_eq!(counted.additive[Stat::PhysicalCrit as usize], 0.0369);
    game.f.actor.lookup.catalog = Some(Arc::new(catalog));
    game.f.actor.me.stats.as_mut().unwrap().collections = Some(vec![35003301]);
    assert!((crit(&game) - 1.4631).abs() < 1e-9);
}
