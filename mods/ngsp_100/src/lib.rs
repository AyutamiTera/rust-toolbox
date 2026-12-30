//! NGSP: plays your own skills right away instead of after the server's answer (patch 100).
//!
//! Without the feature `mod` there is only what the app needs for the settings page.
#[cfg(feature = "mod")]
mod engine;

use serde_json::{json, Value};

pub const ID: &str = "ngsp_100";

/// Every class, in the order of the game's numbers.
pub const CLASSES: [&str; 13] = [
    "Warrior", "Lancer", "Slayer", "Berserker", "Sorcerer", "Archer", "Priest", "Mystic", "Reaper",
    "Gunner", "Brawler", "Ninja", "Valkyrie",
];
/// The setting with the skills that are left to the server: `{"Warrior": [1, 2]}`.
pub const SKILLS_OFF: &str = "skillsOff";

/// The skills of a class that NGSP plays, with their names.
pub fn skills(class: &str) -> Vec<(u32, &'static str)> {
    static ALL: std::sync::LazyLock<std::collections::BTreeMap<&str, std::collections::BTreeMap<u32, &str>>> =
        std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../assets/skill-names.json")).expect("NGSP skill names"));
    ALL.get(class).into_iter().flatten().map(|(skill, name)| (*skill, *name)).collect()
}
/// Whether the player left this skill to the server.
pub fn is_off(settings: &Value, class: &str, skill: u32) -> bool {
    settings[SKILLS_OFF][class].as_array().is_some_and(|off| off.iter().any(|id| *id == skill))
}

pub fn defaults() -> Value {
    json!({
        "enabled": true,
        "advancedCooldowns": true,
        "advancedProjectiles": true,
        "advancedNpcsAttacks": true,
        "notifications": false,
        "serverTimeout": 150,
        "warriorChainGuard": false,
        "warriorBladeRetry": true,
        "warriorItemQueue": false,
        "warriorItemCancel": false,
        "warriorWaltzWait": 1100,
        "warriorParryWait": 2200,
        "warriorDiagnostics": false,
        "skillsOff": {}
    })
}

#[cfg(feature = "mod")]
toolbox_plugin::export!("ngsp_100", toolbox_plugin_ngsp_100, engine::install);
