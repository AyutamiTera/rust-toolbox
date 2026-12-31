use super::*;
use std::{path::Path, sync::atomic::Ordering};
use toolbox_plugin::Vec3;
const ID: &str = "generic-box-opener-item-user";
use std::sync::atomic::AtomicU64;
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
    fn new() -> Self {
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

        let bank = Bank::new(root.path());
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

    fn used_items(&mut self) -> Vec<(i32, u64, Vec3)> {
        let code = self.dispatch.opcode_for_name("C_USE_ITEM").unwrap();
        let raw: Vec<Vec<u8>> = self
            .dispatch
            .emitted_packets
            .iter()
            .filter(|p| p.opcode == code)
            .map(|p| p.data.clone())
            .collect();
        raw.into_iter()
            .map(|bytes| {
                let pkt = self
                    .dispatch
                    .parse_packet("C_USE_ITEM", Some(3), &bytes)
                    .unwrap();
                let id = match pkt.get("id") {
                    Some(FieldValue::Int32(v)) => *v,
                    _ => 0,
                };
                let dbid = pkt.get("dbid").and_then(FieldValue::as_u64).unwrap_or(0);
                let loc = match pkt.get("loc") {
                    Some(FieldValue::Vec3(v)) => *v,
                    _ => Vec3::new(0.0, 0.0, 0.0),
                };
                (id, dbid, loc)
            })
            .collect()
    }
    fn command(&mut self, text: &str) -> Value {
        self.runtime
            .execute(
                &mut self.dispatch,
                &text
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>(),
            )
            .unwrap()
            .unwrap()
    }
}

#[test]
fn opens_only_pet_ids_and_waits_for_inventory() {
    let mut h = Harness::new();
    let mut bag: Vec<_> = (960499..=960540)
        .rev()
        .map(|id| (id, id as u64 + 100))
        .collect();
    h.send_inventory(&bag);
    h.command("pet box");
    for id in 960500..=960539 {
        let sent = h.used_items();
        assert_eq!(sent.len(), id as usize - 960499);
        assert_eq!(sent.last().unwrap().0, id as i32);
        assert_eq!(sent.last().unwrap().1, id as u64 + 100);
        h.advance(200);
        assert_eq!(h.used_items().len(), sent.len());
        bag.retain(|x| x.0 != id);
        h.send_inventory(&bag);
        h.advance(100);
    }
    h.advance(10000);
    assert_eq!(h.used_items().len(), 40);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn coexistence_delay_and_cancel() {
    let mut h = Harness::new();
    let pet = h.runtime.load("auto-pet", Scope::Network(1)).unwrap();
    h.runtime
        .register_command(&pet, &["pet"], |_, _, args| Ok(json!(args)))
        .unwrap();
    assert_eq!(h.command("pet"), json!([]));
    assert_eq!(h.command("pet feed"), json!(["feed"]));
    h.send_inventory(&[(960501, 22), (960501, 23)]);
    h.command("boxdelay 500");
    h.command("PET BOX");
    h.send_inventory(&[(960501, 23)]);
    h.advance(100);
    assert_eq!(h.used_items().len(), 1);
    h.advance(400);
    assert_eq!(h.used_items().len(), 2);
    h.command("pet box");
    h.send_inventory(&[(960504, 30)]);
    h.advance(10000);
    assert_eq!(h.used_items().len(), 2);
    assert!(h.runtime.errors().is_empty());
}
#[test]
fn handles_multiple_units_and_times_out_without_retrying() {
    let mut h = Harness::new();
    h.send_inventory(&[(960499, 1), (960540, 2)]);
    h.command("pet box");
    assert!(h.used_items().is_empty());
    h.send_inventory(&[(960500, 3)]);
    h.command("pet box");
    h.send_packet("S_ITEMLIST",4,json!({"gameId":77,"container":0,"pocket":0,"numPockets":1,"size":40,"first":true,"more":false,"lastInBatch":true,"items":[{"id":960500,"dbid":3,"slot":0,"amount":4}]}));
    h.advance(100);
    assert_eq!(h.used_items().len(), 2);
    h.advance(10000);
    assert_eq!(h.used_items().len(), 2);
    h.command("pet box");
    assert_eq!(h.used_items().len(), 3);
}

#[test]
fn gacha_waits_for_end_and_switches_to_the_next_box() {
    let mut h = Harness::new();
    h.send_inventory(&[(960502, 3), (960505, 4)]);
    h.command("pet box");
    h.send_packet("S_REQUEST_CONTRACT", 1, json!({"type":53,"id":22}));
    h.send_packet("S_GACHA_START", 1, json!({"id":22}));
    let count = |h: &Harness, n: &str| {
        h.dispatch
            .emitted_packets
            .iter()
            .filter(|p| Some(p.opcode) == h.dispatch.opcode_for_name(n))
            .count()
    };
    assert_eq!(count(&h, "C_GACHA_TRY"), 1);
    h.send_inventory(&[(960505, 4)]);
    h.advance(100);
    assert_eq!(h.used_items().len(), 1);
    h.send_packet("S_GACHA_END", 1, json!({"id":22}));
    h.advance(100);
    assert_eq!(count(&h, "C_GACHA_CANCEL"), 1);
    h.advance(100);
    assert_eq!(h.used_items().last().unwrap().0, 960505);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn pocket_only_and_manual_box_mode() {
    let mut h = Harness::new();
    h.send_inventory(&[]);
    h.send_packet("S_ITEMLIST",4,json!({"gameId":77,"container":0,"pocket":1,"numPockets":2,"size":40,"first":true,"more":false,"lastInBatch":true,"items":[{"id":960539,"dbid":99,"slot":0,"amount":1}]}));
    h.command("box");
    h.command("pet box");
    assert!(h.used_items().is_empty());
    h.command("box");
    h.command("pet box");
    assert_eq!(h.used_items()[0].1, 99);
    h.command("pet box");
    h.advance(10000);
    assert_eq!(h.used_items().len(), 1);
    assert!(h.runtime.errors().is_empty());
}

impl Harness {
    /// The player uses an item from the bag.
    fn use_item(&mut self, id: u32) {
        self.send_packet("C_USE_ITEM", 3, json!({"gameId": 77u64, "id": id, "dbid": 1u64, "amount": 1}));
    }
    fn opened(&mut self, id: i32) -> usize {
        self.used_items().iter().filter(|item| item.0 == id).count()
    }
}
#[test]
fn box_on_goes_on_with_the_next_box_until_box_off() {
    let mut h = Harness::new();
    h.send_inventory(&[(5001, 1), (5002, 2), (5003, 3)]);
    h.command("box on");
    for (id, left) in [(5001, vec![(5002, 2), (5003, 3)]), (5002, vec![(5003, 3)])] {
        h.use_item(id);
        h.advance(5_500);
        assert_eq!(h.opened(id as i32), 1, "{id}");
        h.send_inventory(&left);
        h.advance(5_500);
        h.advance(1);
    }
    h.command("box off");
    h.use_item(5003);
    h.advance(20_000);
    assert_eq!(h.opened(5003), 0);
    // Turning it off in the middle of a kind stops that one too.
    h.command("box on");
    h.use_item(5003);
    h.advance(5_500);
    h.command("box");
    h.advance(20_000);
    h.use_item(5003);
    h.advance(20_000);
    assert_eq!(h.opened(5003), 1);
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn plain_box_still_stops_after_one_kind() {
    let mut h = Harness::new();
    h.send_inventory(&[(5001, 1), (5002, 2)]);
    h.command("box");
    h.use_item(5001);
    h.advance(5_500);
    h.send_inventory(&[(5002, 2)]);
    h.advance(5_500);
    h.advance(1);
    h.use_item(5002);
    h.advance(20_000);
    assert_eq!((h.opened(5001), h.opened(5002)), (1, 0));
    assert!(h.runtime.errors().is_empty(), "{:?}", h.runtime.errors());
}
#[test]
fn box_on_ends_when_the_character_leaves() {
    let mut h = Harness::new();
    h.send_inventory(&[(5001, 1)]);
    h.command("box on");
    h.send_packet("S_RETURN_TO_LOBBY", 1, json!({}));
    h.use_item(5001);
    h.advance(20_000);
    assert_eq!(h.opened(5001), 0);
}
