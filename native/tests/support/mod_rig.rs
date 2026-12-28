//! A game connection for the tests that live inside a mod. Needs no reference files.
#![allow(dead_code)]
use anyhow::Result;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use toolbox_core::{PaddingTable, ProtocolCatalog};
use toolbox_native::{
    chat::Chat,
    client_data::ClientData,
    game::GameState,
    game_model::Model,
    library_state::Library,
    plugins::host,
    ports::{Services, Shared},
    query::Broker,
    runtime::{Runtime, Scope},
    session::ClientServices,
    settings::Bank,
    transport::WakeSlot,
};
use toolbox_plugin::{api, ports::Millis};

pub const ME: u64 = 1;

pub struct Rig {
    pub root: tempfile::TempDir,
    pub runtime: Runtime,
    pub dispatch: toolbox_core::Dispatch,
    pub bank: Arc<Bank>,
    pub port: api::Port,
    pub now: Arc<AtomicU64>,
    pub broker: Arc<Broker>,
    pub data: Arc<ClientData>,
    pub asked: Arc<Mutex<Vec<Value>>>,
    pub owner: api::Owner,
}
/// What a mod sent, either to the game or to the server.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub to_server: bool,
    pub name: String,
    pub data: Value,
}

type Install<'a> = &'a dyn Fn(&Path, &mut api::Runtime, &api::Owner, &mut api::Dispatch, Arc<dyn api::Chat>, Millis, &api::Services) -> Result<api::Port>;

impl Rig {
    /// Starts the mod with these settings, and logs in as this class.
    pub fn new(id: &str, file: &str, settings: &Value, class: &str, install: Install) -> Self {
        Self::with_input(id, file, settings, class, None, &|_| (), install)
    }
    /// The same, with a keyboard, and with more files in the mod's folder.
    pub fn with_input(id: &str, file: &str, settings: &Value, class: &str, input: Option<Arc<dyn toolbox_native::input::Factory>>, files: &dyn Fn(&Path), install: Install) -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("modules").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(file), settings.to_string()).unwrap();
        files(&folder);
        let catalog = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../release/data");
        let catalog = Arc::new(ProtocolCatalog::load(&catalog, "pc", 100).unwrap());
        let mut dispatch = toolbox_core::Dispatch::new(catalog, Arc::new(PaddingTable::default()), 376012, 100, 2, "pc", false);
        let mut runtime = Runtime::default();
        let now = Arc::new(AtomicU64::new(1_000_000));
        let time = now.clone();
        let clock: Millis = Arc::new(move || time.load(Ordering::Acquire));
        runtime.set_clock(clock.clone());

        let bank = Bank::new(root.path());
        let chat = Chat::install(&mut runtime, &mut dispatch, bank.get("command").unwrap(), "eme", "live").unwrap();
        let state = runtime.load("tera-game-state", Scope::Network(1)).unwrap();
        let game = GameState::install(&mut runtime, &state, &mut dispatch, Arc::new(std::time::Instant::now)).unwrap();
        let asked = Arc::new(Mutex::new(Vec::<Value>::new()));
        let questions = asked.clone();
        let broker = Broker::new(
            Arc::new(move |_, _, question| {
                questions.lock().unwrap().push(question);
                Ok(())
            }),
            clock.clone(),
        );
        let data = ClientData::start(1, 100, broker.clone()).unwrap();
        let first = asked.lock().unwrap().remove(0);
        let user = json!([{"attributes":{"id":10101,"class":class,"race":"human","gender":"male"}}]);
        broker.receive(1, json!({"id":first["id"],"success":true,"data":user})).unwrap();
        data.poll().unwrap();
        let model = Model::install(data.clone(), &mut runtime, &state, &mut dispatch, clock.clone()).unwrap();
        let library = runtime.load("library", Scope::Network(1)).unwrap();
        let library = Library::install(&mut runtime, &library, &mut dispatch, clock.clone()).unwrap();
        let owner = runtime.load(id, Scope::Network(1)).unwrap();
        let services = Services {
            shared: Arc::new(Shared::default()),
            wake: WakeSlot::default(),
            ping: Default::default(),
            tcp_stats: Default::default(),
            library: Arc::new(Mutex::new(Some(library))),
            publisher: "eme".into(),
            game,
            model: Some(model),
            client: Some(ClientServices {
                shared: None,
                game_pid: 4242,
                input,
                web: None,
                external: None,
                client_id: 1,
                server_id: json!(1),
                server_name: "test".into(),
                language: "en".into(),
                queries: broker.clone(),
                data: Some(data.clone()),
                settings: bank.clone(),
                random: Arc::new(|| 0.),
            }),
            settings: bank.clone(),
            random: Arc::new(|| 0.),
            labels: Default::default(),
            reloadable: Default::default(),
            lancer_blocks_predicted: Default::default(),
            ping_cache: Default::default(),
        };
        let offered = host::services(id, &services);
        let port = install(root.path(), &mut host::runtime(&runtime), &owner, &mut dispatch, chat, clock, &offered).unwrap();
        let mut rig = Self { root, runtime, dispatch, bank, port, now, broker, data, asked, owner };
        rig.game("S_LOGIN", 14, json!({"gameId":ME,"playerId":77,"serverId":1,"name":"Me","templateId":10101,"alive":true}));
        rig.game("S_LOAD_TOPO", 3, json!({"zone":7031}));
        rig.game("S_SPAWN_ME", 3, json!({"gameId":ME,"alive":true}));
        rig.wait(2100);
        rig.sent(&[]);
        rig
    }
    /// The raw packet after all mods, or nothing if one of them held it back.
    pub fn pass(&mut self, name: &str, version: u32, data: Value, fake: bool) -> Option<Vec<u8>> {
        let fields = toolbox_plugin::host::packet::event(&mut self.dispatch, name, version, &data).unwrap();
        let bytes = self.dispatch.write_packet_bytes(name, Some(version), &fields).unwrap();
        let passed = self.dispatch.handle(bytes, name.starts_with("S_"), fake).unwrap();
        self.wait(0);
        passed
    }
    /// A packet from the real game or server. Returns what the other side gets.
    pub fn game(&mut self, name: &str, version: u32, data: Value) -> Option<Value> {
        self.any(name, version, data, false)
    }
    /// The same from another mod.
    pub fn fake(&mut self, name: &str, version: u32, data: Value) -> Option<Value> {
        self.any(name, version, data, true)
    }
    fn any(&mut self, name: &str, version: u32, data: Value, fake: bool) -> Option<Value> {
        let bytes = self.pass(name, version, data, fake)?;
        let fields = self.dispatch.parse_packet(name, Some(version), &bytes).unwrap();
        Some(Value::Object(toolbox_plugin::game_model::packet(&fields)))
    }
    /// Lets time go by in one step, and the mod work.
    pub fn wait(&mut self, ms: u64) {
        let now = self.now.fetch_add(ms, Ordering::AcqRel) + ms;
        self.runtime.advance(&mut self.dispatch, now).unwrap();
        if let Some(poll) = self.port.poll.clone() {
            poll(&mut self.dispatch).unwrap();
        }
        assert_eq!(self.dispatch.hook_errors, Vec::<String>::new());
    }
    /// What the mod sent since the last time, without chat. `versions` says how to read them.
    pub fn sent(&mut self, versions: &[(&str, u32)]) -> Vec<Sent> {
        self.drain(versions).into_iter().filter(|sent| sent.name != "S_PRIVATE_CHAT").collect()
    }
    fn drain(&mut self, versions: &[(&str, u32)]) -> Vec<Sent> {
        let mut all = Vec::new();
        for packet in self.dispatch.drain_emitted_packets() {
            let name = self.dispatch.name_for_opcode(packet.opcode).unwrap_or("?").to_owned();
            let version = if name == "S_PRIVATE_CHAT" { Some(1) } else { versions.iter().find(|(known, _)| *known == name).map(|(_, version)| *version) };
            let data = version.map_or(Value::Null, |version| {
                Value::Object(toolbox_plugin::game_model::packet(&self.dispatch.parse_packet(&name, Some(version), &packet.data).unwrap()))
            });
            all.push(Sent { to_server: packet.outgoing, name, data });
        }
        all
    }
    /// Types a command and returns the answers, without the mod's name before them.
    pub fn say(&mut self, command: &str) -> Vec<String> {
        self.drain(&[]);
        let args: Vec<_> = command.split(' ').map(str::to_owned).collect();
        self.runtime.execute(&mut self.dispatch, &args).unwrap().expect("nobody knows this command");
        self.wait(0);
        self.heard()
    }
    /// The chat messages since the last time.
    pub fn heard(&mut self) -> Vec<String> {
        let chat = self.drain(&[]).into_iter().filter(|sent| sent.name == "S_PRIVATE_CHAT");
        chat.map(|sent| {
            let text = sent.data["message"].as_str().unwrap();
            text.split_once("] ").map_or(text, |(_, text)| text).to_owned()
        })
        .collect()
    }
    /// Answers the open questions about the game's files, until there are no more.
    pub fn answer(&mut self, answer: impl Fn(&str, &Value) -> Value) {
        loop {
            let open = std::mem::take(&mut *self.asked.lock().unwrap());
            if open.is_empty() {
                return;
            }
            for question in open {
                let data = answer(question["query"].as_str().unwrap(), &question);
                let _ = self.broker.receive(1, json!({"id":question["id"],"success":true,"data":data}));
            }
            self.data.poll().unwrap();
            self.wait(0);
        }
    }
    pub fn settings(&self, id: &str) -> Arc<toolbox_native::settings::Settings> {
        self.bank.get(id).unwrap()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(cleanup) = &self.port.cleanup {
            cleanup();
        }
    }
}
