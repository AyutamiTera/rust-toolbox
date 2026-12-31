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
