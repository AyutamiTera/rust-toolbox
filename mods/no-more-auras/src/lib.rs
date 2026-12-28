//! No More Auras 3.5.0: hides the glow of the Warrior's defensive stance, Hymn of Courage and War
//! Drums on this PC. The buffs and their packets stay as they are.
use serde_json::{json, Value};

#[cfg(feature = "mod")]
mod engine;
#[cfg(feature = "mod")]
mod lookup;
#[cfg(feature = "mod")]
mod recorder;
#[cfg(feature = "mod")]
mod visual;

pub const ID: &str = "no-more-auras";
pub const VERSION: f64 = 2.0;
/// (saved value, what it means)
pub const MODES: [(&str, &str); 4] =
    [("all", "hidden on everyone"), ("self", "hidden only on you"), ("others", "hidden only on others"), ("off", "nothing is hidden")];

pub fn defaults() -> Value {
    json!({"mode":"all","stance":"on"})
}
/// Files of every version. What the mod doesn't know counts as the usual.
pub fn migrate(mut data: Value) -> Value {
    if !data.is_object() {
        data = json!({});
    }
    if !MODES.iter().any(|(mode, _)| data["mode"] == *mode) {
        data["mode"] = json!("all");
    }
    if data["stance"] != "off" {
        data["stance"] = json!("on");
    }
    data
}

#[cfg(feature = "mod")]
toolbox_plugin::export!("no-more-auras", toolbox_plugin_no_more_auras, engine::install);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_are_kept_and_repaired() {
        let load = |raw: Value| {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("config.json");
            std::fs::write(&file, raw.to_string()).unwrap();
            toolbox_native::settings::Settings::load(&file, ID).unwrap().data()
        };
        assert_eq!(load(json!({"version":1,"data":{"mode":"others"}})), json!({"mode":"others","stance":"on"}));
        assert_eq!(load(json!({"version":2,"data":{"mode":"self","stance":"off"}})), json!({"mode":"self","stance":"off"}));
        assert_eq!(load(json!({"version":2,"data":{"mode":"some","stance":"full"}})), defaults());
        let shipped: Value = serde_json::from_str(include_str!("../../../release/modules/no-more-auras/config.json")).unwrap();
        assert_eq!(shipped, json!({"version":2,"data":defaults()}));
    }
}
