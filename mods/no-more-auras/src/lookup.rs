//! Finds the names of the glows in the game's own files. Without a clear answer nothing is hidden.
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use toolbox_plugin::{
    query::{Broker, Request, Ticket},
    runtime::Owner,
};

/// The short bonuses that the party gets. Their packets never lead to a glow.
pub const HYMN: [u32; 5] = [18869, 18871, 18873, 18875, 18877];
pub const DRUMS: [u32; 5] = [18828, 18830, 18832, 18834, 18836];
pub const STANCES: [u32; 4] = [100200, 100201, 100202, 100203];
/// What comes with a stance, but doesn't glow.
pub const STANCE_EFFECTS: [u32; 6] = [100297, 100298, 100299, 100296, 100204, 100302];
/// Where the gear's lines are that can have one of the two auras.
const GEAR_LINES: std::ops::RangeInclusive<u32> = 5140001..=5140100;
const TIMEOUT_MS: u64 = 60_000;

pub fn bonus(id: u32) -> Option<&'static str> {
    if HYMN.contains(&id) { Some("hymn") } else { DRUMS.contains(&id).then_some("drums") }
}

/// Where to ask the game.
pub struct Asker {
    pub broker: std::sync::Arc<Broker>,
    pub client: u64,
    pub owner: Owner,
}
impl Asker {
    pub fn ask(&self, query: &str, arguments: Value, children: bool, only: Value) -> Result<Ticket, String> {
        let request = Request { query: query.into(), arguments, find_all: true, children, attribute_filter: only };
        self.broker.request(self.client, &self.owner, request, TIMEOUT_MS).map_err(|error| format!("{error:#}"))
    }
    pub fn rows(&self, table: &str, ids: &[u32], children: bool) -> Result<Ticket, String> {
        self.ask(&format!("/{table}@id=?"), json!([ids]), children, Value::Null)
    }
}
/// One node, several, or none.
pub fn nodes(reply: Value) -> Vec<Value> {
    match reply {
        Value::Array(nodes) => nodes,
        Value::Null => Vec::new(),
        node => vec![node],
    }
}
/// A whole number, also one that is written as text.
pub fn whole(value: &Value) -> Option<u32> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        value => value.as_u64().and_then(|number| number.try_into().ok()).or_else(|| {
            value.as_f64().filter(|number| number.fract() == 0. && (0. ..=f64::from(u32::MAX)).contains(number)).map(|number| number as u32)
        }),
    }
}

/// The auras that come from gear, with their family.
pub struct Auras {
    pub ids: BTreeMap<u32, &'static str>,
    pub lines: Vec<Value>,
}
impl Default for Auras {
    fn default() -> Self {
        // Each aura is the one just before its bonus.
        let family = |ids: [u32; 5], name| ids.map(|id| (id - 1, name));
        Self { ids: family(HYMN, "hymn").into_iter().chain(family(DRUMS, "drums")).collect(), lines: Vec::new() }
    }
}
impl Auras {
    pub fn read(&mut self, lines: Vec<Value>, texts: Vec<Value>) {
        for line in lines {
            let mut line = line["attributes"].clone();
            let id = whole(&line["id"]);
            let text = texts.iter().rev().map(|text| &text["attributes"]).find(|text| id.is_some() && whole(&text["id"]) == id);
            let label = text.map_or(String::new(), |text| {
                format!("{} {}", text["name"].as_str().unwrap_or(""), text["tooltip"].as_str().unwrap_or("")).to_lowercase()
            });
            let has = |names: [&str; 2]| names.iter().any(|name| label.contains(name));
            let family = if has(["гимн смелости", "hymn of courage"]) {
                "hymn"
            } else if has(["военные барабаны", "war drums"]) {
                "drums"
            } else {
                continue;
            };
            if whole(&line["type"]) == Some(53) {
                if let Some(id) = whole(&line["value"]) {
                    if id > 0 && bonus(id).is_none() && !STANCES.contains(&id) && !STANCE_EFFECTS.contains(&id) {
                        self.ids.insert(id, family);
                    }
                }
            }
            line["family"] = json!(family);
            self.lines.push(line);
        }
    }
}

/// What the game's files say about one kind of glow.
#[derive(Default)]
pub struct Found {
    /// The name of the glow for each buff that has exactly one.
    pub names: BTreeMap<u32, String>,
    pub effects: Vec<Value>,
    pub references: Vec<Value>,
    /// The effect that is known to be the glow, and its name if the files agree.
    pub effect: u32,
    pub shared: Option<String>,
}
/// Buffs and the one effect each of them points at, before the names of the effects are known.
#[derive(Default)]
pub struct Links {
    stance: bool,
    effects: BTreeMap<u32, BTreeSet<u32>>,
    names: BTreeMap<u32, BTreeSet<String>>,
    references: Vec<Value>,
}
fn is_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    (1..=255).contains(&name.len())
        && name.bytes().all(|sign| sign.is_ascii_alphanumeric() || b"_.-".contains(&sign))
        && low.bytes().any(|sign| sign.is_ascii_lowercase())
        && !matches!(low.as_str(), "none" | "null" | "true" | "false")
        && !low.starts_with("icon_")
}
/// Whether an old, flat record keeps its glow under this name: "loopEffectId", "effect" and so on.
fn is_effect_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let key = ["loop", "attach", "visual", "abnormality"].iter().find_map(|start| key.strip_prefix(start)).unwrap_or(&key);
    matches!(key, "effect" | "effectid" | "effectresource")
}
impl Links {
    pub fn read(stance: bool, ids: &[u32], buffs: Vec<Value>) -> Self {
        let mut links = Self { stance, ..Self::default() };
        for buff in buffs {
            let Some(id) = whole(&buff["attributes"]["id"]).filter(|id| ids.contains(id)) else { continue };
            let mut own = BTreeSet::new();
            for child in buff["children"].as_array().into_iter().flatten().filter(|child| child["name"] == "AbnormalityEffect") {
                let Some(effect) = whole(&child["attributes"]["effectId"]).filter(|effect| *effect > 0) else { continue };
                links.references.push(json!({"id":id,"effectId":effect,"effectPart":child["attributes"]["effectPart"]}));
                own.insert(effect);
            }
            if own.len() == 1 {
                links.effects.entry(own.pop_first().unwrap()).or_default().insert(id);
                continue;
            }
            if !own.is_empty() || !stance {
                continue;
            }
            for (key, value) in buff["attributes"].as_object().into_iter().flatten().filter(|(key, _)| is_effect_key(key)) {
                let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
                if !text.is_empty() && text.bytes().all(|sign| sign.is_ascii_digit()) {
                    if let Some(effect) = whole(value).filter(|effect| *effect > 0) {
                        links.effects.entry(effect).or_default().insert(id);
                        continue;
                    }
                }
                if !key.to_ascii_lowercase().ends_with("id") && value.is_string() {
                    links.name(id, &text);
                }
            }
        }
        links
    }
    fn name(&mut self, id: u32, name: &str) {
        if is_name(name) {
            self.names.entry(id).or_default().insert(name.to_owned());
        }
    }
    /// The effects whose names are needed.
    pub fn effects(&self) -> Vec<u32> {
        self.effects.keys().copied().collect()
    }
    pub fn finish(mut self, effects: Vec<Value>) -> Found {
        for effect in &effects {
            let buffs = whole(&effect["attributes"]["id"]).and_then(|id| self.effects.get(&id)).cloned().unwrap_or_default();
            for id in buffs {
                self.name(id, effect["attributes"]["resource"].as_str().unwrap_or(""));
            }
        }
        let names: BTreeMap<_, _> = self.names.into_iter().filter(|(_, names)| names.len() == 1).map(|(id, mut names)| (id, names.pop_first().unwrap())).collect();
        let effect = if self.stance { 21524001 } else { 50321 };
        let mut shared: BTreeSet<_> =
            self.references.iter().filter(|link| link["effectId"] == effect).filter_map(|link| names.get(&whole(&link["id"])?)).collect();
        let shared = (shared.len() == 1).then(|| shared.pop_first().unwrap().clone());
        Found { names, effects, references: self.references, effect, shared }
    }
}

/// Reads one kind of glow, step by step.
pub struct Reading {
    pub stance: bool,
    ids: Vec<u32>,
    step: Step,
}
enum Step {
    Buffs(Ticket),
    Effects(Links, Ticket),
}
impl Reading {
    pub fn start(asker: &Asker, stance: bool, ids: Vec<u32>) -> Result<Self, String> {
        let ticket = asker.rows("Abnormality/Abnormal", &ids, true)?;
        Ok(Self { stance, ids, step: Step::Buffs(ticket) })
    }
    /// The next step, or what was found.
    pub fn go_on(self, asker: &Asker) -> Result<std::ops::ControlFlow<Found, Self>, String> {
        use std::ops::ControlFlow::{Break, Continue};
        let ticket = match &self.step {
            Step::Buffs(ticket) | Step::Effects(_, ticket) => ticket,
        };
        let Some(reply) = ticket.poll() else { return Ok(Continue(self)) };
        let rows = nodes(reply?);
        match self.step {
            Step::Buffs(_) => {
                let links = Links::read(self.stance, &self.ids, rows);
                let effects = links.effects();
                if effects.is_empty() {
                    return Ok(Break(links.finish(Vec::new())));
                }
                let ticket = asker.rows("EffectData/Effect", &effects, false)?;
                Ok(Continue(Self { step: Step::Effects(links, ticket), ..self }))
            }
            Step::Effects(links, _) => Ok(Break(links.finish(rows))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_link_gives_a_name() {
        let effect = |id: u32| json!({"name":"AbnormalityEffect","attributes":{"type":4,"value":"1.25","effectId":id,"effectPart":"FXCenter55"}});
        let other = json!({"name":"AbnormalityEffect","attributes":{"type":264,"value":"100297"}});
        let links = Links::read(true, &STANCES, vec![
            json!({"attributes":{"id":100200},"children":[effect(21524001)]}),
            json!({"attributes":{"id":100201},"children":[effect(21524001), other]}),
            json!({"attributes":{"id":100202,"loopEffectResource":"Test.Loop","effectId":0,"icon":"Icon_X.A"}}),
            json!({"attributes":{"id":100203},"children":[effect(21524001), effect(55)]}),
            json!({"attributes":{"id":7},"children":[effect(9)]}),
        ]);
        assert_eq!(links.effects(), [21524001]);
        let found = links.finish(vec![json!({"attributes":{"id":21524001,"resource":"Test.Glow"}})]);
        assert_eq!(found.names, BTreeMap::from([(100200, "Test.Glow".into()), (100201, "Test.Glow".into()), (100202, "Test.Loop".into())]));
        assert_eq!((found.shared.as_deref(), found.references.len()), (Some("Test.Glow"), 4));
        // Gear needs the link itself.
        let gear = Links::read(false, &[18827], vec![json!({"attributes":{"id":18827,"effectResource":"Test.Flat"}})]);
        assert!(gear.finish(vec![]).names.is_empty());
        for name in ["", "none", "Icon_Buff.X", "123", "a b", "NULL"] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn gear_lines_name_more_auras() {
        let mut auras = Auras::default();
        assert_eq!(auras.ids.len(), 10);
        let line = |id: u32, kind: u32, value: &str| json!({"attributes":{"id":id,"type":kind,"value":value}});
        let text = |id: u32, text: &str| json!({"attributes":{"id":id,"name":"","tooltip":text}});
        auras.read(
            vec![line(5140001, 53, "777"), line(5140002, 53, "18828"), line(5140003, 53, "888"), line(5140004, 4, "999")],
            vec![text(5140001, "[Hymn of Courage I]"), text(5140002, "War Drums"), text(5140003, "Something"), text(5140004, "Военные барабаны")],
        );
        assert_eq!((auras.ids.len(), auras.ids.get(&777), auras.lines.len()), (11, Some(&"hymn"), 3));
    }
}
pub fn gear_lines() -> Vec<u32> {
    GEAR_LINES.collect()
}
