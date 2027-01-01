use super::*;
use toolbox_plugin::FieldValue;

use toolbox_core::{PaddingTable, ProtocolCatalog};
use toolbox_native::{
    chat::Chat as NativeChat,
    client_data::ClientData,
    game::GameState as NativeGameState,
    game_model::Model as NativeModel,
    plugins::host,
    ports::{Services as NativeServices, Shared},
    query::Broker,
    runtime::{Runtime as NativeRuntime, Scope},
    settings::Bank,
};

struct Harness {
    _root: tempfile::TempDir,
    runtime: NativeRuntime,
    dispatch: toolbox_core::Dispatch,
    _chat: Arc<NativeChat>,

    _port: Port,
    now: Arc<AtomicU64>,
}

impl Harness {
    fn new(auto: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/data");
        let catalog = Arc::new(ProtocolCatalog::load(&data_dir, "pc", 100).unwrap());
        let mut dispatch = toolbox_core::Dispatch::new(
            catalog,
            Arc::new(PaddingTable::default()),
            376012,
            100,
            2,
            "pc",
            false,
        );
        let mut runtime = NativeRuntime::default();
        let now = Arc::new(AtomicU64::new(1_000_000));
        let clock_ref = now.clone();
        let clock: Millis = Arc::new(move || clock_ref.load(Ordering::Acquire));
        runtime.set_clock(clock.clone());

        let defs = root.path().join("modules/auto-banker/defs");
        fs::create_dir_all(&defs).unwrap();
        for name in ["C_PUT_WARE_ITEM.3.def", "S_VIEW_WARE_EX.2.def"] {
            fs::copy(data_dir.join("../modules/auto-banker/defs").join(name), defs.join(name)).unwrap();
        }
        let bank = Bank::new(root.path());
        bank.get(ID).unwrap().change("enabled", json!(auto), false).unwrap();
        let cmd_settings = bank.get("command").unwrap();
        let chat =
            NativeChat::install(&mut runtime, &mut dispatch, cmd_settings, "eme", "live").unwrap();
        let gs_owner = runtime.load("tera-game-state", Scope::Network(1)).unwrap();
        let game = NativeGameState::install(
            &mut runtime,
            &gs_owner,
            &mut dispatch,
            Arc::new(std::time::Instant::now),
        )
        .unwrap();
        let broker = Broker::new(Arc::new(|_, _, _| Ok(())), clock.clone());
        let data = ClientData::start(1, 100, broker).unwrap();
        let model =
            NativeModel::install(data, &mut runtime, &gs_owner, &mut dispatch, clock.clone())
                .unwrap();

        let owner = runtime.load(ID, Scope::Network(1)).unwrap();
        let native_services = NativeServices {
            shared: Arc::new(Shared::default()),
            wake: Default::default(),
            ping: Default::default(),
            tcp_stats: Default::default(),
            library: Default::default(),
            publisher: "eme".into(),
            game,
            model: Some(model),
            client: None,
            settings: bank.clone(),
            random: Arc::new(|| 0.0),
            labels: Default::default(),
            reloadable: Default::default(),
            lancer_blocks_predicted: Default::default(),
            ping_cache: Default::default(),
        };
        let offered = host::services(ID, &native_services);
        let mut plugin_runtime = host::runtime(&runtime);
        let port = install(
            root.path(),
            &mut plugin_runtime,
            &owner,
            &mut dispatch,
            chat.clone(),
            clock,
            &offered,
        )
        .unwrap();

        // Log in and spawn so chat messages emit immediately.
        let mut h = Self {
            _root: root,
            runtime,
            dispatch,
            _chat: chat,

            _port: port,
            now,
        };
        h.send_packet("S_LOGIN", 14, json!({"gameId": 77u64, "templateId": 10105}));
        h.send_packet("S_SPAWN_ME", 3, json!({"gameId": 77u64, "loc": {"x": 10.0, "y": 20.0, "z": 30.0}, "w": 0.5, "alive": true}));
        h.advance(2_100);
        h.dispatch.emitted_packets.clear();
        h
    }

    fn send_packet(&mut self, name: &str, version: u32, data: Value) {
        let fields =
            toolbox_plugin::host::packet::event(&mut self.dispatch, name, version, &data).unwrap();
        let bytes = self
            .dispatch
            .write_packet_bytes(name, Some(version), &fields)
            .unwrap();
        self.dispatch
            .handle(bytes, name.starts_with("S_"), false)
            .unwrap();
        let now = self.now.load(Ordering::Acquire);
        self.runtime.advance(&mut self.dispatch, now).unwrap();
    }

    fn send_inventory(&mut self, items: &[(u32, u64)]) {
        let list: Vec<Value> = items
                .iter()
                .enumerate()
                .map(|(slot, (id, dbid))| json!({"id": id, "dbid": dbid, "slot": slot as u32, "amount": 5}))
                .collect();
        self.send_packet(
            "S_ITEMLIST",
            4,
            json!({
                "gameId": 77u64,
                "container": 0,
                "pocket": 0,
                "numPockets": 1,
                "size": 40,
                "first": true,
                "more": false,
                "lastInBatch": true,
                "items": list,
            }),
        );
    }
    fn advance(&mut self, ms: u64) {
        let now = self.now.fetch_add(ms, Ordering::AcqRel) + ms;
        self.runtime.advance(&mut self.dispatch, now).unwrap();
    }

    /// Answers the bank page asked for: 100 slots, so two pages, with item 501 on the first and 502 on the second.
    fn page(&mut self, offset: i32) {
        let id = if offset == 0 { 501 } else { 502 };
        self.send_packet("S_VIEW_WARE_EX", 2, json!({"gameId":77u64,"container":1,"offset":offset,"numUnlockedSlots":100,"items":[{"id":id,"dbid":9u64,"container":1,"slot":offset,"amount":1}]}));
    }
    fn count(&self, name: &str) -> usize {
        let code = self.dispatch.opcode_for_name(name);
        self.dispatch.emitted_packets.iter().filter(|p| Some(p.opcode) == code).count()
    }
    fn banked(&mut self) -> Vec<u64> {
        let code = self.dispatch.opcode_for_name("C_PUT_WARE_ITEM");
        let raw: Vec<_> = self.dispatch.emitted_packets.iter().filter(|p| Some(p.opcode) == code).map(|p| p.data.clone()).collect();
        raw.iter()
            .map(|data| {
                let fields = self.dispatch.parse_packet("C_PUT_WARE_ITEM", Some(3), data).unwrap();
                fields.get("id").and_then(FieldValue::as_u64).unwrap()
            })
            .collect()
    }
    fn command(&mut self, text: &str) {
        self.runtime.execute(&mut self.dispatch, &[text.to_owned()]).unwrap().unwrap();
    }
    fn open_bank(&mut self) {
        self.send_packet("S_REQUEST_CONTRACT", 1, json!({"type":26,"id":5}));
        self.page(0);
    }
}

#[test]
fn ab_banks_every_page_once_while_automatic_banking_is_off() {
    let mut h = Harness::new(false);
    h.send_inventory(&[(501, 11), (502, 12), (503, 13)]);
    h.open_bank();
    h.advance(1_000);
    assert!(h.banked().is_empty(), "off: opening the bank does nothing");
    h.command("ab");
    assert_eq!(h.count("C_VIEW_WARE"), 1);
    h.page(0);
    h.advance(150);
    h.advance(150);
    assert_eq!(h.count("C_VIEW_WARE"), 2);
    h.page(72);
    h.advance(150);
    h.advance(150);
    assert_eq!(h.banked(), [501, 502]);
    // Once: neither turning pages nor opening the bank again goes on with it.
    h.page(0);
    h.advance(1_000);
    h.send_packet("S_CANCEL_CONTRACT", 1, json!({"type":26,"id":5}));
    h.open_bank();
    h.advance(1_000);
    assert_eq!(h.banked(), [501, 502]);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn ab_needs_an_open_bank_and_stops_when_it_closes() {
    let mut h = Harness::new(false);
    h.send_inventory(&[(501, 11)]);
    h.command("ab");
    assert_eq!(h.count("C_VIEW_WARE"), 0);
    h.open_bank();
    h.command("ab");
    h.send_packet("S_CANCEL_CONTRACT", 1, json!({"type":26,"id":5}));
    h.open_bank();
    h.advance(1_000);
    assert!(h.banked().is_empty());
    h.command("ab");
    h.page(0);
    h.send_packet("S_CANCEL_CONTRACT", 1, json!({"type":26,"id":5}));
    h.advance(1_000);
    assert!(h.banked().is_empty());
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn automatic_banking_still_works_and_ab_does_not_double_it() {
    let mut h = Harness::new(true);
    h.send_inventory(&[(501, 11), (502, 12)]);
    h.open_bank();
    h.advance(150);
    assert_eq!(h.banked(), [501]);
    h.dispatch.emitted_packets.clear();
    h.send_packet("S_CANCEL_CONTRACT", 1, json!({"type":26,"id":5}));
    h.open_bank();
    h.command("ab");
    h.page(0);
    h.advance(150);
    h.advance(150);
    h.page(72);
    h.advance(150);
    h.advance(150);
    assert_eq!(h.banked(), [501, 502]);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}

fn link(id: u32, name: &str) -> String {
    format!("<ChatLinkAction param=\"1#{id}@9@Me\">&lt;{name}&gt;</ChatLinkAction>")
}
impl Harness {
    /// Types a line in the Toolbox channel, as the game sends it, and gives the answers.
    fn say(&mut self, line: &str) -> Vec<String> {
        self.raw_say(&format!("<FONT>{line}</FONT>"))
    }
    fn raw_say(&mut self, message: &str) -> Vec<String> {
        let before = self.dispatch.emitted_packets.len();
        self.send_packet("C_CHAT", 1, json!({"channel":18,"message":message}));
        let code = self.dispatch.opcode_for_name("S_PRIVATE_CHAT");
        let raw: Vec<_> = self.dispatch.emitted_packets[before..].iter().filter(|p| Some(p.opcode) == code).map(|p| p.data.clone()).collect();
        raw.iter()
            .map(|data| match self.dispatch.parse_packet("S_PRIVATE_CHAT", Some(1), data).unwrap().get("message") {
                Some(FieldValue::String(text)) => text.strip_prefix("[Auto Banker] ").unwrap().to_owned(),
                other => panic!("{other:?}"),
            })
            .collect()
    }
    fn blacklist(&self) -> Value {
        self._port.settings.as_ref().unwrap().data()["blacklist"].clone()
    }
    fn set_blacklist(&self, value: Value) {
        self._port.settings.as_ref().unwrap().change("blacklist", value, false).unwrap();
    }
    fn nothing_sent(&self) {
        assert_eq!((self.count("C_PUT_WARE_ITEM"), self.count("C_VIEW_WARE")), (0, 0));
        assert!(self.runtime.errors().is_empty(), "{:?}", self.runtime.errors());
    }
}

#[test]
fn blacklisting_with_an_open_bank_banks_nothing() {
    let mut h = Harness::new(false);
    h.send_inventory(&[(501, 11), (502, 12)]);
    h.open_bank();
    assert_eq!(h.say(&format!("ab bl {}", link(501, "Iron Ore"))), ["Iron Ore (501) will not be banked anymore."]);
    assert_eq!(h.blacklist(), json!({"501":"Iron Ore"}));
    for line in ["ab bl", "ab BL ore", "ab unbl", "ab unbl 0", "ab bl 99999999999"] {
        assert_eq!(h.say(line), [NO_ITEM], "{line}");
    }
    for line in ["ab help", "ab blacklist 501", "ab 501", "banker bl", "banker bl what 501"] {
        assert_eq!(h.say(line), [HELP], "{line}");
    }
    h.say("ab list");
    h.page(0);
    h.advance(1_000);
    h.nothing_sent();
    assert_eq!(h.blacklist(), json!({"501":"Iron Ore"}));
    // Banking leaves it out, until it is taken off.
    assert_eq!(h.say("ab"), ["Putting your items in the bank."]);
    h.page(0);
    h.advance(150);
    h.page(72);
    h.advance(150);
    assert_eq!(h.banked(), [502]);
    assert_eq!(h.say("AB UnBl 501"), ["Iron Ore (501) can be banked again."]);
    h.say("ab");
    h.page(0);
    h.advance(150);
    assert_eq!(h.banked(), [502, 501]);
}
#[test]
fn items_are_read_from_links_and_numbers() {
    let mut h = Harness::new(false);
    let (one, two) = (link(501, "Iron Ore"), link(502, "Silver Ore"));
    let both = ["Iron Ore (501) will not be banked anymore.", "Silver Ore (502) will not be banked anymore."];
    for line in [
        format!("<FONT>ab Bl {one} {two}</FONT>"),
        format!("<FONT>ab bl </FONT><FONT color=\"#112233\">{one}</FONT><FONT> </FONT><FONT>{two}</FONT>"),
        format!("<FONT>ab bl {one}</FONT> <FONT>{two}</FONT>"),
    ] {
        assert_eq!(h.raw_say(&line), both, "{line}");
        assert_eq!(h.blacklist(), json!({"501":"Iron Ore","502":"Silver Ore"}));
        h.set_blacklist(json!({}));
    }
    assert_eq!(
        h.say("ab bl 503 <ChatLinkAction param=\"1#####504@-1@Me\">&lt;Gold&gt;</ChatLinkAction> what"),
        ["Item 503 will not be banked anymore.", "Gold (504) will not be banked anymore.", "I skipped the words that are not an item link or number."]
    );
    assert_eq!(h.blacklist(), json!({"503":true,"504":"Gold"}));
    h.nothing_sent();
}
#[test]
fn names_cannot_bring_markup_into_the_chat() {
    let mut h = Harness::new(false);
    let name = "A &amp;amp; &lt;img src=&quot;x&quot;&gt; B&#39;s";
    let shown = "A &amp;amp; &lt;img src=\"x\"&gt; B's (501)";
    assert_eq!(h.say(&format!("ab bl {}", link(501, name))), [format!("{shown} will not be banked anymore.")]);
    assert_eq!(h.blacklist(), json!({"501":"A &amp; <img src=\"x\"> B's"}));
    assert_eq!(h.say("ab list")[1], shown);
    h.set_blacklist(json!({"7":"<b>\nhand-made</b>"}));
    assert_eq!(h.say("ab list")[1], "&lt;b&gt;hand-made&lt;/b&gt; (7)");
}
#[test]
fn the_list_shows_names_numbers_and_old_entries() {
    let mut h = Harness::new(false);
    h.set_blacklist(json!({}));
    assert_eq!(h.say("ab list"), ["Your blacklist is empty."]);
    h.set_blacklist(json!({"80095":true,"501":"Iron Ore","9":false}));
    assert_eq!(h.say("ab LIST"), ["Items that are never banked: 2", "Iron Ore (501), Item 80095"]);
    assert_eq!(h.say("ab bl 80095"), ["Item 80095 is already on your blacklist."]);
    assert_eq!(h.say(&format!("ab bl {}", link(80095, "Old"))), ["Old (80095) is already on your blacklist."]);
    assert_eq!(h.blacklist()["80095"], "Old");
    assert_eq!(h.say("ab unbl 9"), ["Item 9 is not on your blacklist."]);
    h.set_blacklist((1..=12).map(|id| (id.to_string(), json!(true))).collect::<serde_json::Map<_, _>>().into());
    let lines = h.say("ab list");
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert_eq!(lines[1], "Item 1, Item 2, Item 3, Item 4, Item 5");
    assert_eq!(lines[3], "Item 11, Item 12");
}
#[test]
fn the_old_commands_and_a_broken_blacklist_still_work() {
    let mut h = Harness::new(false);
    h.send_inventory(&[(501, 11)]);
    h.open_bank();
    for broken in [json!([1]), json!("no"), json!(5), json!(null)] {
        h.set_blacklist(broken);
        assert_eq!(h.say("ab list"), ["Your blacklist is empty."]);
        assert_eq!(h.say("ab unbl 501"), ["Item 501 is not on your blacklist."]);
        assert_eq!(h.say(&format!("banker bl add {}", link(501, "Iron Ore"))), ["Iron Ore (501) will not be banked anymore."]);
        assert_eq!(h.blacklist(), json!({"501":"Iron Ore"}));
    }
    assert_eq!(h.say(&format!("banker bl remove {}", link(501, "Iron Ore"))), ["Iron Ore (501) can be banked again."]);
    assert_eq!(h.blacklist(), json!({}));
    h.nothing_sent();
    h.set_blacklist(json!([1]));
    h.say("ab");
    h.page(0);
    h.advance(150);
    assert_eq!(h.banked(), [501]);
}
#[test]
fn an_item_blacklisted_during_the_wait_is_left_out_and_the_rest_goes_on() {
    let mut h = Harness::new(false);
    h.send_inventory(&[(501, 11), (502, 12)]);
    h.open_bank();
    h.say("ab");
    h.page(0);
    h.advance(100);
    h.say("ab bl 501");
    h.advance(50);
    h.advance(150);
    assert!(h.banked().is_empty());
    assert_eq!(h.count("C_VIEW_WARE"), 2, "goes on with the next page");
    h.page(72);
    h.advance(150);
    assert_eq!(h.banked(), [502]);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
