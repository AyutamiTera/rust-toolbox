//! Bundled hardcoded plugin's loaded-table edits, including local class fixes.
use super::metadata::Tables;
use anyhow::{Context, Result};
use serde_json::{json, Value};
fn truth(value: &Value) -> bool {
    crate::settings::truthy(value)
}
fn array(value: &mut Value) -> Result<&mut Vec<Value>> {
    value
        .as_array_mut()
        .context("Class override expected a list")
}
fn remove_chain(value: &mut Value, key: &str) {
    if truth(&value["chains"][key]) {
        if let Some(chains) = value["chains"].as_object_mut() {
            chains.remove(key);
        }
    }
}
fn append_chain(value: &mut Value, key: &str, sub: u32) -> Result<()> {
    if !truth(&value["chains"][key]) {
        value["chains"][key] = json!([]);
    }
    let list = array(&mut value["chains"][key])?;
    if !list
        .iter()
        .any(|value| value.is_number() && value.as_f64() == Some(f64::from(sub)))
    {
        list.push(json!(sub));
    }
    Ok(())
}
/// What a talent gives to all versions of a skill that it already works on.
fn set_talent(tables: &Tables, family: u32, talent: &str, name: &str, value: f64) -> Result<()> {
    for id in tables.ids().into_iter().filter(|id| id / 10000 == family) {
        if tables.info(id).is_some_and(|skill| skill["appliedEffects"]["talent"][talent][name].is_number()) {
            tables.edit(id, |skill| {
                skill["appliedEffects"]["talent"][talent][name] = json!(value);
                Ok(())
            })?;
        }
    }
    Ok(())
}
pub fn apply(tables: &Tables, job: u32, menma: bool) -> Result<()> {
    match job {
        7 if menma => tables.edit(480100, |skill| {
            skill["fixedSpeed"] = json!(false);
            Ok(())
        })?,
        0 => tables.edit(200200, |skill| {
            let delay = skill["targeting"]
                .get(0)
                .cloned()
                .context("Warrior override has no targeting time")?;
            if !truth(&skill["abnormalityConsume"]["stage"]) {
                skill["abnormalityConsume"]["stage"] = json!([]);
            }
            let stages = array(&mut skill["abnormalityConsume"]["stage"])?;
            stages.retain(|stage| stage["id"] != 103120);
            stages.push(json!({"id":103120,"delay":delay,"fixed":false}));
            let apply = array(&mut skill["abnormalityApply"])?;
            apply.retain(|effect| effect["id"] != 103104);
            apply.push(json!({"id":103104,"delay":delay,"fixed":false}));
            Ok(())
        })?,
        4 => {
            if menma {
                for id in [61000, 41212, 41211, 41210] {
                    tables.edit(id, |skill| {
                        let redirects = array(&mut skill["abnormalityRedirect"])?;
                        if !redirects.is_empty() {
                            redirects.remove(0);
                        }
                        Ok(())
                    })?;
                }
            }
            for id in [360100, 360200, 360300, 360400] {
                if tables
                    .info(id)
                    .is_some_and(|skill| skill["abnormalityConsume"]["stage"].is_array())
                {
                    tables.edit(id, |skill| {
                        array(&mut skill["abnormalityConsume"]["stage"])?
                            .retain(|effect| effect["id"] != 502050);
                        Ok(())
                    })?;
                }
            }
            for id in tables.ids().into_iter().filter(|id| id / 10000 == 4) {
                tables.edit(id, |skill| {
                    if truth(&skill["abnormalityConsume"]["stage"]) {
                        array(&mut skill["abnormalityConsume"]["stage"])?.retain(|effect| {
                            ![502020, 502030, 502040, 502050]
                                .into_iter()
                                .any(|id| effect["id"] == id)
                        });
                    }
                    Ok(())
                })?;
            }
        }
        8 => {
            for id in tables
                .ids()
                .into_iter()
                .filter(|id| [1, 3, 4, 9].contains(&(id / 10000)))
            {
                tables.edit(id, |skill| {
                    skill["holdIfNotMoving"] = json!(true);
                    Ok(())
                })?;
            }
        }
        2 => {
            // Do NOT inject a 990ms noTimer consume of 301604 onto Savage Strike:
            // abnormality 301604 (Backstabbing Savage Strike) lasts 5000ms on Patch 100
            // and is already tracked and refreshed accurately by abnormality.rs. An
            // uncancellable 990ms consume timer from hit 1 stripped 301604 locally mid-OHS-chain.
            if tables.info(121101).is_some() {
                tables.edit(121101, |skill| append_chain(skill, "27", 42))?;
            }
            if tables.info(270130).is_some() {
                tables.edit(270130, |skill| {
                    for key in ["8", "23", "24", "25"] {
                        append_chain(skill, key, 30)?;
                    }
                    Ok(())
                })?;
            }
            for id in tables.ids().into_iter().filter(|id| id / 10000 == 8) {
                match id % 100 {
                    0 => {
                        let fast_id = id + 30;
                        if tables.info(fast_id).is_some() {
                            let level = (id / 100) % 100;
                            tables.edit(id, |skill| {
                                if !truth(&skill["abnormalityRedirect"]) {
                                    skill["abnormalityRedirect"] = json!([]);
                                }
                                let redirects = array(&mut skill["abnormalityRedirect"])?;
                                if !redirects
                                    .iter()
                                    .any(|entry| entry["id"].as_u64() == Some(301604))
                                {
                                    redirects.push(json!({"id": 301604, "skill": fast_id}));
                                }
                                if !skill["connectSkills"].is_object() {
                                    skill["connectSkills"] = json!({});
                                }
                                skill["connectSkills"]["8-30"] = json!(level);
                                Ok(())
                            })?;
                        }
                    }
                    30 => {
                        tables.edit(id, |skill| {
                            if !truth(&skill["abnormalityRedirectToMe"]) {
                                skill["abnormalityRedirectToMe"] = json!([]);
                            }
                            let to_me = array(&mut skill["abnormalityRedirectToMe"])?;
                            if !to_me.iter().any(|entry| entry.as_u64() == Some(301604)) {
                                to_me.push(json!(301604));
                            }
                            if skill.get("fixedSpeed") == Some(&json!(true)) {
                                if let Some(obj) = skill.as_object_mut() {
                                    obj.remove("fixedSpeed");
                                }
                            }
                            Ok(())
                        })?;
                    }
                    _ => {}
                }
            }
        }
        12 => {
            for id in tables.ids() {
                match id / 10000 {
                    11 if [0, 30].contains(&(id % 100)) => tables.edit(id, |skill| {
                        if !truth(&skill["abnormalityApply"]) {
                            skill["abnormalityApply"] = json!([]);
                        }
                        array(&mut skill["abnormalityApply"])?
                            .push(json!({"id":10155052,"delay":430,"fixed":false,"duration":5000}));
                        Ok(())
                    })?,
                    10 | 12 => tables.edit(id, |skill| {
                        remove_chain(skill, &(id / 10000).to_string());
                        Ok(())
                    })?,
                    _ => {}
                }
            }
        }
        1 => {
            for id in tables.ids() {
                match id / 10000 {
                    2 => tables.edit(id, |skill| {
                        remove_chain(skill, "10");
                        Ok(())
                    })?,
                    13 => tables.edit(id, |skill| {
                        remove_chain(skill, "28");
                        Ok(())
                    })?,
                    _ => {}
                }
            }
        }
        5 => {
            for id in tables
                .ids()
                .into_iter()
                .filter(|id| [9, 10, 11, 15, 23, 25].contains(&(id / 10000)))
            {
                tables.edit(id, |skill| {
                    if !truth(&skill["abnormalityConsume"]) {
                        skill["abnormalityConsume"] = json!({});
                    }
                    if !truth(&skill["abnormalityConsume"]["end"]) {
                        skill["abnormalityConsume"]["end"] = json!([]);
                    }
                    let effects = array(&mut skill["abnormalityConsume"]["end"])?;
                    for id in 88614201..=88614215 {
                        effects.push(json!({"id":id,"delay":0,"fixed":true}));
                    }
                    Ok(())
                })?;
            }
            // Level 15 talents, as their tooltips say: Velocity (Rain of Arrows) and Combo Drive (Radiant Arrow).
            set_talent(tables, 5, "860540-15", "passiveSpeed", 0.25)?;
            set_talent(tables, 3, "860310-15", "chargeSpeed", 0.35)?;
        }
        3 => {
            for id in tables
                .ids()
                .into_iter()
                .filter(|id| id / 10000 == 24 && id % 100 == 0)
            {
                tables.edit(id, |skill| {
                    remove_chain(skill, "15");
                    Ok(())
                })?;
            }
            // The level 15 charge talent, as fast as the server charged in the recorded fights.
            set_talent(tables, 3, "840330-15", "chargeSpeed", 0.3)?;
        }
        // Chained Piledriver XI ignores attack speed, unlike the ranks before it.
        10 if tables.info(81130).is_some() => tables.edit(81130, |skill| {
            skill["fixedSpeed"] = json!(true);
            Ok(())
        })?,
        11 => {
            for id in tables.ids() {
                match id / 10000 {
                    8 => tables.edit(id, |skill| {
                        append_chain(skill, "1", 30)?;
                        append_chain(skill, "1", 70)
                    })?,
                    12 => tables.edit(id, |skill| {
                        append_chain(skill, "8", 30)?;
                        append_chain(skill, "8", 52)?;
                        append_chain(skill, "9", 31)
                    })?,
                    13 => tables.edit(id, |skill| append_chain(skill, "9", 31))?,
                    22 => tables.edit(id, |skill| {
                        remove_chain(skill, "22");
                        Ok(())
                    })?,
                    _ => {}
                }
            }
        }
        _ => {}
    }
    Ok(())
}
