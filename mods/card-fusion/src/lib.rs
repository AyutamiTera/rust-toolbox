//! Card Fusion 1.6.0 by Enndy1005: fuses four spare cards at a time at a table of its own,
//! and registers fragments, on TERA Asura (protocol 376012).
use serde_json::{json, Value};

#[cfg(feature = "mod")]
mod engine;
#[cfg(feature = "mod")]
mod menu;
#[cfg(feature = "mod")]
mod messages;

pub const ID: &str = "card-fusion";
pub const VERSION: f64 = 1.0;
pub const HOTKEY: &str = "Ctrl+Alt+F6";

pub fn defaults() -> Value {
    json!({
        "hotkey": HOTKEY,
        // Off in the original. On here, so nobody loses cards they still collect.
        "collectionCheck": true,
        "blacklist": {"310027":true,"310068":true,"311027":true,"311068":true,"341034":true}
    })
}
/// Whatever is missing or can't be used counts as the usual.
pub fn migrate(mut data: Value) -> Value {
    let usual = defaults();
    if !data.is_object() {
        return usual;
    }
    if data["hotkey"].as_str().is_none_or(str::is_empty) {
        data["hotkey"] = usual["hotkey"].clone();
    }
    if !data["collectionCheck"].is_boolean() {
        data["collectionCheck"] = usual["collectionCheck"].clone();
    }
    if !data["blacklist"].is_object() {
        data["blacklist"] = usual["blacklist"].clone();
    }
    data
}

#[cfg(feature = "mod")]
toolbox_plugin::export!("card-fusion", toolbox_plugin_card_fusion, engine::install);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_are_kept_and_repaired() {
        assert_eq!(migrate(json!(null)), defaults());
        assert_eq!(migrate(json!({"hotkey":"","blacklist":[1]})), defaults());
        let own = json!({"hotkey":"Alt+F7","collectionCheck":false,"blacklist":{}});
        assert_eq!(migrate(own.clone()), own);
        let shipped: Value = serde_json::from_str(include_str!("../../../release/modules/card-fusion/config.json")).unwrap();
        assert_eq!(shipped, json!({"version":1,"data":defaults()}));
    }
}
