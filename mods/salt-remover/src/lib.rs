//! Salt Remover: hides messages about other people's luck, failed skills and the like.
use anyhow::Result;
use serde_json::Value;
use std::{path::Path, sync::Arc};
use toolbox_plugin::{
    chat::Chat,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    Dispatch, FieldValue, HookFilter, HookOptions, RawHookOutcome,
};

const ID: &str = "salt-remover";
/// After every other mod, and also for messages that mods sent.
const LAST: HookOptions = HookOptions {
    order: 999_999_999.0,
    filter: HookFilter { fake: None, incoming: None, modified: None, silenced: Some(false) },
    once: false,
};

fn install(
    _root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    chat: Arc<Chat>,
    _clock: Millis,
    services: &Services,
) -> Result<Port> {
    let prefix = services.label(ID, "Salt Remover");
    let settings = services.settings.get(ID)?;

    let gate = settings.clone();
    runtime.hook_lazy_readonly(owner, dispatch, "S_SYSTEM_MESSAGE", 1, LAST, move |dispatch, view, _, _| {
        if !gate.enabled("enabled") {
            return None;
        }
        let msg_owned;
        let message = if let Some(msg) = view.flat_header().and_then(|h| h.string("message")) {
            msg_owned = msg;
            msg_owned.as_str()
        } else {
            match view.parsed(dispatch).ok().and_then(|e| e.get("message")) {
                Some(FieldValue::String(s)) => s.as_str(),
                _ => return None,
            }
        };
        if dispatch.parse_system_message(message).is_ok_and(|message| MESSAGES.contains(&message.id.as_str())) {
            Some(false)
        } else {
            None
        }
    })?;
    let gate = settings.clone();
    runtime.hook_raw(owner, dispatch, "S_ABNORMALITY_FAIL", LAST, move |_, _, _, _, _, _| {
        if gate.enabled("enabled") { RawHookOutcome::Silenced } else { RawHookOutcome::Pass }
    })?;
    let gate = settings.clone();
    runtime.hook_lazy_readonly(owner, dispatch, "S_CREST_MESSAGE", 2, LAST, move |dispatch, view, _, _| {
        if !gate.enabled("enabled") {
            return None;
        }
        let kind = view
            .flat_header()
            .and_then(|h| h.u64("type"))
            .or_else(|| view.parsed(dispatch).ok().and_then(|e| e.get("type").and_then(FieldValue::as_u64)));
        if kind == Some(6) { Some(false) } else { None }
    })?;
    let switch = settings.clone();
    runtime.register_command(owner, &["salt"], move |_, dispatch, args| {
        if args.is_empty() {
            let on = switch.toggle("enabled", true)?;
            chat.message(dispatch, Some(&prefix), if on { "Salt remover enabled" } else { "Salt remover disabled" })?;
        }
        Ok(Value::Null)
    })?;
    Ok(Port { settings: Some(settings), ..Port::new(owner) })
}
toolbox_plugin::export!("salt-remover", toolbox_plugin_salt_remover, install);

const MESSAGES: &[&str] = &[
    "SMT_GACHA_REWARD",
    "SMT_MAX_ENCHANT_SUCCEED",
    "SMT_PREMIUMCOMPOSE_REWARD",
    "SMT_SKILL_FAIL_CATEGORY",
    "SMT_ITEM_USED",
    "SMT_ITEM_DELETED",
    "SMT_CONVERT_EVENT_SEED_SUCCESS",
    "SMT_CONVERT_EVENT_SEED_FAIL",
    "SMT_ENCHANT_FAILED",
    "SMT_BATTLE_PARTY_DIE",
    "SMT_BATTLE_PARTY_RESURRECT",
    "SMT_CANNOT_TAKE_EQUIPMENT_EXP",
    "SMT_BAN_PARTY_PARTYPLAYER_BF_FAIL",
    "SMT_HUNTINGZONE_EVENT_ANNOUNCE",
    "SMT_GOLDENBELL_MESSAGE",
    "SMT_FISHING_REWARD",
    "SMT_GQUEST_NORMAL_ACCEPT",
    "SMT_GQUEST_NORMAL_COMPLETE",
    "SMT_GQUEST_NORMAL_FAIL_OVERTIME",
    "SMT_GQUEST_NORMAL_END_NOTICE",
    "SMT_GQUEST_NORMAL_CARRYOUT",
    "SMT_GQUEST_OCCUPY_ACCEPT",
    "SMT_GQUEST_OCCUPY_COMPLETE",
    "SMT_GQUEST_OCCUPY_FAIL_OVERTIME",
    "SMT_GQUEST_NORMAL_CANCEL",
    "SMT_GQUEST_FAIL_ACCEPT",
];
