//! Auto Banker: puts items in your bank if the bank already has some of them.
use anyhow::{Context, Result};
use serde_json::{json, Value};
#[cfg(test)]
mod tests;
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use toolbox_plugin::{
    chat::Chat,
    game_model::{Container, Item, Model},
    packet,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    settings::Settings,
    Dispatch, HookOptions, ParsedHookOutcome,
};

const ID: &str = "auto-banker";

struct Banker {
    runtime: Runtime,
    owner: Owner,
    model: Arc<Model>,
    settings: Arc<Settings>,
    next_page: Mutex<Option<Value>>,
    banking: AtomicBool,
    /// The bank the player has open: 1 is the bank, 9 the pet's.
    open: Mutex<Option<i64>>,
    /// Started with `ab`.
    manual: AtomicBool,
    /// Goes up when the work under way has to stop.
    run: AtomicU64,
}
struct Job {
    run: u64,
    event: Value,
    index: usize,
}
fn install(
    root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    _clock: Millis,
    services: &Services,
) -> Result<Port> {
    let settings = services.settings.get(ID)?;
    let model = services
        .model
        .clone()
        .context("Auto Banker requires native game state")?;
    model.initialize(dispatch, "inventory")?;
    for (name, version) in [("C_PUT_WARE_ITEM", 3), ("S_VIEW_WARE_EX", 2)] {
        let text = fs::read_to_string(
            root.join("modules/auto-banker/defs")
                .join(format!("{name}.{version}.def")),
        )?;
        dispatch.add_definition(name, version, &text, false)?;
    }
    let engine = Arc::new(Banker {
        runtime: runtime.clone(),
        owner: owner.clone(),
        model,
        settings: settings.clone(),
        next_page: Mutex::new(None),
        banking: AtomicBool::new(false),
        open: Mutex::new(None),
        manual: AtomicBool::new(false),
        run: AtomicU64::new(0),
    });
    let scope = engine.clone();
    runtime.hook_parsed(
        owner,
        dispatch,
        "S_VIEW_WARE_EX",
        2,
        HookOptions::default(),
        move |_, event, _, _| {
            let number = |name| event.get(name).map(toolbox_plugin::game_model::value).and_then(|v| v.as_i64());
            if number("action") == Some(1) {
                scope.closed();
            } else {
                *scope.open.lock().unwrap() = number("container").filter(|id| matches!(id, 1 | 9));
            }
            ParsedHookOutcome::Pass
        },
    )?;
    for name in ["S_CANCEL_CONTRACT", "C_CANCEL_CONTRACT", "S_SPAWN_ME"] {
        let scope = engine.clone();
        runtime.hook_event(owner, dispatch, name, HookOptions::default(), move |_, _| {
            scope.closed();
            None
        })?;
    }
    let scope = engine.clone();
    runtime.hook_event(
        owner,
        dispatch,
        "C_VIEW_WARE",
        HookOptions::default(),
        move |dispatch, _| {
            if scope.settings.enabled("enabled") {
                if let Err(error) = scope.view(dispatch) {
                    scope
                        .runtime
                        .record_error(format!("Auto Banker: {error:#}"));
                }
            }
            None
        },
    )?;
    let scope = engine.clone();
    runtime.hook_parsed(
        owner,
        dispatch,
        "S_REQUEST_CONTRACT",
        1,
        HookOptions::default(),
        move |dispatch, event, _, _| {
            let kind = event.get("type").map(toolbox_plugin::game_model::value);
            if kind == Some(json!(26)) && scope.settings.enabled("enabled") {
                if let Err(error) = scope.view(dispatch) {
                    scope
                        .runtime
                        .record_error(format!("Auto Banker: {error:#}"));
                }
                scope.banking.store(true, Ordering::Release);
            }
            ParsedHookOutcome::Pass
        },
    )?;
    let prefix = services.label(ID, "Auto Banker");
    let scope = engine.clone();
    let (answer, name) = (chat.clone(), prefix.clone());
    runtime.register_command(owner, &["ab"], move |_, dispatch, _| {
        let text = if scope.bank_now(dispatch)? {
            "Putting your items in the bank."
        } else {
            "Open your bank first, then type /8 ab again."
        };
        answer.message(dispatch, Some(&name), text)?;
        Ok(Value::Null)
    })?;
    runtime.register_command(owner, &["banker"], move |_, dispatch, args| {
        let message = match args.first().map(|arg| arg.to_lowercase()).as_deref() {
            None => format!(
                "Auto-Banker is now {}.",
                if settings.toggle("enabled", true)? {
                    "enabled"
                } else {
                    "disabled. With your bank open, type /8 ab to use it once"
                }
            ),
            Some("delay") => {
                let delay = toolbox_plugin::js_number::parse_int(
                    args.get(1).map(String::as_str).unwrap_or("undefined"),
                    Some(10),
                );
                settings.change("delay", json!(delay), false)?;
                format!("bank delay set to {} ms", toolbox_plugin::js_number::display(delay))
            }
            Some("bl") => {
                let action = args.get(1).map(String::as_str).unwrap_or("");
                let Some(id) = args.get(2).filter(|id| !id.is_empty()) else {
                    chat.message(
                        dispatch,
                        Some(&prefix),
                        "undefined invalid command usage consult readme for an example",
                    )?;
                    return Ok(Value::Null);
                };
                let matched =
                    id.char_indices()
                        .filter(|(_, c)| *c == '#')
                        .find_map(|(start, _)| {
                            let digits = &id[start + 1..];
                            let end = digits
                                .find(|character: char| !character.is_ascii_digit())
                                .unwrap_or(digits.len());
                            digits[end..].starts_with('@').then_some(&digits[..end])
                        });
                if let Some(digits) = matched {
                    let key =
                        toolbox_plugin::js_number::display(toolbox_plugin::js_number::parse_int(digits, Some(10)));
                    if action == "add" {
                        settings.mutate(false, |data| {
                            data["blacklist"][&key] = json!(true);
                            Ok(())
                        })?;
                        format!("added item {key} to blacklist")
                    } else if action == "remove" {
                        if !toolbox_plugin::settings::truthy(&settings.data()["blacklist"][&key]) {
                            return Ok(Value::Null);
                        }
                        settings.mutate(false, |data| {
                            data["blacklist"]
                                .as_object_mut()
                                .context("Invalid banker blacklist")?
                                .remove(&key);
                            Ok(())
                        })?;
                        format!("removed item {key} from blacklist")
                    } else {
                        return Ok(Value::Null);
                    }
                } else {
                    format!("{id} is not a valid item id, consult readme for an example")
                }
            }
            _ => return Ok(Value::Null),
        };
        chat.message(dispatch, Some(&prefix), &message)?;
        Ok(Value::Null)
    })?;
    Ok(Port {
        settings: Some(engine.settings.clone()),
        save: true,
        cleanup: Some(Arc::new(move || {
            let _ = &engine;
        })),
        ..Port::new(owner)
    })
}
impl Banker {
    fn delay(&self) -> u64 {
        toolbox_plugin::js_number::timeout(
            self.settings
                .data()
                .get("delay")
                .map(toolbox_plugin::js_number::number)
                .unwrap_or(f64::NAN),
        )
    }
    /// Banks once, from the first page of the open bank. False if no bank is open.
    fn bank_now(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<bool> {
        let Some(container) = *self.open.lock().unwrap() else {
            return Ok(false);
        };
        self.run.fetch_add(1, Ordering::AcqRel);
        *self.next_page.lock().unwrap() = None;
        self.manual.store(true, Ordering::Release);
        self.banking.store(true, Ordering::Release);
        self.view(dispatch)?;
        packet::send(
            dispatch,
            "C_VIEW_WARE",
            2,
            json!({"gameId":self.model.me.snapshot()["gameId"],"type":container,"offset":0}),
        )?;
        Ok(true)
    }
    fn closed(&self) {
        *self.open.lock().unwrap() = None;
        if self.manual.swap(false, Ordering::AcqRel) {
            self.run.fetch_add(1, Ordering::AcqRel);
            self.banking.store(false, Ordering::Release);
        }
    }
    fn stopped(&self, run: u64) -> bool {
        self.run.load(Ordering::Acquire) != run
    }
    fn view(self: &Arc<Self>, dispatch: &mut Dispatch) -> Result<()> {
        let engine = self.clone();
        let run = self.run.load(Ordering::Acquire);
        self.runtime.clone().hook_parsed(
            &self.owner,
            dispatch,
            "S_VIEW_WARE_EX",
            2,
            HookOptions {
                once: true,
                ..Default::default()
            },
            move |dispatch, event, _, _| {
                if engine.stopped(run) {
                    return ParsedHookOutcome::Pass;
                }
                if let Err(error) =
                    engine.start(dispatch, Value::Object(toolbox_plugin::game_model::packet(event)))
                {
                    engine
                        .runtime
                        .record_error(format!("Auto Banker: {error:#}"));
                }
                ParsedHookOutcome::Pass
            },
        )?;
        Ok(())
    }
    fn start(self: &Arc<Self>, dispatch: &mut Dispatch, event: Value) -> Result<()> {
        if !matches!(event["container"].as_i64(), Some(1 | 9)) {
            return Ok(());
        }
        let pages = (event["numUnlockedSlots"].as_i64().unwrap_or(0)
            - event["offset"].as_i64().unwrap_or(0)) as f64
            / 72.0;
        *self.next_page.lock().unwrap() = if pages > 1.0 {
            Some(event.clone())
        } else {
            None
        };
        if pages <= 1.0 {
            self.banking.store(false, Ordering::Release);
        }
        self.advance(dispatch, Arc::new(Mutex::new(Job { run: self.run.load(Ordering::Acquire), event, index: 0 })))
    }
    fn advance(self: &Arc<Self>, _dispatch: &mut Dispatch, job: Arc<Mutex<Job>>) -> Result<()> {
        let run = job.lock().unwrap().run;
        loop {
            let item = {
                let mut job = job.lock().unwrap();
                let items = job.event["items"]
                    .as_array()
                    .context("Invalid warehouse items")?;
                if job.index >= items.len() {
                    None
                } else {
                    let item = items[job.index].clone();
                    job.index += 1;
                    Some(item)
                }
            };
            let Some(item) = item else { break };
            let id = item["id"].as_u64().context("Invalid ware item ID")?;
            let Some(inventory) = self.model.inventory.find(Container::BagOrPockets, &[id])? else {
                continue;
            };
            if toolbox_plugin::settings::truthy(&self.settings.data()["blacklist"][id.to_string()]) {
                continue;
            }
            let amount = inventory.lock().unwrap().fields["amount"]
                .as_u64()
                .unwrap_or(0);
            if amount > 1 {
                let total = self.model.inventory.total(Container::BagOrPockets, &[id])?;
                inventory
                    .lock()
                    .unwrap()
                    .fields
                    .insert("amount".into(), json!(total));
            }
            let engine = Arc::downgrade(self);
            self.runtime.clone().timer(
                &self.owner,
                self.delay(),
                None,
                move |_, dispatch, _| {
                    if let Some(engine) = engine.upgrade().filter(|engine| !engine.stopped(run)) {
                        engine.put(dispatch, &job, &inventory)?;
                        engine.advance(dispatch, job.clone())?;
                    }
                    Ok(())
                },
            )?;
            return Ok(());
        }
        let engine = Arc::downgrade(self);
        self.runtime.clone().timer(&self.owner,self.delay(),None,move|_,dispatch,_|{if let Some(engine)=engine.upgrade().filter(|engine|!engine.stopped(run)){let next=engine.next_page.lock().unwrap().clone();if let Some(next)=next.filter(|_|engine.banking.load(Ordering::Acquire)){packet::send(dispatch,"C_VIEW_WARE",2,json!({"gameId":engine.model.me.snapshot()["gameId"],"type":next["container"],"offset":next["offset"].as_i64().unwrap_or(0)+72}))?;engine.view(dispatch)?;}}Ok(())})?;
        Ok(())
    }
    fn put(&self, dispatch: &mut Dispatch, job: &Arc<Mutex<Job>>, item: &Item) -> Result<()> {
        let event = job.lock().unwrap().event.clone();
        let item = item.lock().unwrap().fields.clone();
        packet::send(
            dispatch,
            "C_PUT_WARE_ITEM",
            3,
            json!({"gameId":self.model.me.snapshot()["gameId"],"container":event["container"],"offset":event["offset"],"fromPocket":item["pocket"],"fromSlot":item["slot"],"id":item["id"],"dbid":item["dbid"],"amount":item["amount"],"toSlot":event["offset"]}),
        )?;
        Ok(())
    }
}
toolbox_plugin::export!("auto-banker", toolbox_plugin_auto_banker, install);
