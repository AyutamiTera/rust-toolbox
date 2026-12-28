//! Tera Swear Words: chat shows what people wrote, without the word filter.
use anyhow::Result;
use std::{path::Path, sync::Arc};
use toolbox_plugin::{
    chat::Chat,
    ports::{Millis, Port, Services},
    runtime::{Owner, Runtime},
    CowHookOutcome, Dispatch, FieldValue, HookOptions,
};

fn install(
    _root: &Path,
    runtime: &mut Runtime,
    owner: &Owner,
    dispatch: &mut Dispatch,
    _chat: Arc<Chat>,
    _clock: Millis,
    _services: &Services,
) -> Result<Port> {
    let options = HookOptions { order: 100.0, ..Default::default() };
    for (name, version) in [("S_CHAT", 3), ("S_WHISPER", 3), ("S_PRIVATE_CHAT", 1), ("C_CHAT", 1), ("C_WHISPER", 1)] {
        runtime.hook_lazy_cow(owner, dispatch, name, version, options, |dispatch, view, _, _| {
            if let Some(msg) = view.flat_header().and_then(|h| h.string("message")) {
                if !msg.contains("<FONT>") {
                    return CowHookOutcome::Pass;
                }
            }
            let Ok(event) = view.parsed(dispatch) else {
                return CowHookOutcome::Pass;
            };
            let Some(FieldValue::String(message)) = event.get("message") else {
                return CowHookOutcome::Pass;
            };
            if !message.contains("<FONT>") {
                return CowHookOutcome::Pass;
            }
            let cleaned = unfilter(message);
            if cleaned == *message {
                return CowHookOutcome::Pass;
            }
            let mut owned = event.clone();
            owned.insert("message".into(), FieldValue::String(cleaned));
            CowHookOutcome::Modified(owned)
        })?;
    }
    Ok(Port::new(owner))
}
toolbox_plugin::export!("tera-swear-words", toolbox_plugin_tera_swear_words, install);

/// Takes words out of `<FONT>…</FONT>`: an empty one in front of them stops the filter.
pub fn unfilter(message: &str) -> String {
    let mut output = String::new();
    let mut remaining = message;
    while let Some(start) = remaining.find("<FONT>") {
        output.push_str(&remaining[..start]);
        let tail = &remaining[start + 6..];
        let Some(end) = tail.find("</FONT>") else {
            output.push_str(&remaining[start..]);
            return output;
        };
        let content = &tail[..end];
        if content
            .chars()
            .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
        {
            output.push_str("<FONT>");
            remaining = tail;
            continue;
        }
        output.push_str("<FONT></FONT>");
        output.push_str(content);
        remaining = &tail[end + 7..];
    }
    output.push_str(remaining);
    output
}
