//! Skill Direction Warrior 2.0.1: turns Leaping Strike, Cross Parry and Evasive Roll to where the
//! player holds W, A, S or D, before the game and Ping Remover or NGSP see the cast.
//!
//! The original asked an AutoHotkey script for the keys. This one asks Windows itself.
use anyhow::{Context, Result};
use serde_json::{json, Value};

pub mod direction;
#[cfg(feature = "mod")]
mod engine;
#[cfg(feature = "mod")]
mod keys;

pub const ID: &str = "skill-direction-warrior";
pub const VERSION: f64 = 3.0;
pub const SETTINGS: &str = include_str!("../../../release/modules/skill-direction-warrior/config.json");
/// The switches of the three skills, as `skill.option`.
pub const OPTIONS: [&str; 4] = ["leap.wasd", "leap.default_back", "parry.wasd", "roll.default_back"];

pub fn defaults() -> Value {
    migrate(&json!({}))
}

/// Files of every version, like in the original.
pub fn migrate(old: &Value) -> Value {
    let bool = |value: &Value, fallback: bool| value.as_bool().unwrap_or(fallback);
    let back = old["mode"] == "back";
    let skills = &old["skills"];
    json!({
        "enabled": bool(&old["enabled"], true),
        "inputMode": if old["inputMode"] == "physical" { "physical" } else { "remote" },
        "debug": bool(&old["debug"], false),
        "skills": {
            "leap": {
                "wasd": bool(&skills["leap"]["wasd"], !back),
                "default_back": bool(&skills["leap"]["default_back"], back),
            },
            "parry": { "wasd": bool(&skills["parry"]["wasd"], true) },
            "roll": { "default_back": bool(&skills["roll"]["default_back"], true) },
        },
    })
}

/// One of `OPTIONS`.
pub fn option<'a>(settings: &'a Value, key: &str) -> Option<&'a Value> {
    let (skill, option) = key.split_once('.')?;
    settings["skills"].get(skill)?.get(option)
}
pub fn set_option(settings: &mut Value, key: &str, on: bool) -> Result<()> {
    let (skill, option) = key.split_once('.').filter(|_| OPTIONS.contains(&key)).context("Unknown settings field")?;
    settings["skills"][skill][option] = json!(on);
    Ok(())
}

#[cfg(feature = "mod")]
toolbox_plugin::export!("skill-direction-warrior", toolbox_plugin_skill_direction_warrior, engine::install);

#[cfg(test)]
mod tests {
    use super::*;
    use toolbox_native::settings::Settings;

    #[test]
    fn older_settings_are_kept_like_in_the_original() {
        let load = |raw: Value| {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("config.json");
            std::fs::write(&file, raw.to_string()).unwrap();
            Settings::load(&file, ID).unwrap().data()
        };
        let leap = |data: &Value| (data["skills"]["leap"]["wasd"] == true, data["skills"]["leap"]["default_back"] == true);
        assert_eq!(leap(&defaults()), (true, false));
        assert_eq!(leap(&load(json!({"version":1,"data":{"mode":"back","enabled":false}}))), (false, true));
        assert_eq!(leap(&load(json!({"version":2,"data":{"mode":"wasd"}}))), (true, false));
        assert_eq!(load(json!({"mode":"back","inputMode":"physical"}))["inputMode"], "physical");
        let mine = json!({"enabled":false,"inputMode":"physical","debug":true,
            "skills":{"leap":{"wasd":false,"default_back":false},"parry":{"wasd":false},"roll":{"default_back":false}}});
        let mut with_path = mine.clone();
        with_path["ahkPath"] = json!("C:\\AutoHotkey.exe");
        assert_eq!(load(json!({"version":3,"data":with_path})), mine);
        assert_eq!(load(json!({"version":3,"data":{"skills":{"leap":7}}})), defaults());
        let shipped: Value = serde_json::from_str(SETTINGS).unwrap();
        assert_eq!(shipped, json!({"version":3,"data":defaults()}));
    }

    #[test]
    fn only_the_known_switches_can_be_set() {
        let mut data = defaults();
        for key in OPTIONS {
            let on = option(&data, key).unwrap() == true;
            set_option(&mut data, key, !on).unwrap();
            assert_eq!(option(&data, key), Some(&json!(!on)));
        }
        assert!(set_option(&mut data, "roll.wasd", true).is_err() && option(&data, "roll.wasd").is_none());
    }
}
