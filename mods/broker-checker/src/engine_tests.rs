use super::*;
#[path = "../../../native/tests/support/mod_rig.rs"]
mod rig;
use crate::Stat;
use rig::Rig;

const VERSIONS: [(&str, u32); 2] = [(TOOLTIP, 4), (PAGE, 1)];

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
/// The game's files: item 1 and 2 are weapons, item 3 is a potion.
fn files(query: &str, question: &Value) -> Value {
    let rows = |rows: &[Value]| -> Value { rows.iter().map(|row| json!({"attributes":row,"children":[]})).collect() };
    let asked = question["arguments"][0].as_array().cloned().unwrap_or_default();
    match query {
        "/ItemData/Item/" => rows(&[json!({"id":1,"combatItemType":"EQUIP_WEAPON"}), json!({"id":2,"combatItemType":"EQUIP_WEAPON"}), json!({"id":3,"combatItemType":"COMBAT"})]),
        "/StrSheet_Item/String/" => rows(&[
            json!({"id":1,"string":"Магический сюрикен Махтнана"}),
            json!({"id":2,"string":"Героические парные клинки Махтнана"}),
            json!({"id":3,"string":"Potion"}),
        ]),
        "/StrSheet_Passivity/String@id=?" => rows(
            &asked
                .iter()
                .map(|id| match id.as_u64().unwrap() {
                    5140010 => json!({"id":id,"tooltip":"<font color = '#00BFFF'>[Volley III]</font>$BR- text"}),
                    _ => json!({"id":id,"tooltip":"Сила повышается на $value."}),
                })
                .collect::<Vec<_>>(),
        ),
        "/Passivity/Passive@id=?" => rows(&asked.iter().map(|id| json!({"id":id,"value":"5271","method":2})).collect::<Vec<_>>()),
        _ => json!([]),
    }
}
fn play() -> Game {
    let kept = Arc::new(Mutex::new(None));
    let keep = kept.clone();
    let rig = Rig::new(ID, "config.json", &json!({}), "ninja", &move |root, runtime, owner, dispatch, chat, clock, services| {
        let (port, this) = start(root, runtime, owner, dispatch, chat, clock, services)?;
        *keep.lock().unwrap() = Some(this);
        Ok(port)
    });
    let this = kept.lock().unwrap().take().unwrap();
    let mut game = Game { rig, this };
    game.answer(files);
    game
}
fn raw_search(key: &str) -> Vec<u8> {
    let mut bytes = vec![0; 20];
    let text: Vec<u8> = key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    bytes[14..16].copy_from_slice(&20_u16.to_le_bytes());
    bytes[16..18].copy_from_slice(&(20 + text.len() as u16).to_le_bytes());
    bytes.extend(text);
    bytes
}
fn lot(listing: u32, item: u32) -> Value {
    json!({"listing":listing,"unk2":1000+listing,"unk3":0,"item":item,"quantity":1,"price":10_000,"buyout":u64::from(listing)*10_000,"name":"Seller"})
}
impl Game {
    fn search(&mut self, key: &str) {
        let mut bytes = raw_search(key);
        let code = self.dispatch.opcode_for_name(SEARCH).unwrap();
        let length = bytes.len() as u16;
        bytes[..2].copy_from_slice(&length.to_le_bytes());
        bytes[2..4].copy_from_slice(&code.to_le_bytes());
        assert_eq!(self.dispatch.handle(bytes.clone(), false, false).unwrap(), Some(bytes));
        self.wait(0);
    }
    fn page(&mut self, page: i32, count: i32, lots: &[Value]) {
        assert!(self.game(LIST, 1, json!({"page":page,"pageCount":count,"listings":lots})).is_some());
    }
    /// The options of a listing. True if the game gets to see them.
    fn options(&mut self, listing: u32, item: u32, ids: [u32; 3]) -> bool {
        let sets = json!([{"index":0,"passivities":[1, 2, 3, ids[0], ids[1], ids[2], 0]}]);
        self.game(ANSWER, 14, json!({"type":13,"dbid":1000+listing,"id":item,"passivitySet":0,"passivitySets":sets})).is_some()
    }
    fn asked_for(&mut self, ms: u64) -> Vec<(String, u64)> {
        self.wait(ms);
        let sent = self.sent(&VERSIONS);
        sent.into_iter()
            .map(|sent| {
                assert!(sent.to_server);
                let what = if sent.name == TOOLTIP { &sent.data["extraValue"] } else { &sent.data["page"] };
                (sent.name, what.as_u64().unwrap())
            })
            .collect()
    }
    fn view(&self) -> View {
        serde_json::from_value((*self.bank.desks.of(ID)[0].view()).clone()).unwrap()
    }
    fn order(&mut self, order: &Order) {
        self.bank.desks.of(ID)[0].send(json!(order));
        self.wait(0);
    }
}
fn listing(id: u64) -> Vec<(String, u64)> {
    vec![(TOOLTIP.into(), id)]
}

#[test]
fn a_run_reads_every_page_and_tells_nobody() {
    let mut game = play();
    assert!(!game.view().can_scan);
    assert_eq!(game.say("bc scan"), ["First open a list of weapons or armor at the broker."]);
    game.search("shuriken");
    game.page(0, 2, &[lot(1, 1), lot(2, 3), lot(3, 2)]);
    let view = game.view();
    assert_eq!((view.rows.len(), view.can_scan, view.search), (2, true, 1));
    assert_eq!((view.rows[0].kind.as_str(), view.rows[0].variant.as_str(), view.rows[1].variant.as_str()), ("Сюрикен", "Магические", "Героические"));
    game.order(&Order::Scan);
    assert!(game.asked_for(249).is_empty());
    game.wait(1);
    let sent = game.sent(&VERSIONS).remove(0);
    assert_eq!(sent.data, json!({"type":13,"dbid":1001,"extraValue":1,"compareWith":0,"owner":{"serverId":0,"playerId":0xffff_ffff_u32,"name":"Me"}}));
    assert_eq!(game.view().message, "Reading page 1 of 2, listing 1 of 3");
    assert!(!game.options(1, 1, [5140010, 5100001, 5100041]), "the game would open a tooltip");
    assert_eq!(game.view().rows[0].status, Status::Loading);
    game.answer(files);
    let row = game.view().rows.remove(0);
    let stat = |name: &str| Some(Stat { name: name.into(), value: 5271., color: "#58BB36".into() });
    assert_eq!((row.status, row.effect.as_str(), row.effect_color.as_str()), (Status::Ok, "Volley III", "#00BFFF"));
    assert_eq!(row.stats, [stat("Сила"), stat("Сила")]);
    // The potion is skipped.
    assert_eq!(game.asked_for(250), listing(3));
    // The player looks at it too, so the game gets its answer.
    game.game(TOOLTIP, 4, json!({"type":13,"dbid":1003,"extraValue":3}));
    assert!(game.options(3, 2, [0, 0, 0]));
    assert_eq!(game.view().rows[1].status, Status::None);
    assert_eq!(game.asked_for(250), [(PAGE.into(), 1)]);
    game.page(1, 2, &[lot(4, 1)]);
    assert_eq!(game.asked_for(250), listing(4));
    assert!(!game.options(4, 1, [5140010, 0, 5100001]));
    assert_eq!(game.view().rows[2].status, Status::Unknown);
    assert!(game.asked_for(250).is_empty());
    let view = game.view();
    assert_eq!((view.running, view.message.as_str()), (false, "Done. Pages read: 2."));
    // A click on a page shows it in the game.
    game.order(&Order::Go(1, 0));
    assert_eq!(game.asked_for(0), [(PAGE.into(), 0)]);
    game.order(&Order::Go(1, 5));
    game.order(&Order::Go(9, 0));
    assert!(game.asked_for(0).is_empty());
    // What is known about a listing stays when its page comes again.
    game.page(0, 2, &[lot(3, 2), lot(1, 1)]);
    let view = game.view();
    assert_eq!((view.rows[1].listing, view.rows[1].status, view.rows[1].place), (1, Status::Ok, 2));
}

#[test]
fn the_player_can_read_and_interrupt_by_hand() {
    let mut game = play();
    game.search("dual");
    game.page(0, 3, &[lot(1, 1), lot(2, 2)]);
    assert!(game.options(1, 1, [5140010, 5100001, 5100041]));
    game.answer(files);
    assert_eq!(game.view().rows[0].status, Status::Ok);
    assert!(game.options(9, 1, [1, 2, 3]), "not in the list");
    game.say("bc scan");
    assert_eq!(game.asked_for(250), listing(2));
    game.game(PAGE, 1, json!({"page":1}));
    assert_eq!((game.view().running, game.view().message.as_str()), (false, "You changed the page yourself."));
    assert!(game.asked_for(10_000).is_empty());
    // Three listings without an answer are enough.
    game.search("dual");
    game.page(0, 1, &[lot(1, 1), lot(2, 1), lot(3, 1), lot(4, 1)]);
    game.order(&Order::Scan);
    for id in 1..=3 {
        assert_eq!(game.asked_for(250), listing(id));
        assert!(game.asked_for(3500).is_empty());
        assert_eq!(game.view().rows[id as usize - 1].status, Status::Timeout);
    }
    assert!(game.view().message.starts_with("The broker doesn't answer."));
    game.order(&Order::Scan);
    assert_eq!(game.asked_for(250), listing(1));
    game.order(&Order::Stop);
    assert_eq!(game.view().message, "Stopped.");
}

#[test]
fn results_stay_until_the_same_list_is_searched_again() {
    let mut game = play();
    game.search("shuriken");
    game.page(0, 1, &[lot(1, 1)]);
    game.search("dual");
    assert_eq!(game.view().rows.len(), 1);
    game.page(0, 1, &[lot(2, 2), lot(3, 2)]);
    assert_eq!(game.view().rows.len(), 3);
    game.search("dual");
    assert_eq!(game.view().rows.len(), 3, "until the new ones are here");
    game.page(0, 1, &[lot(4, 2)]);
    assert_eq!(game.view().rows.iter().map(|row| row.listing).collect::<Vec<_>>(), [1, 4]);
    game.game(SORT, 1, json!({}));
    game.page(0, 1, &[lot(5, 2)]);
    assert_eq!(game.view().rows.iter().map(|row| row.listing).collect::<Vec<_>>(), [1, 5]);
    game.page(3, 1, &[]);
    assert_eq!(game.view().rows.len(), 2);
    game.game(CLOSE, 1, json!({}));
    let view = game.view();
    assert_eq!((view.search, view.can_scan, view.rows.len()), (0, false, 2));
    game.say("bc clear");
    assert!(game.view().rows.is_empty());
}

#[test]
fn the_window_opens_and_closes() {
    let mut game = play();
    assert!(game.say("bc").is_empty());
    assert_eq!((game.view().open, game.view().times), (true, 1));
    game.say("brokercheck open");
    game.order(&Order::Closed(1));
    assert!(game.view().open, "it was opened again since");
    game.order(&Order::Closed(2));
    assert!(!game.view().open);
    game.order(&Order::Open);
    game.search("dual");
    game.page(0, 1, &[lot(1, 1)]);
    game.game(LOBBY, 1, json!({}));
    assert!(!game.view().open && game.view().rows.is_empty());
}

#[test]
fn a_recording_keeps_the_packets_and_their_texts() {
    let mut game = play();
    assert_eq!(game.say("bc status"), ["Not recording. bc start: begin, bc status: numbers, bc stop: save."]);
    assert!(game.say("bc start")[0].starts_with("Recording for 3 minutes."));
    game.options(1, 1, [1, 2, 3]);
    game.search("dual");
    game.page(0, 1, &[lot(1, 1)]);
    game.game(TOOLTIP, 4, json!({"type":13,"dbid":1001}));
    game.options(1, 1, [5140010, 5100001, 5100041]);
    assert_eq!(game.say("bc status"), ["180 s left. Pages: 1, tooltips asked for: 1, tooltips received: 1."]);
    game.this.stop_capture(&mut game.rig.dispatch, "command");
    game.answer(|query, question| if query.contains("StrSheet_Passive/") { Value::Null } else { files(query, question) });
    let said = game.heard();
    let file = said.iter().find_map(|text| text.strip_prefix("Saved as ")).unwrap();
    let text = std::fs::read_to_string(game.root.path().join(file)).unwrap();
    let rows: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!((&rows[0]["protocol"], &rows[0]["mappings"][LIST]["version"]), (&json!(376012), &json!(1)));
    let packets: Vec<_> = rows.iter().filter(|row| row["kind"] == "packet").map(|row| row["name"].as_str().unwrap()).collect();
    assert_eq!(packets, [SEARCH, LIST, TOOLTIP, ANSWER], "nothing from before the list");
    assert!(rows[1]["parseError"].is_string() && rows[2]["event"]["listings"][0]["item"] == 1);
    let answer = &rows[4];
    assert_eq!((&answer["previousRequest"], &answer["listPacket"]), (&json!(3), &json!(2)));
    let tables: Vec<_> = rows.iter().filter_map(|row| row["table"].as_str()).collect();
    assert_eq!(tables, ["Passivity/Passive", "StrSheet_Passivity/String"]);
    assert!(rows.iter().any(|row| row["kind"] == "references" && row["declared"].as_array().unwrap().contains(&json!(5140010))));
    assert_eq!((&rows.last().unwrap()["kind"], &rows.last().unwrap()["reason"]), (&json!("end"), &json!("command")));

    // Without the texts it ends by itself, and in the lobby at once.
    game.wait(5);
    game.say("bc start");
    game.game(CLOSE, 1, json!({}));
    game.asked.lock().unwrap().clear();
    game.wait(6000);
    assert!(game.heard().iter().any(|text| text.starts_with("No listings came.")));
    std::thread::sleep(std::time::Duration::from_millis(5));
    game.say("bc start");
    game.game(LOBBY, 1, json!({}));
    assert!(game.heard().iter().any(|text| text.starts_with("Saved as ")));
}

#[test]
fn the_list_is_read_from_the_raw_search() {
    assert_eq!(category(&raw_search("handLeather")), "handLeather");
    assert_eq!(category(&raw_search("a b")), "");
    assert_eq!(category(&raw_search("")), "");
    assert_eq!(category(&[0; 19]), "");
    let mut bytes = raw_search("dual");
    bytes[16] = 200;
    assert_eq!(category(&bytes), "");
}
