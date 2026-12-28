//! One kind of glow: which removals are still to come, and how many went out.
use crate::lookup::Found;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

/// When a removal goes out, counted from the moment the character shows up. While it loads, the
/// game may draw the glow late.
pub const ATTEMPTS: [u64; 4] = [120, 800, 2200, 4800];

/// One removal that waits for its timer.
pub struct Task {
    pub name: String,
    /// The buffs that want it. It is dropped when the last one ends.
    buffs: BTreeSet<u32>,
    pub timer: u64,
    /// Tells a timer that fires late that it was replaced.
    pub ticket: u64,
    pub attempt: usize,
    pub loading: bool,
}
#[derive(Default)]
pub struct Visual {
    pub found: Option<Found>,
    pub error: Option<String>,
    pub pending: HashMap<u64, Vec<Task>>,
    pub sent: u64,
    pub periodic: u64,
}
impl Visual {
    pub fn name(&self, buff: u32) -> Option<&String> {
        self.found.as_ref()?.names.get(&buff)
    }
    pub fn shared(&self) -> Option<&String> {
        self.found.as_ref()?.shared.as_ref()
    }
    /// Drops what waits for this character, or only what this buff wanted. Returns the timers.
    pub fn cancel(&mut self, target: u64, buff: Option<u32>) -> Vec<u64> {
        let Some(tasks) = self.pending.get_mut(&target) else { return Vec::new() };
        let mut timers = Vec::new();
        tasks.retain_mut(|task| {
            if let Some(buff) = buff {
                task.buffs.remove(&buff);
                if !task.buffs.is_empty() {
                    return true;
                }
            }
            timers.push(task.timer);
            false
        });
        if tasks.is_empty() {
            self.pending.remove(&target);
        }
        timers
    }
    pub fn clear(&mut self) -> Vec<u64> {
        self.pending.drain().flat_map(|(_, tasks)| tasks).map(|task| task.timer).collect()
    }
    /// Puts a removal on the list. One that already waits for the same glow gives way; its timer
    /// is returned.
    pub fn add(&mut self, target: u64, name: String, buff: Option<u32>, timer: u64, ticket: u64, loading: bool) -> Option<u64> {
        let tasks = self.pending.entry(target).or_default();
        // The Hymn and the Drums share a glow. It stays on the list until both are gone.
        let old = tasks.iter().position(|task| task.name == name).map(|at| tasks.remove(at));
        let (old_timer, mut buffs) = old.map_or((None, BTreeSet::new()), |task| (Some(task.timer), task.buffs));
        buffs.extend(buff);
        tasks.push(Task { name, buffs, timer, ticket, attempt: 0, loading });
        old_timer
    }
    pub fn status(&self) -> String {
        if self.error.is_some() {
            return "the game's files can't be read".into();
        }
        let Some(found) = &self.found else { return "reading the game's files".into() };
        let names: BTreeSet<_> = found.names.values().map(String::as_str).collect();
        if !names.is_empty() {
            return format!("found ({}), hidden {} times", names.into_iter().collect::<Vec<_>>().join(", "), self.sent);
        }
        let effects: BTreeSet<_> = found.references.iter().map(|link| link["effectId"].to_string()).collect();
        let why = if effects.is_empty() {
            "the game's files don't name one glow for it".into()
        } else {
            format!("no name found for {}", effects.into_iter().collect::<Vec<_>>().join(", "))
        };
        format!("{why}. Type \"auras debug\" to look into it")
    }
    pub fn report(&self, status: String) -> Value {
        let found = self.found.as_ref();
        json!({
            "status": status,
            "error": self.error,
            "sent": self.sent,
            "periodic": self.periodic,
            "sharedName": found.and_then(|found| found.shared.clone()),
            "references": found.map_or(&[][..], |found| &found.references),
            "resources": found.map(|found| found.names.clone()).unwrap_or_default(),
            "effects": found.map_or(&[][..], |found| &found.effects),
        })
    }
}
