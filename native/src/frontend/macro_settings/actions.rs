use super::*;
use anyhow::ensure;

const TRIGGERS: [&str; 2] = ["onPress", "onCast"];

// Keep the source slot and full action so changes to unrelated rules survive a save.
pub(super) fn rows(skill: &Value) -> Value {
    let mut rows = Vec::new();
    for trigger in TRIGGERS {
        let actions = &skill[trigger];
        let entries = match actions {
            Value::Object(_) => std::slice::from_ref(actions),
            Value::Array(list) => list.as_slice(),
            _ => continue,
        };
        for (index, action) in entries.iter().enumerate() {
            rows.push(json!({"trigger":trigger,"index":index,"action":action}));
        }
    }
    Value::Array(rows)
}

fn millis(value: &Value, name: &str, min: u32) -> Result<Value> {
    let raw = value[name].as_str().unwrap_or_default().trim();
    let n = raw
        .parse::<u32>()
        .ok()
        .filter(|n| (min..=i32::MAX as u32).contains(n))
        .with_context(|| format!("Enter {name} in whole milliseconds (minimum {min})."))?;
    Ok(json!(n))
}

pub(super) fn enable_skill(skill: &mut Value) {
    // Legacy disabled skills can have an inactive repeater flag still set.
    if skill["enabled"] != true && skill["repeaterOnly"] != true {
        skill["repeater"] = json!(false);
    }
    skill["enabled"] = json!(true);
}

/// One of two opposite conditions, with the numbers it is about.
struct Choice {
    /// What the page calls the choice and the numbers.
    mode: &'static str,
    numbers: &'static str,
    names: [&'static str; 2],
    least: u32,
    wrong: &'static str,
}
const CHOICES: [Choice; 2] = [
    Choice {
        mode: "condition",
        numbers: "abnormalityId",
        names: ["enableIfAbnormality", "disableIfAbnormality"],
        least: 1,
        wrong: "Enter a positive abnormality ID. Separate multiple IDs with commas.",
    },
    Choice {
        mode: "edge",
        numbers: "edgeValue",
        names: ["enableIfWarriorEdge", "disableIfWarriorEdge"],
        least: 0,
        wrong: "Enter how much edge, like 10. Separate several with commas.",
    },
];
fn numbers(value: &Value) -> Option<Vec<u32>> {
    let number = |value: &Value| value.as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| value.as_str()?.trim().parse().ok());
    match value {
        Value::Array(list) => list.iter().map(number).collect(),
        value => Some(vec![number(value)?]),
    }
}

/// The numbers in a field, separated by commas.
fn typed(text: &str, least: u32, wrong: &'static str) -> Result<Vec<u32>> {
    text.split(',').map(|id| id.trim().parse::<u32>().ok().filter(|n| *n >= least).context(wrong)).collect()
}
/// How the numbers are saved. A single one stays text if it was text.
fn saved(ids: &[u32], before: &Value) -> Value {
    match ids {
        [id] if before.is_string() => json!(id.to_string()),
        [id] => json!(id),
        ids => json!(ids),
    }
}

fn set_choice(action: &mut Value, edit: &Value, choice: &Choice) -> Result<()> {
    let Some(mode) = edit.get(choice.mode) else {
        return Ok(());
    };
    let name = mode.as_str().context("Invalid condition.")?;
    ensure!(
        name.is_empty() || choice.names.contains(&name),
        "Choose one condition."
    );
    let ids = if name.is_empty() {
        None
    } else {
        Some(typed(edit[choice.numbers].as_str().unwrap_or_default(), choice.least, choice.wrong)?)
    };
    // The page shows one of the two. An untouched one stays as it is, and so does the other.
    let shown = choice.names.into_iter().find(|name| !action[*name].is_null());
    if shown.unwrap_or("") == name && ids.as_ref().is_none_or(|ids| numbers(&action[name]).as_ref() == Some(ids)) {
        return Ok(());
    }
    let ids = ids.map(|ids| saved(&ids, &action[name]));
    let fields = action.as_object_mut().unwrap();
    for name in choice.names {
        fields.remove(name);
    }
    if let Some(ids) = ids {
        fields.insert(name.to_owned(), ids);
    }
    Ok(())
}
/// Skills that have to be on cooldown, or ready. An action can have both. Empty means neither.
fn set_skills(action: &mut Value, edit: &Value, name: &str) -> Result<()> {
    let Some(text) = edit.get(name).and_then(Value::as_str).map(str::trim) else {
        return Ok(());
    };
    if text.is_empty() {
        action.as_object_mut().unwrap().remove(name);
        return Ok(());
    }
    let ids = typed(text, 1, "Enter the number of the skill, like 42. Separate several with commas.")?;
    if numbers(&action[name]).as_ref() != Some(&ids) {
        action[name] = saved(&ids, &action[name]);
    }
    Ok(())
}
/// A number that is left out when its field is empty.
fn set_number(action: &mut Value, edit: &Value, name: &str, wrong: &'static str) -> Result<()> {
    let Some(text) = edit.get(name).and_then(Value::as_str).map(str::trim) else {
        return Ok(());
    };
    if text.is_empty() {
        action.as_object_mut().unwrap().remove(name);
        return Ok(());
    }
    let number = text.parse::<u32>().ok().filter(|n| (1..=i32::MAX as u32).contains(n)).context(wrong)?;
    if numbers(&action[name]) != Some(vec![number]) {
        action[name] = json!(number);
    }
    Ok(())
}

pub(super) fn edit(skill: &mut Value, edit: &Value) -> Result<()> {
    ensure!(
        skill["macroEnabled"] != false,
        "Enable this skill's macro before editing."
    );
    let current = rows(skill);
    let original = &edit["original"];
    let selected = if original.is_null() {
        ensure!(
            current == json!([]) || edit["add"] == true,
            "Macro changed. Reload before editing."
        );
        None
    } else {
        Some(
            current
                .as_array()
                .unwrap()
                .iter()
                .find(|row| *row == original)
                .context("Macro changed. Reload before editing.")?,
        )
    };
    let mut action = selected
        .map(|row| row["action"].clone())
        .unwrap_or_else(|| json!({}));
    ensure!(action.is_object(), "Unsupported action format.");
    let destination = edit["trigger"]
        .as_str()
        .filter(|s| TRIGGERS.contains(s))
        .context("Choose onPress or onCast.")?;
    let remove = edit["remove"] == true;
    if !remove {
        if destination == "onPress" {
            ensure!(
                skill["key"].as_str().is_some_and(|k| !k.is_empty()),
                "Set the skill key above for onPress."
            );
        }
        let kind = edit["action"].as_str().context("Choose an action.")?;
        ensure!(
            matches!(kind, "keyTap" | "keyRepeat"),
            "Unsupported action."
        );
        ensure!(
            edit["stopOnNextCast"].is_boolean(),
            "Choose a stop condition."
        );
        action["action"] = json!(kind);
        // An action can name a skill instead of a key. It keeps it until a key is chosen.
        if action["skill"].is_null() || !edit["key"].as_str().unwrap_or_default().trim().is_empty() {
            action["key"] = binding(&edit["key"])?;
            action.as_object_mut().unwrap().remove("skill");
        }
        // Without it, a conditional block of the warrior ends with its cast.
        if edit["stopOnNextCast"] == true || !action["stopOnNextCast"].is_null() || kind != "keyTap" {
            action["stopOnNextCast"] = edit["stopOnNextCast"].clone();
        }
        for choice in &CHOICES {
            set_choice(&mut action, edit, choice)?;
        }
        for name in ["enableIfSkillCooldown", "disableIfSkillCooldown"] {
            set_skills(&mut action, edit, name)?;
        }
        set_number(&mut action, edit, "waitForAbnormality", "Enter the ID of the buff to wait for, or leave it empty.")?;
        set_number(&mut action, edit, "cooldownCorrector", "Enter how many milliseconds the hit cuts off the cooldown, or leave it empty.")?;
        action["delay"] = millis(edit, "delay", 0)?;
        for name in ["duration", "interval"] {
            if kind == "keyRepeat" {
                action[name] = millis(edit, name, 1)?;
            } else {
                action.as_object_mut().unwrap().remove(name);
            }
        }
        let ids = edit["skillSubId"].as_str().unwrap_or_default().trim();
        if ids.is_empty() {
            action.as_object_mut().unwrap().remove("skillSubId");
        } else {
            let values = ids
                .split(',')
                .map(|part| {
                    part.trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|n| *n < 100)
                        .context("Use sub-IDs from 0 to 99, separated by commas.")
                })
                .collect::<Result<Vec<_>>>()?;
            action["skillSubId"] = json!(values);
        }
        enable_skill(skill);
    }
    if let Some(row) = selected {
        let source = row["trigger"].as_str().unwrap();
        let index = row["index"].as_u64().unwrap() as usize;
        if source == destination && !remove {
            if skill[source].is_array() {
                skill[source][index] = action;
            } else {
                skill[source] = action;
            }
            return Ok(());
        }
        if let Some(list) = skill[source].as_array_mut() {
            list.remove(index);
        } else {
            skill[source] = json!([]);
        }
    }
    if !remove {
        match &mut skill[destination] {
            Value::Null => skill[destination] = json!([action]),
            Value::Array(list) => list.push(action),
            other @ Value::Object(_) => *other = json!([other.clone(), action]),
            _ => anyhow::bail!("Unsupported trigger format."),
        }
    }
    Ok(())
}
