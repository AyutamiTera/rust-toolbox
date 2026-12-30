//! The table of its own, card registration and the chat commands.
use crate::{menu, messages, ID};
use toolbox_input::{self as input, Binding, Session};
use toolbox_plugin::{
    chat::Chat,
    game::State as GameStateKind,
    game_model::Model,
    packet,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    settings::Settings,
    Dispatch, HookFilter, HookOptions, ParsedHookOutcome, RawHookOutcome,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    path::Path,
    sync::{Arc, Mutex, Weak},
};

const SLOT: &str = "CU_ASURA_CARD_FUSION_SLOT";
const START: &str = "CU_ASURA_CARD_FUSION_START";
const ACK: &str = "SU_ASURA_CARD_FUSION_SLOT_ACK";
const RESULT: &str = "SU_ASURA_CARD_FUSION_RESULT";
const STATE: &str = "SU_ASURA_CARD_FUSION_STATE";
const UPDATE: &str = "SU_ASURA_CARD_FUSION_UPDATE";
const LIMIT: u64 = 20;
const GRADES: [&str; 3] = ["common", "uncommon", "rare"];
/// Gold for one fusion of each grade. The server decides this.
const COSTS: [u64; 3] = [100, 500, 5000];
/// The game counts money in copper.
const GOLD: u64 = 10_000;
const SHOWN: usize = 10;
macro_rules! schema {
    ($name:literal) => {
        include_str!(concat!("../../../native/assets/card-fusion/376012/", $name, ".1.def"))
    };
}
const COLLECTION: &[(&str, u16, &str)] = &[
    ("S_CARD_DATA", 20604, schema!("S_CARD_DATA")),
    ("S_REGISTER_CARD", 38933, schema!("S_REGISTER_CARD")),
];
const CUSTOM: &[(&str, u16, &str)] = &[
    (SLOT, 61943, schema!("CU_ASURA_CARD_FUSION_SLOT")),
    (START, 61944, schema!("CU_ASURA_CARD_FUSION_START")),
    (RESULT, 61947, schema!("SU_ASURA_CARD_FUSION_RESULT")),
    (STATE, 61948, schema!("SU_ASURA_CARD_FUSION_STATE")),
    (ACK, 62000, schema!("SU_ASURA_CARD_FUSION_SLOT_ACK")),
    (UPDATE, 62002, schema!("SU_ASURA_CARD_FUSION_UPDATE")),
];

fn bind(d: &mut Dispatch, specs: &[(&str, u16, &str)], builtin: bool) -> Result<()> {
    for &(name, code, source) in specs {
        let pair = (d.opcode_for_name(name), d.name_for_opcode(code));
        ensure!(
            pair == (Some(code), Some(name)) || (!builtin && pair == (None, None)),
            "Incompatible binding for {name}"
        );
        ensure!(!d.has_packet_padding(name), "Unexpected padding for {name}");
        if d.definition_source(name, 1).is_ok() {
            ensure!(
                d.defined_as(name, 1, source)?
                    && d.definition_readable(name, 1)?
                    && d.definition_writeable(name, 1)?,
                "Incompatible schema for {name}"
            );
        }
    }
    for &(name, code, source) in specs {
        if d.opcode_for_name(name).is_none() {
            d.add_opcode(name, code);
        }
        d.add_definition(name, 1, source, false)?;
    }
    Ok(())
}
fn require(d: &mut Dispatch, name: &str, v: u32, write: bool) -> Result<()> {
    ensure!(
        d.opcode_for_name(name).is_some()
            && d.definition_readable(name, v)?
            && (!write || d.definition_writeable(name, v)?),
        "Missing required {name}.{v}"
    );
    // Fails if the definition cannot be compiled.
    d.flat_layout(name, Some(v))?;
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Clear,
    Add(usize),
    Result,
    Closing,
    Restart,
}
#[derive(Clone, Copy, Debug)]
struct Stack {
    id: u64,
    dbid: u64,
    amount: u64,
    grade: Option<u8>,
}
struct Run {
    grade: u8,
    check: bool,
    gold: u64,
    phase: Phase,
    contract: Option<u32>,
    replied: bool,
    cancelled: bool,
    restart: bool,
    cards: Vec<Stack>,
    left: u64,
    before: Vec<u64>,
    revision: u64,
    reward: u64,
}
struct Registration {
    stacks: VecDeque<u64>,
    pending: Option<(u64, u64)>,
}
#[derive(Clone, Copy)]
enum Alarm {
    Registration,
    NextCard,
    Open,
    Action(Phase),
    Close,
    ManualClose,
}
fn money(amount: u64) -> String {
    format!("{}g {:02}s {:02}c", commas(amount / GOLD), amount % GOLD / 100, amount % 100)
}
fn commas(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}
/// `ctrl+alt+f6` as it is shown and saved, and the keys it stands for.
fn hotkey(text: &str) -> Option<(String, Binding)> {
    let parts: Vec<_> = text.split('+').map(|part| part.trim().to_lowercase()).collect();
    let (_, modifiers) = parts.split_last()?;
    if parts.iter().any(String::is_empty) || !modifiers.iter().all(|key| matches!(key.as_str(), "ctrl" | "alt" | "shift")) {
        return None;
    }
    let binding = Binding::parse(&parts.join("+")).ok()?;
    let shown: Vec<_> = parts.iter().map(|part| {
        let mut letters = part.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default()
    }).collect();
    Some((shown.join("+"), binding))
}
/// The item of a link in chat: `1#6552@123@Name`.
fn linked_item(text: &str) -> Option<&str> {
    text.match_indices('#').find_map(|(at, _)| {
        let (id, _) = text[at + 1..].split_once('@')?;
        (!id.is_empty() && id.bytes().all(|digit| digit.is_ascii_digit())).then_some(id)
    })
}
/// Whether to answer in Russian: the game or Windows is in Russian.
fn speaks_russian(services: &Services) -> bool {
    #[cfg(windows)]
    let windows = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff == 0x19;
    #[cfg(not(windows))]
    let windows = false;
    windows || services.client.as_ref().is_some_and(|client| client.language.to_lowercase().starts_with("ru"))
}
struct Fusion {
    me: Arc<Model>,
    playing: Arc<toolbox_plugin::game::GameState>,
    chat: Arc<Chat>,
    runtime: Runtime,
    owner: Owner,
    weak: Weak<Mutex<Self>>,
    russian: bool,
    /// Missing when the app is older than this mod's settings.
    settings: Option<Arc<Settings>>,
    data: Value,
    key: Option<Binding>,
    input: Option<Arc<dyn Session>>,
    collection: Option<HashMap<u64, u64>>,
    collection_error: Option<String>,
    register: Option<Registration>,
    run: Option<Run>,
    registration_error: Option<String>,
    fusion_error: Option<String>,
    manual: Option<u32>,
    timer: Option<u64>,
    request: u32,
    revision: u64,
}
impl Fusion {
    fn say(&self, d: &mut Dispatch, msg: &str) -> Result<()> {
        let own = self.russian.then(|| messages::russian(msg));
        self.chat.message(d, Some("Card Fusion"), own.as_deref().unwrap_or(msg))
    }
    fn change(&mut self, key: &str, value: Value) -> Result<()> {
        self.data[key] = value.clone();
        self.settings.as_ref().map_or(Ok(()), |settings| settings.change(key, value, true))
    }
    fn checks(&self) -> bool {
        self.data["collectionCheck"] == true
    }
    fn blacklisted(&self, id: u64) -> bool {
        toolbox_plugin::settings::truthy(&self.data["blacklist"][id.to_string()])
    }
    fn registered(&self, id: u64) -> Option<u64> {
        self.collection.as_ref()?.get(&id).copied()
    }
    /// In copper, once the bag has loaded.
    fn money(&self) -> Option<u64> {
        let money = &self.me.inventory.metadata()["money"];
        money.as_u64().or_else(|| money.as_str()?.parse().ok())
    }
    fn show_menu(&self, d: &mut Dispatch) -> Result<()> {
        packet::send(
            d,
            "S_ANNOUNCE_UPDATE_NOTIFICATION",
            1,
            json!({"id":0,"title":"<font>Card Fusion</font>","body":menu::body(self.russian)}),
        )?;
        Ok(())
    }
    fn poll(&mut self, d: &mut Dispatch) -> Result<()> {
        let Some(session) = &self.input else { return Ok(()) };
        let pressed = session.poll().iter().any(|event| {
            event.down && !event.repeat && event.focused && self.key.as_ref().is_some_and(|key| key.matches(event))
        });
        if pressed && self.playing.state() == GameStateKind::Ingame {
            self.show_menu(d)?;
        }
        Ok(())
    }
    fn cancel(&mut self) {
        if let Some(id) = self.timer.take() {
            self.runtime.cancel_timer(id);
        }
    }
    fn alarm(&mut self, delay: u64, kind: Alarm) -> Result<()> {
        self.cancel();
        let weak = self.weak.clone();
        self.timer=Some(self.runtime.timer(&self.owner,delay,None,move|_,d,_|{
            let Some(shared)=weak.upgrade()else{return Ok(())};let mut s=shared.lock().unwrap();s.timer=None;
            match kind {
                Alarm::NextCard=>s.next_card(d),
                Alarm::Registration=>{s.register=None;s.say(d,"The server did not confirm registration. Check your collection before trying again.")},
                Alarm::Open=>s.stop(d,"The server did not grant the fusion contract."),
                Alarm::Action(Phase::Clear)=>s.stop(d,"The server did not confirm the slot clear."),
                Alarm::Action(Phase::Add(slot))=>s.stop(d,&format!("The server did not confirm slot {}.",slot+1)),
                Alarm::Action(_)=>s.stop(d,"The server did not confirm the result. Check your inventory before restarting."),
                Alarm::Close=>{if let Some(r)=s.run.as_mut(){r.restart=false;}s.say(d,"Fusion ended. The server did not confirm closure. Re-enter your character.")},
                Alarm::ManualClose=>s.say(d,"The server did not confirm closure. Re-enter your character."),
            }
        })?);
        Ok(())
    }
    fn stacks(&self) -> Vec<Stack> {
        self.me
            .inventory
            .bag_or_pocket_items()
            .into_iter()
            .filter_map(|item| {
                let i = item.lock().unwrap();
                let amount = i.fields["amount"].as_u64()?;
                let data = i.data.as_ref()?.lock().unwrap();
                if amount == 0 || data.get("combatItemType")?.as_str()? != "COLLECTION_CARD" {
                    return None;
                }
                let grade = data.get("rareGrade").and_then(|v| {
                    v.as_u64()
                        .and_then(|n| n.try_into().ok())
                        .or_else(|| v.as_str()?.parse().ok())
                });
                Some(Stack {
                    id: i.fields["id"].as_u64()?,
                    dbid: i.fields["dbid"].as_u64()?,
                    amount,
                    grade,
                })
            })
            .collect()
    }
    fn inventory_problem(&self, check: bool) -> Option<&'static str> {
        if check && self.collection.is_none() {
            return Some("Card collection data has not loaded. Run fuse again after it loads, or use fuse collection to turn off the check.");
        }
        match self.me.inventory.free_inventory_slots() {
            None => Some("Waiting for inventory data."),
            Some(0..=3) => Some("Four free inventory slots are required."),
            _ => None,
        }
    }
    fn eligible(&self, s: &Stack, grade: u8, check: bool) -> bool {
        s.grade == Some(grade)
            && !self.blacklisted(s.id)
            && (!check || self.registered(s.id).unwrap_or(0) >= LIMIT)
    }
    fn select(&self, grade: u8, check: bool) -> Vec<Stack> {
        let mut stacks = self.stacks();
        stacks.retain(|s| self.eligible(s, grade, check));
        stacks.sort_by_key(|s| std::cmp::Reverse(s.amount));
        let mut selected = Vec::new();
        for s in stacks {
            if !selected.iter().any(|x: &Stack| x.id == s.id) {
                selected.push(s);
            }
            if selected.len() == 4 {
                break;
            }
        }
        selected
    }
    fn game_id(&self) -> u64 {
        self.me.me.snapshot()["gameId"].as_u64().unwrap_or(0)
    }
    fn next_card(&mut self, d: &mut Dispatch) -> Result<()> {
        let bag = self.stacks();
        while let Some(dbid) = self.register.as_mut().and_then(|r| r.stacks.pop_front()) {
            let Some(item) = bag.iter().find(|s| s.dbid == dbid) else {
                continue;
            };
            let owned = self.registered(item.id).unwrap_or(0);
            let amount = LIMIT.saturating_sub(owned).min(item.amount);
            if amount == 0 {
                continue;
            }
            self.register.as_mut().unwrap().pending = Some((item.id, owned + amount));
            self.alarm(4000, Alarm::Registration)?;
            let sent = packet::send(
                d,
                "C_USE_ITEM",
                3,
                json!({"gameId":self.game_id(),"id":item.id,"dbid":dbid,"target":0,"amount":amount,"loc":{"x":0,"y":0,"z":0},"dest":{"x":0,"y":0,"z":0},"w":0,"unk4":false}),
            );
            if !matches!(sent, Ok(true)) {
                self.cancel();
                self.register = None;
                self.say(
                    d,
                    "Could not send the card registration request. Registration stopped.",
                )?;
            }
            return Ok(());
        }
        self.register = None;
        self.say(d, "Card registration complete.")
    }
    fn open(&mut self, d: &mut Dispatch) -> Result<()> {
        let r = self.run.as_mut().unwrap();
        r.phase = Phase::Open;
        r.replied = false;
        r.contract = None;
        self.alarm(4000, Alarm::Open)?;
        if !matches!(
            packet::send(
                d,
                "C_REQUEST_CONTRACT",
                1,
                json!({"type":103,"unk4":3,"name":"","data":[]})
            ),
            Ok(true)
        ) {
            self.cancel();
            self.run = None;
            self.say(d, "Fusion ended. Could not request a fusion contract.")?;
        }
        Ok(())
    }
    fn close(&mut self, d: &mut Dispatch, restart: bool) -> Result<()> {
        self.cancel();
        let r = self.run.as_mut().unwrap();
        r.phase = Phase::Closing;
        r.restart = restart;
        if !matches!(
            packet::send(
                d,
                "C_CANCEL_CONTRACT",
                1,
                json!({"type":103,"id":r.contract.unwrap() as i32})
            ),
            Ok(true)
        ) {
            r.restart = false;
            return self.say(d, "Fusion ended. Could not close the fusion contract. Re-enter your character.");
        }
        self.alarm(4000, Alarm::Close)
    }
    fn stop(&mut self, d: &mut Dispatch, reason: &str) -> Result<()> {
        let Some(r) = self.run.as_mut() else {
            return Ok(());
        };
        if r.cancelled || (r.phase == Phase::Closing && !r.restart) {
            return Ok(());
        }
        r.restart = false;
        let phase = r.phase;
        self.say(d, &format!("Fusion ended. {reason}"))?;
        match phase {
            Phase::Closing => Ok(()),
            Phase::Restart => {
                self.cancel();
                self.run = None;
                Ok(())
            }
            Phase::Open => {
                self.cancel();
                self.run.as_mut().unwrap().cancelled = true;
                Ok(())
            }
            _ => self.close(d, false),
        }
    }
    fn action(&mut self, d: &mut Dispatch, phase: Phase) -> Result<()> {
        let bag = self.stacks();
        let r = self.run.as_ref().unwrap();
        if phase != Phase::Clear {
            if let Some(problem) = self.inventory_problem(r.check) {
                return self.stop(d, problem);
            }
            if !r.cards.iter().all(|selected| {
                selected.amount > 0
                    && bag.iter().any(|s| {
                        s.dbid == selected.dbid && s.id == selected.id && self.eligible(s, r.grade, r.check)
                    })
            }) {
                return self.stop(d, "Selected stacks changed during placement.");
            }
        }
        if phase == Phase::Result && r.gold < COSTS[r.grade as usize] * GOLD {
            return self.stop(d, &poor(r.grade, r.gold));
        }
        let r = self.run.as_mut().unwrap();
        r.phase = phase;
        self.request = self.request.wrapping_add(1);
        let mut event =
            json!({"mode":3,"tab":0,"contractId":r.contract.unwrap(),"requestId":self.request});
        let name = match phase {
            Phase::Clear => {
                event["operation"] = json!(1);
                SLOT
            }
            Phase::Add(i) => {
                let card = r.cards[i];
                event["operation"] = json!(2);
                event["slot"] = json!(i);
                event["cardId"] = json!(card.id);
                event["amount"] = json!(1);
                event["dbid"] = json!(card.dbid);
                SLOT
            }
            Phase::Result => {
                r.revision = self.revision;
                r.before = r
                    .cards
                    .iter()
                    .map(|card| bag.iter().find(|s| s.dbid == card.dbid).unwrap().amount)
                    .collect();
                event["option"] = json!(5);
                START
            }
            _ => unreachable!(),
        };
        self.alarm(4000, Alarm::Action(phase))?;
        // Asura's client opcodes start with CU_, outside packet::send's C_ convention.
        let sent = packet::event(d, name, 1, &event)
            .and_then(|fields| d.write_message(true, name, Some(1), &fields));
        if !matches!(sent, Ok(true)) {
            self.stop(d, &format!("Could not send {name}."))?;
        }
        Ok(())
    }
    fn restart_ready(&mut self, d: &mut Dispatch) -> Result<()> {
        let Some(r) = self.run.as_ref() else {
            return Ok(());
        };
        if r.phase != Phase::Restart || self.revision <= r.revision {
            return Ok(());
        }
        if !r.cards.iter().zip(&r.before).all(|(card, before)| {
            card.id == r.reward
                || self
                    .me
                    .inventory
                    .item_by_dbid(card.dbid)
                    .and_then(|item| item.lock().unwrap().fields["amount"].as_u64())
                    .unwrap_or(0)
                    < *before
        }) {
            return Ok(());
        }
        let (grade, check) = (r.grade, r.check);
        if let Some(problem) = self.inventory_problem(check) {
            return self.stop(d, problem);
        }
        if self.select(grade, check).len() < 4 {
            self.cancel();
            self.run = None;
            return self.say(d, &format!("Fusion of {} cards completed.", GRADES[grade as usize]));
        }
        self.open(d)
    }
    fn inventory_updated(&mut self, d: &mut Dispatch) -> Result<()> {
        self.revision = self.revision.wrapping_add(1);
        let money = self.money();
        if let (Some(r), Some(money)) = (&mut self.run, money) {
            r.gold = r.gold.min(money);
        }
        self.restart_ready(d)
    }
    fn custom(&mut self, d: &mut Dispatch, name: &str, e: &Value) -> Result<bool> {
        let Some(r) = self.run.as_ref() else {
            return Ok(false);
        };
        if r.contract.map(u64::from) != e["contractId"].as_u64() {
            return Ok(false);
        }
        let mode = e["mode"] == 3 && e["tab"] == 0;
        let phase = r.phase;
        if name == STATE && !mode && phase != Phase::Closing {
            self.stop(d, "The server changed the fusion mode or tab.")?;
        } else if mode && e["requestId"] == self.request {
            match (name, phase) {
                (ACK, Phase::Clear | Phase::Add(_)) => {
                    let (op, id, amount, dbid) = match phase {
                        Phase::Add(i) => {
                            let s = r.cards[i];
                            (2, s.id, 1, s.dbid)
                        }
                        _ => (1, 0, 0, 0),
                    };
                    if e["operation"] != op
                        || e["cardId"] != id
                        || e["amount"] != amount
                        || e["dbid"] != dbid
                    {
                        self.stop(d, "The slot confirmation did not match the request.")?;
                    } else if phase == Phase::Clear {
                        if let Some(problem) = self.inventory_problem(r.check) {
                            self.stop(d, problem)?;
                        } else {
                            let grade = GRADES[r.grade as usize];
                            let cards = self.select(r.grade, r.check);
                            if cards.len() < 4 {
                                self.stop(d, &format!("Fewer than four eligible {grade} card types remain."))?;
                            } else {
                                let r = self.run.as_mut().unwrap();
                                r.left = cards.iter().map(|s| s.amount).min().unwrap();
                                r.cards = cards;
                                self.action(d, Phase::Add(0))?;
                            }
                        }
                    } else if let Phase::Add(i) = phase {
                        if i < 3 {
                            self.action(d, Phase::Add(i + 1))?;
                        } else {
                            let r = self.run.as_mut().unwrap();
                            r.left = r.left.min(e["remaining"].as_u64().unwrap_or(0));
                            if r.left == 0 {
                                self.stop(d, "The server reports no fusions available for this table.")?;
                            } else {
                                self.action(d, Phase::Result)?;
                            }
                        }
                    }
                }
                (RESULT, Phase::Result) if e["option"] == 5 => {
                    let reward = e["rewardCardId"].as_u64().unwrap_or(0);
                    if reward == 0 || e["rewardAmount"].as_u64().unwrap_or(0) == 0 {
                        self.stop(d, "The server returned no confirmed reward.")?;
                    } else {
                        let r = self.run.as_mut().unwrap();
                        for s in &mut r.cards {
                            s.amount -= 1;
                        }
                        r.gold = r.gold.saturating_sub(COSTS[r.grade as usize] * GOLD);
                        r.left = (r.left - 1).min(e["remaining"].as_u64().unwrap_or(0));
                        if r.left > 0 {
                            self.action(d, Phase::Result)?;
                        } else {
                            r.reward = reward;
                            self.close(d, true)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(true)
    }
    fn observe(&mut self, d: &mut Dispatch, name: &str, e: &Value) -> Result<bool> {
        let contract = e["id"].as_i64().unwrap_or(0) as u32;
        match name {
            "S_CARD_DATA" if e["gameId"] == self.game_id() => {
                self.collection = Some(
                    e["cards"]
                        .as_array()
                        .context("Missing collection")?
                        .iter()
                        .filter_map(|row| {
                            Some((row["cardId"].as_u64()?, row["cardCount"].as_u64()?))
                        })
                        .collect(),
                );
            }
            "S_REGISTER_CARD" => {
                if let (Some(collection), Some(id), Some(count)) = (
                    &mut self.collection,
                    e["cardId"].as_u64(),
                    e["count"].as_u64(),
                ) {
                    collection.insert(id, count);
                    if let Some(reg) = &mut self.register {
                        if let Some((pending, expected)) = reg.pending {
                            if id == pending {
                                reg.pending = None;
                                self.cancel();
                                if expected != count {
                                    self.register = None;
                                    self.say(
                                        d,
                                        "The registered card count did not match the request. Registration stopped.",
                                    )?;
                                } else {
                                    self.alarm(100, Alarm::NextCard)?;
                                }
                            }
                        }
                    }
                }
            }
            "C_USE_ITEM"
                if self.register.is_some() && self.stacks().iter().any(|s| e["id"] == s.id) =>
            {
                self.register = None;
                self.cancel();
                self.say(d, "Manual card use detected. Automatic registration stopped.")?;
            }
            SLOT | START => {
                if self.run.as_ref().and_then(|r| r.contract).map(u64::from)
                    == e["contractId"].as_u64()
                {
                    self.stop(d, "Manual fusion input detected.")?;
                }
            }
            _ if e["type"] != 103 => {}
            "C_REQUEST_CONTRACT" => {
                if self.run.as_ref().is_some_and(|r| r.phase == Phase::Open) {
                    self.cancel();
                    self.run = None;
                    self.say(d, "Random Fusion was opened manually.")?;
                } else {
                    self.stop(d, "Random Fusion was opened manually.")?;
                }
            }
            "S_REPLY_REQUEST_CONTRACT" => {
                if let Some(r) = &mut self.run {
                    if r.phase == Phase::Open {
                        r.replied = true;
                        return Ok(true);
                    }
                }
            }
            "S_REQUEST_CONTRACT" => {
                if let Some(r) = &mut self.run {
                    if r.contract == Some(contract) {
                        return Ok(true);
                    }
                    if r.phase == Phase::Open
                        && r.replied
                        && contract != 0
                        && e["senderId"] == self.me.me.snapshot()["gameId"]
                        && e["recipientId"] == 0
                    {
                        r.contract = Some(contract);
                        if r.cancelled {
                            self.close(d, false)?;
                        } else {
                            self.action(d, Phase::Clear)?;
                        }
                        return Ok(true);
                    }
                }
                self.manual = Some(contract);
                if self.run.as_ref().is_some_and(|r| r.phase == Phase::Open) {
                    self.cancel();
                    self.run = None;
                    self.say(d, "Another Random Fusion window opened.")?;
                } else {
                    self.stop(d, "Another Random Fusion window opened.")?;
                }
            }
            "S_CANCEL_CONTRACT" | "S_REJECT_CONTRACT" => {
                let rejected = name == "S_REJECT_CONTRACT";
                if !rejected && self.manual == Some(contract) {
                    self.manual = None;
                }
                if let Some(r) = &mut self.run {
                    if rejected && r.phase == Phase::Open {
                        self.cancel();
                        self.run = None;
                        self.say(d, "The server rejected opening Random Fusion.")?;
                        return Ok(true);
                    }
                    if r.contract != Some(contract) {
                        return Ok(false);
                    }
                    if !rejected && r.phase == Phase::Closing && r.restart {
                        r.contract = None;
                        r.phase = Phase::Restart;
                        r.restart = false;
                        self.cancel();
                        self.restart_ready(d)?;
                    } else if rejected {
                        self.stop(d, "The server rejected the contract action.")?;
                    } else {
                        if r.phase != Phase::Closing {
                            self.say(d, "The server closed Random Fusion.")?;
                        }
                        self.cancel();
                        self.run = None;
                    }
                    return Ok(true);
                }
            }
            "C_CANCEL_CONTRACT" => {
                if let Some(r) = &mut self.run {
                    if r.contract == Some(contract) {
                        r.phase = Phase::Closing;
                        r.restart = false;
                        self.alarm(4000, Alarm::ManualClose)?;
                        self.say(d, "Random Fusion was closed manually.")?;
                    }
                }
            }
            _ => {}
        }
        Ok(false)
    }
    fn toggle_check(&mut self, d: &mut Dispatch) -> Result<()> {
        if let Some(error) = self.fusion_error.as_ref().or(self.collection_error.as_ref()) {
            return self.say(d, &format!("Collection check is unavailable. {error}"));
        }
        if self.run.is_some() {
            return self.say(d, "Use fusestop before changing the collection check.");
        }
        let on = !self.checks();
        self.change("collectionCheck", json!(on))?;
        self.say(d, if on {
            "Collection check is <font color=\"#f04ff1c\">on</font>. Fusion requires 20 registered copies per card type."
        } else {
            "Collection check is <font color=\"#FF0000\">off</font>. Fusion can use fragments of unregistered cards."
        })
    }
    fn blacklist(&mut self, d: &mut Dispatch, action: &str, link: &str) -> Result<()> {
        let action = action.to_lowercase();
        if action == "list" {
            let mut ids: Vec<u64> = self.data["blacklist"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, on)| toolbox_plugin::settings::truthy(on))
                .filter_map(|(id, _)| id.parse().ok())
                .collect();
            if ids.is_empty() {
                return self.say(d, "The fusion blacklist is empty.");
            }
            ids.sort_unstable();
            self.say(d, "Cards in the fusion blacklist:")?;
            return ids.into_iter().try_for_each(|id| self.say(d, &format!("Card ID {id}.")));
        }
        if action != "add" && action != "remove" {
            return self.say(d, "Use cardfusion bl add [item link], cardfusion bl remove [item link], or cardfusion bl list.");
        }
        let Some(id) = linked_item(link) else {
            return self.say(d, "Link an item from chat after cardfusion bl add or cardfusion bl remove.");
        };
        let Some(id) = id.parse::<u64>().ok().filter(|id| (1..1 << 53).contains(id)) else {
            return self.say(d, "The linked item has an invalid ID.");
        };
        let add = action == "add";
        if self.blacklisted(id) == add {
            return self.say(d, &format!("Card {id} is {} in the fusion blacklist.", if add { "already" } else { "not" }));
        }
        let mut list = self.data["blacklist"].as_object().cloned().unwrap_or_default();
        if add {
            list.insert(id.to_string(), json!(true));
        } else {
            list.remove(&id.to_string());
        }
        self.change("blacklist", Value::Object(list))?;
        self.say(d, &format!("Card {id} {} the fusion blacklist.", if add { "added to" } else { "removed from" }))
    }
    fn debug(&self, d: &mut Dispatch, what: Option<&str>) -> Result<()> {
        let grade = match what {
            None | Some("gold") => None,
            Some("1") => Some(0),
            Some("2") => Some(1),
            Some("3") => Some(2),
            Some(_) => return self.say(d, "Use cardfusion debug 1, 2, or 3."),
        };
        if let Some(error) = &self.fusion_error {
            return self.say(d, &format!("Card diagnostic is unavailable. {error}"));
        }
        if what == Some("gold") {
            let (raw, shown) = self.money().map_or(("not loaded".into(), "not loaded".into()), |gold| (gold.to_string(), money(gold)));
            let [common, uncommon, rare] = COSTS.map(commas);
            return self.say(d, &format!("Gold diagnostic: raw balance={raw}; displayed balance={shown}; costs common={common} gold, uncommon={uncommon} gold, rare={rare} gold."));
        }
        let mut cards = BTreeMap::<u64, (Option<u8>, u64)>::new();
        for stack in self.stacks().iter().filter(|stack| grade.is_none() || stack.grade == grade) {
            cards.entry(stack.id).or_insert((stack.grade, 0)).1 += stack.amount;
        }
        let check = self.checks();
        self.say(d, &format!(
            "Card diagnostic: collection check {}; data {}.",
            if check { "on" } else { "off" },
            if self.collection.is_some() { "loaded" } else { "not loaded" },
        ))?;
        if cards.is_empty() {
            return self.say(d, "No card fragments found.");
        }
        let count = |number: Option<u64>| number.map_or("?".into(), |number| number.to_string());
        for (id, (grade, amount)) in cards.iter().take(SHOWN) {
            let registered = self.registered(*id);
            let status = match registered {
                _ if self.blacklisted(*id) => "blacklisted".into(),
                None if check => "missing from collection data".into(),
                Some(owned) if check && owned < LIMIT => format!("registered {owned}/{LIMIT}"),
                _ => "eligible".to_owned(),
            };
            self.say(d, &format!(
                "ID {id}: grade={}, amount={amount}, registered={}, status={status}",
                count(grade.map(u64::from)),
                count(registered),
            ))?;
        }
        if cards.len() > SHOWN {
            self.say(d, &format!("{} more card types omitted.", cards.len() - SHOWN))?;
        }
        Ok(())
    }
    fn set_hotkey(&mut self, d: &mut Dispatch, wanted: Option<&str>) -> Result<()> {
        let now = self.data["hotkey"].as_str().unwrap_or("").to_owned();
        let Some(wanted) = wanted else {
            return self.say(d, &format!("Card Fusion menu hotkey: {now}"));
        };
        let Some((shown, key)) = hotkey(wanted) else {
            return self.say(d, &format!("Could not register {wanted}. The current hotkey is still {now}."));
        };
        if shown == now && self.key.is_some() {
            return self.say(d, &format!("Card Fusion menu hotkey: {now}"));
        }
        self.key = Some(key);
        self.change("hotkey", json!(shown))?;
        self.say(d, &format!("Card Fusion menu hotkey set to {shown}."))
    }
    fn command(&mut self, d: &mut Dispatch, name: &str, args: &[String]) -> Result<()> {
        if name == "fusestop" {
            return self.stop(d, "Stopped by command.");
        }
        let arg = |at: usize| args.get(at).map(String::as_str);
        if name == "cardfusion" {
            match arg(0).map(str::to_lowercase).as_deref() {
                Some("register") => {}
                Some("stop") => {
                    if self.register.take().is_some() {
                        self.cancel();
                        return self.say(d, "Card registration stopped.");
                    }
                    return self.stop(d, "Stopped by command.");
                }
                Some("menu") => return self.show_menu(d),
                Some("reloadmenu") => {
                    self.show_menu(d)?;
                    return self.say(d, "Card Fusion menu content reloaded.");
                }
                Some("bl") => return self.blacklist(d, arg(1).unwrap_or(""), &args.get(2..).unwrap_or(&[]).join(" ")),
                Some("debug") => return self.debug(d, arg(1)),
                Some("hotkey") => return self.set_hotkey(d, arg(1)),
                _ => {
                    let key = self.data["hotkey"].as_str().unwrap_or("");
                    return self.say(d, &format!("{key} / cardfusion menu (open menu), fuse 1 (common), fuse 2 (uncommon), fuse 3 (rare), fuse collection (toggle collection check), cardfusion bl add/remove [item link] (manage fusion blacklist), cardfusion bl list, cardfusion debug [1|2|3|gold], fusestop, cardfusion register."));
                }
            }
            if let Some(error) = &self.registration_error {
                return self.say(d, &format!("Registration is unavailable. {error}"));
            }
            if self.run.is_some() || self.register.is_some() {
                return self.say(d, "Another card operation is already running.");
            }
            if self.collection.is_none()
                || self.game_id() == 0
                || self.me.inventory.free_inventory_slots().is_none()
            {
                return self.say(
                    d,
                    "Wait for your character, collection, and inventory to load.",
                );
            }
            self.register = Some(Registration {
                stacks: self.stacks().iter().map(|s| s.dbid).collect(),
                pending: None,
            });
            return self.next_card(d);
        }
        if args.len() == 1 && args[0].eq_ignore_ascii_case("collection") {
            return self.toggle_check(d);
        }
        let choice = args.first().map(String::as_str).unwrap_or("3");
        let grade = match choice {
            "1" => 0,
            "2" => 1,
            "3" => 2,
            _ => 3,
        };
        if grade > 2
            || args.len() > 2
            || args.get(1).is_some_and(|s| {
                let label = s.to_lowercase();
                label != GRADES[grade as usize] && !(grade == 1 && label == "uncommong")
            })
        {
            return self.say(
                d,
                "Use fuse 1 for common, fuse 2 for uncommon, or fuse 3 for rare. Use fuse collection to toggle the collection check.",
            );
        }
        if let Some(error) = &self.fusion_error {
            return self.say(d, &format!("Fusion is unavailable. {error}"));
        }
        if self.register.is_some() {
            return self.say(d, "Card registration is already running.");
        }
        if let Some(r) = &self.run {
            return self.say(d, if r.cancelled || r.phase == Phase::Closing {
                "Waiting for the previous contract to finish."
            } else {
                "Fusion is already running. Use fusestop to stop it."
            });
        }
        if self.manual.is_some() {
            return self.say(d, "Close the Random Fusion window first.");
        }
        let check = self.checks();
        if let Some(problem) = self.inventory_problem(check) {
            return self.say(d, problem);
        }
        let Some(gold) = self.money() else {
            return self.say(d, "Waiting for inventory gold data.");
        };
        if self.game_id() == 0 {
            return self.say(d, "Your character has not loaded yet.");
        }
        if gold < COSTS[grade as usize] * GOLD {
            return self.say(d, &poor(grade, gold));
        }
        if self.select(grade, check).len() < 4 {
            return self.say(
                d,
                &format!(
                    "Fusion needs four eligible {} card types.",
                    GRADES[grade as usize]
                ),
            );
        }
        self.run = Some(Run {
            grade,
            check,
            gold,
            phase: Phase::Open,
            contract: None,
            replied: false,
            cancelled: false,
            restart: false,
            cards: Vec::new(),
            left: 0,
            before: Vec::new(),
            revision: 0,
            reward: 0,
        });
        self.say(
            d,
            &format!("Starting fusion for {} cards.", GRADES[grade as usize]),
        )?;
        self.open(d)
    }
    fn leave(&mut self, d: &mut Dispatch) -> Result<()> {
        self.cancel();
        self.collection = None;
        self.manual = None;
        self.register = None;
        if let Some(r) = self.run.take() {
            if let Some(contract) = r.contract {
                if r.phase != Phase::Closing {
                    packet::send(
                        d,
                        "C_CANCEL_CONTRACT",
                        1,
                        json!({"type":103,"id":contract as i32}),
                    )?;
                }
            }
        }
        Ok(())
    }
}

fn poor(grade: u8, gold: u64) -> String {
    let grade = grade as usize;
    format!("Not enough gold for {} fusion (have {}, need {}). Fusion stopped.", GRADES[grade], money(gold), money(COSTS[grade] * GOLD))
}

pub fn install(
    _root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    d: &mut Dispatch,
    chat: Arc<Chat>,
    _clock: Millis,
    services: &Services,
) -> Result<Port> {
    let model = services
        .model
        .clone()
        .context("Card Fusion requires game state")?;
    model.initialize(d, "inventory")?;
    let protocol = d.protocol_version();
    let wrong = (protocol != 376012).then(|| format!("Requires Asura protocol 376012. Connected using {protocol}."));
    let collection = wrong.clone().or_else(|| bind(d, COLLECTION, true).err().map(|e| e.to_string()));
    let register_error = collection.clone().or_else(|| {
        require(d, "C_USE_ITEM", 3, true)
            .err()
            .map(|e| e.to_string())
    });
    let fusion_error = wrong.or_else(|| {
        (|| -> Result<()> {
            for name in [
                "C_REQUEST_CONTRACT",
                "S_REPLY_REQUEST_CONTRACT",
                "S_REQUEST_CONTRACT",
                "C_CANCEL_CONTRACT",
                "S_CANCEL_CONTRACT",
                "S_REJECT_CONTRACT",
            ] {
                require(d, name, 1, name.starts_with("C_"))?;
            }
            bind(d, CUSTOM, false)
        })()
        .err()
        .map(|e| e.to_string())
    });
    let seed = toolbox_plugin::random::range(&services.random, 1, i32::MAX as u64) as u32;
    let settings = services.settings.get(ID).ok();
    let data = crate::migrate(settings.as_ref().map_or(Value::Null, |settings| (*settings.data_shared()).clone()));
    let key = data["hotkey"].as_str().and_then(hotkey).map(|(_, key)| key);
    let session = input::factory(&services.wake).open(services.client.as_ref().map_or(0, |client| client.game_pid), services.wake.clone());
    let session = match session {
        Ok(session) => Some(session),
        Err(error) => {
            runtime.record_error(format!("Card Fusion: the menu hotkey does not work, use cardfusion menu instead: {error:#}"));
            None
        }
    };
    let shared = Arc::new_cyclic(|weak| {
        Mutex::new(Fusion {
            me: model,
            playing: services.game.clone(),
            russian: speaks_russian(services),
            settings: settings.clone(),
            data,
            key,
            input: session.clone(),
            collection_error: collection.clone(),
            chat,
            runtime: runtime.clone(),
            owner: owner.clone(),
            weak: weak.clone(),
            collection: None,
            register: None,
            run: None,
            manual: None,
            timer: None,
            request: seed,
            revision: 0,
            registration_error: register_error.clone(),
            fusion_error: fusion_error.clone(),
        })
    });
    let mut names = vec![];
    if collection.is_none() {
        names.extend([("S_CARD_DATA", 1), ("S_REGISTER_CARD", 1)]);
    }
    if register_error.is_none() {
        names.push(("C_USE_ITEM", 3));
    }
    if fusion_error.is_none() {
        names.extend(
            [
                "C_REQUEST_CONTRACT",
                "S_REPLY_REQUEST_CONTRACT",
                "S_REQUEST_CONTRACT",
                "S_CANCEL_CONTRACT",
                "S_REJECT_CONTRACT",
                "C_CANCEL_CONTRACT",
                SLOT,
                START,
            ]
            .map(|n| (n, 1)),
        );
    }
    for (name, version) in names {
        let outgoing = name.starts_with('C');
        let state = shared.clone();
        runtime.hook_parsed(
            owner,
            d,
            name,
            version,
            HookOptions {
                order: if outgoing { 100. } else { 0. },
                filter: HookFilter {
                    incoming: Some(!outgoing),
                    ..Default::default()
                },
                ..Default::default()
            },
            move |d, e, _, _| {
                let mut s = state.lock().unwrap();
                match s.observe(d, name, &Value::Object(toolbox_plugin::game_model::packet(e))) {
                    Ok(true) => ParsedHookOutcome::Silenced,
                    Ok(false) => ParsedHookOutcome::Pass,
                    Err(err) => {
                        s.runtime.record_error(format!("Card Fusion: {err:#}"));
                        ParsedHookOutcome::Pass
                    }
                }
            },
        )?;
    }
    if fusion_error.is_none() {
        for (name, len) in [(ACK, 40), (RESULT, 32), (STATE, 40), (UPDATE, 24)] {
            let state = shared.clone();
            runtime.hook_raw(
                owner,
                d,
                name,
                HookOptions {
                    filter: HookFilter {
                        incoming: Some(true),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                move |d, _, bytes, _, _, _| {
                    if bytes.len() != len
                        || usize::from(u16::from_le_bytes([bytes[0], bytes[1]])) != len
                    {
                        return RawHookOutcome::Pass;
                    }
                    let mut s = state.lock().unwrap();
                    let result = d.parse_packet(name, Some(1), bytes).and_then(|fields| {
                        s.custom(d, name, &Value::Object(toolbox_plugin::game_model::packet(&fields)))
                    });
                    match result {
                        Ok(true) => RawHookOutcome::Silenced,
                        Ok(false) => RawHookOutcome::Pass,
                        Err(e) => {
                            s.runtime.record_error(format!("Card Fusion: {e:#}"));
                            RawHookOutcome::Pass
                        }
                    }
                },
            )?;
        }
    }
    for name in ["fuse", "fusestop", "cardfusion"] {
        let state = shared.clone();
        runtime.register_command(owner, &[name], move |_, d, args| {
            state.lock().unwrap().command(d, name, args)?;
            Ok(Value::Null)
        })?;
    }
    let state = shared.clone();
    runtime.on(owner, "game.inventory.update", false, move |_, d, _| {
        state.lock().unwrap().inventory_updated(d)
    })?;
    for signal in ["game.leave_game", "toolbox.before_unload.card-fusion"] {
        let state = shared.clone();
        runtime.on(owner, signal, false, move |_, d, _| {
            state.lock().unwrap().leave(d)
        })?;
    }
    let mut port = Port::new(owner);
    let state = shared.clone();
    port.poll = Some(Arc::new(move |d| state.lock().unwrap().poll(d)));
    port.cleanup = Some(Arc::new(move || {
        if let Some(session) = &session {
            session.close();
        }
    }));
    port.settings = settings;
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_are_shown_the_same_way_and_mistakes_are_refused() {
        let (shown, key) = hotkey("ctrl+ALT+f6").unwrap();
        assert_eq!((shown.as_str(), key.key.code, key.modifiers), ("Ctrl+Alt+F6", 117, input::CTRL | input::ALT));
        assert_eq!(hotkey(crate::HOTKEY).unwrap().0, crate::HOTKEY);
        for wrong in ["", "+", "ctrl+", "ctrl++f6", "win+f6", "ctrl+nothing"] {
            assert!(hotkey(wrong).is_none(), "{wrong}");
        }
    }
    #[test]
    fn money_and_links_are_read() {
        assert_eq!(money(12_345_678_905), "1,234,567g 89s 05c");
        assert_eq!(money(5000 * GOLD), "5,000g 00s 00c");
        assert_eq!(linked_item("<ChatLinkAction param=\"1#301001@55@Me\">&lt;Card&gt;</ChatLinkAction>"), Some("301001"));
        assert_eq!(linked_item("301001"), None);
    }
}
