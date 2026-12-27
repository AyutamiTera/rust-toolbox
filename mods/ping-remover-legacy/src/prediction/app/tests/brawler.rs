//! Brawler prediction regressions against the real Brawler skill table:
//! Flying Kick cooldown/redirect double-cast, missing abnormality 690135 on
//! Growing Fury, and external S_ABNORMALITY_REFRESH -> END+BEGIN rewrites.
use super::lifecycle::take;
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;
use toolbox_core::{FieldValue, HookFilter, HookOptions};

fn brawler_rig() -> Option<(Rig, Arc<Graph>)> {
    let policies = Arc::new(ClassPolicies::default());
    let mut r = Rig::with_policies(10, Some(policies.contracts(false)))?;
    *r.records.lock().unwrap() = json!({
        "abnormality": {
            "10153006": {"id": 10153006, "time": 3100, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153041": {"id": 10153041, "time": 15000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153042": {"id": 10153042, "time": 15000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153090": {"id": 10153090, "time": 4000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153561": {"id": 10153561, "time": 15000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153562": {"id": 10153562, "time": 15000, "bySkillCategory": [], "AbnormalityEffect": []},
            "31100": {"id": 31100, "time": 20000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153190": {"id": 10153190, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153191": {"id": 10153191, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153192": {"id": 10153192, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153193": {"id": 10153193, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153194": {"id": 10153194, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153195": {"id": 10153195, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153210": {"id": 10153210, "time": 6000, "bySkillCategory": [], "AbnormalityEffect": []},
            "10153211": {
                "id": 10153211,
                "time": 6000,
                "bySkillCategory": [],
                "AbnormalityEffect": [{"type": 24, "method": 3, "value": 1.08}]
            }
        }
    });
    let g = graph(&mut r, policies);
    r.native_ping.set_values(128., 10.);
    let root = crate::test_env::reference_path("mods/ping-remover-legacy")?;
    let mut table = crate::prediction::skills::table::parse(
        &std::fs::read(root.join("skills/female/human/Brawler.json")).unwrap(),
    )
    .unwrap();
    for data in table.as_object_mut().unwrap().values_mut() {
        data["noNeedWeapon"] = json!(true);
    }
    let config: Value =
        serde_json::from_slice(&std::fs::read(root.join("skills.json")).unwrap()).unwrap();
    r.host
        .kernel
        .tables
        .replace(table, config["brawler"].clone())
        .unwrap();
    r.host
        .runtime
        .clone()
        .emit(&mut r.dispatch, "prediction.skills.loaded", &Value::Null);
    r.packet(
        "S_SKILL_LIST",
        json!({"skills": [
            {"id": 10100, "active": true},
            {"id": 10130, "active": true},
            {"id": 50800, "active": true},
            {"id": 50900, "active": true},
            {"id": 180141, "active": true},
            {"id": 180143, "active": true},
            {"id": 220100, "active": true},
            {"id": 220130, "active": true},
            {"id": 240100, "active": true},
            {"id": 240102, "active": true},
            {"id": 240130, "active": true},
            {"id": 260100, "active": true},
            {"id": 260101, "active": true},
            {"id": 260102, "active": true},
            {"id": 260103, "active": true},
            {"id": 260104, "active": true},
            {"id": 260105, "active": true},
            {"id": 260106, "active": true},
            {"id": 260107, "active": true}
        ]}),
        false,
    );
    r.packet(
        "S_USER_STATUS",
        json!({"gameId": 111, "status": 1}),
        false,
    );
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 95, "attackSpeedBonus": 82}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    Some((r, g))
}

fn tick(r: &mut Rig, until: u64) {
    let from = r.host.now() - 1700000001000;
    for t in (from + 1)..=until {
        r.advance(t);
    }
}

fn cast(r: &mut Rig, skill: u32) {
    r.packet(
        "C_START_SKILL",
        json!({
            "skill": skill,
            "loc": {"x": 100., "y": 100., "z": 0.},
            "dest": {"x": 0., "y": 0., "z": 0.},
            "w": 0.,
            "moving": false,
            "continue": false
        }),
        false,
    );
}

#[test]
fn flying_kick_keeps_predicted_cooldown_after_decrease_and_never_double_casts_under_rhythmic_blows() {
    let Some((mut r, g)) = brawler_rig() else { return };

    // 1. Activate Rhythmic Blows finisher buff (10153195, 6s).
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 10153195, "duration": 6000, "stacks": 1}),
        false,
    );
    // Idle 220100 must redirect to 220130 via 10153195 (delay = jitter + 2 = 12ms on fresh idle).
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 220100);
    tick(&mut r, 15);
    let initial = take(&mut r);
    assert!(
        initial
            .iter()
            .any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 220130),
        "10153195 must still redirect idle 220100 -> 220130: {initial:?}"
    );
    // Server confirms 220130 stage (started locally at t=12ms).
    tick(&mut r, 140);
    r.packet(
        "S_ACTION_STAGE",
        json!({"gameId": 111, "id": 100, "skill": 220130, "stage": 0, "speed": 1.77, "projectileSpeed": 1.77, "effectScale": 1., "loc": {"x": 100., "y": 100., "z": 0.}, "w": 0.}),
        false,
    );
    // Even if a second 220100 press arrives during 220130's cancel window
    // (age = 176ms at t=188ms > 300/1.77 = 169.5ms, < 500ms) while 10153195 is active,
    // PR must NOT emit code 666 / cancel 220130 / start unchained 220100.
    tick(&mut r, 188);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 220100);
    tick(&mut r, 210);
    let repress = take(&mut r);
    assert!(
        !repress
            .iter()
            .any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 220100),
        "220100 must not double-cast during running 220130 under 10153195: {repress:?}"
    );
    assert!(
        !repress
            .iter()
            .any(|(n, e)| n == "S_ACTION_END" && id(&e["skill"]) == 220130),
        "220130 must not be cancelled locally on second 220100 press: {repress:?}"
    );
    assert!(
        repress
            .iter()
            .any(|(n, e)| n == "S_CANNOT_START_SKILL" && id(&e["skill"]) == 220100),
        "Second 220100 press during 220130 should be rejected: {repress:?}"
    );

    // Server sends real cooldown (5677ms) so PR learns 220130's cooldown.
    tick(&mut r, 244);
    r.packet(
        "S_START_COOLTIME_SKILL",
        json!({"skill": 220130, "cooldown": 5677}),
        false,
    );
    tick(&mut r, 900);
    r.packet(
        "S_ACTION_END",
        json!({"gameId": 111, "id": 100, "skill": 220130, "type": 0, "loc": {"x": 100., "y": 100., "z": 0.}, "w": 0.}),
        false,
    );

    // 2. Pre-cast S_DECREASE_COOLTIME_SKILL (77ms before cast, < 128ms ping)
    //    must NOT suppress 220130's predicted S_START_COOLTIME_SKILL!
    tick(&mut r, 2000);
    r.packet(
        "S_DECREASE_COOLTIME_SKILL",
        json!({"skill": 220130, "cooldown": 0}),
        false,
    );
    tick(&mut r, 2077);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 220100);
    // Advance past 200 / 1.77 ≈ 113ms cooldown delay (still before server +232ms).
    tick(&mut r, 2195);
    let after_delay = take(&mut r);
    assert!(
        after_delay
            .iter()
            .any(|(n, e)| n == "S_START_COOLTIME_SKILL" && id(&e["skill"]) == 220130),
        "Pre-cast S_DECREASE_COOLTIME_SKILL must not suppress predicted 220130 cooldown: {after_delay:?}"
    );
    assert!(r.host.kernel.core.is_on_cooldown(220130, None).unwrap());

    // 3. Real post-cast S_START_COOLTIME_SKILL arriving before cooldown delay
    //    (e.g. 260106 delay 834/1.77 ≈ 471ms, server answers at +150ms) still
    //    suppresses the fake cooldown timer cleanly.
    tick(&mut r, 3500);
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 10153194, "duration": 6000, "stacks": 1}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 260100);
    let rb = take(&mut r);
    assert!(
        rb.iter()
            .any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 260106),
        "10153194 should cast 260106: {rb:?}"
    );
    tick(&mut r, 3650);
    r.packet(
        "S_START_COOLTIME_SKILL",
        json!({"skill": 260106, "cooldown": 113550}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    tick(&mut r, 4200);
    let post_260106 = take(&mut r);
    assert!(
        !post_260106
            .iter()
            .any(|(n, e)| n == "S_START_COOLTIME_SKILL" && id(&e["skill"]) == 260106),
        "Real post-cast S_START_COOLTIME_SKILL must still suppress fake cooldown: {post_260106:?}"
    );

    assert!(r.native_runtime.errors().is_empty(), "{:?}", r.native_runtime.errors());
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn growing_fury_missing_abnormality_690135_does_not_error_or_send_stray_end() {
    let Some((mut r, g)) = brawler_rig() else { return };

    // Real Brawler.json 180143 applies 10153006 (delay 0), 690135 (delay 791, absent from
    // records), and 10153561 (delay 791, present).
    cast(&mut r, 180143);
    tick(&mut r, 1600);
    let out = take(&mut r);

    assert!(
        out.iter()
            .any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 180143),
        "180143 should animate locally"
    );
    assert!(
        out.iter()
            .any(|(n, e)| n == "S_ABNORMALITY_BEGIN" && id(&e["id"]) == 10153006),
        "Known delay=0 abnormality 10153006 should still be predicted: {out:?}"
    );
    assert!(
        out.iter()
            .any(|(n, e)| n == "S_ABNORMALITY_BEGIN" && id(&e["id"]) == 10153561),
        "Known delayed abnormality 10153561 should still be predicted: {out:?}"
    );
    assert!(
        !out.iter()
            .any(|(n, e)| n.starts_with("S_ABNORMALITY_") && id(&e["id"]) == 690135),
        "Missing abnormality 690135 must not emit S_ABNORMALITY_BEGIN or stray S_ABNORMALITY_END: {out:?}"
    );
    assert!(
        r.native_runtime.errors().is_empty(),
        "Missing abnormality 690135 must not record timer callback errors: {:?}",
        r.native_runtime.errors()
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn external_refresh_end_begin_rewrite_does_not_corrupt_attack_speed() {
    let Some((mut r, g)) = brawler_rig() else { return };

    // Install a hook mirroring mods/no-more-delayed-buffs (order 99999999,
    // rewriting any S_ABNORMALITY_REFRESH with stacks >= 2 into fake END+BEGIN).
    let ext_owner = r.host.owner.clone();
    r.host
        .runtime
        .clone()
        .hook_lazy_readonly(
            &ext_owner,
            &mut r.dispatch,
            "S_ABNORMALITY_REFRESH",
            2,
            HookOptions {
                order: 99999999.0,
                filter: HookFilter {
                    fake: None,
                    ..Default::default()
                },
                once: false,
            },
            move |dispatch, view, _, _| {
                let Ok(event) = view.parsed(dispatch) else {
                    return None;
                };
                let stacks = event
                    .get("stacks")
                    .and_then(FieldValue::as_u64)
                    .unwrap_or(0);
                if stacks < 2 {
                    return None;
                }
                let target = event.get("target").unwrap().clone();
                let id = event.get("id").unwrap().clone();
                let duration = event.get("duration").unwrap().clone();
                let stacks_val = event.get("stacks").unwrap().clone();
                let _ = dispatch.write_message(
                    false,
                    "S_ABNORMALITY_END",
                    Some(1),
                    &BTreeMap::from([("target".into(), target.clone()), ("id".into(), id.clone())]),
                );
                let _ = dispatch.write_message(
                    false,
                    "S_ABNORMALITY_BEGIN",
                    Some(4),
                    &BTreeMap::from([
                        ("target".into(), target.clone()),
                        ("source".into(), target),
                        ("id".into(), id),
                        ("duration".into(), duration),
                        ("stacks".into(), stacks_val),
                    ]),
                );
                Some(false)
            },
        )
        .unwrap();

    let bonus = |r: &Rig| {
        r.host.kernel.library.player_shared()["attackSpeedBonus"]
            .as_f64()
            .unwrap()
    };

    // Start at 3 stacks of 10153211, attackSpeedBonus = 97.
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 10153211, "duration": 6000, "stacks": 3}),
        false,
    );
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 95, "attackSpeedBonus": 97}),
        false,
    );
    assert_eq!(bonus(&r), 97.);

    // Cast 260105 locally: PR emits fake S_ABNORMALITY_REFRESH (stacks: 3), which
    // no-more-delayed-buffs turns into fake END + fake BEGIN.
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 260105);
    tick(&mut r, 15);
    let cast_out = take(&mut r);
    assert!(
        cast_out
            .iter()
            .any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 260105),
        "260105 should animate locally: {cast_out:?}"
    );
    assert!(
        !cast_out.iter().any(|(n, _)| n == "S_PLAYER_STAT_UPDATE"),
        "External END+BEGIN rewrite on fake refresh must not emit S_PLAYER_STAT_UPDATE: {cast_out:?}"
    );
    assert_eq!(bonus(&r), 97.);

    // Server confirms stack 4 refresh + attackSpeedBonus = 105 (+8).
    tick(&mut r, 149);
    r.packet(
        "S_ABNORMALITY_REFRESH",
        json!({"target": 111, "source": 111, "id": 10153211, "duration": 6000, "stacks": 4}),
        false,
    );
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 95, "attackSpeedBonus": 105}),
        false,
    );
    assert_eq!(
        bonus(&r),
        105.,
        "Server attackSpeedBonus=105 must not be stolen back down to 97 by external END+BEGIN"
    );

    // Advance across the old 228ms rollback window: bonus must remain 105 with zero spikes.
    for t in [200, 350, 377, 378, 380, 450, 600] {
        tick(&mut r, t);
        assert_eq!(
            bonus(&r),
            105.,
            "attackSpeedBonus must stay 105 with no rollback spike at t={t}ms"
        );
    }

    // Genuine PR-predicted early expiry (at 149 + 6000 - 128 - 10 = 6011ms) still drops
    // the predicted ASpd bonus cleanly.
    tick(&mut r, 6012);
    assert!(
        bonus(&r) < 105.,
        "Genuine PR-predicted 10153211 expiry must still adjust attackSpeedBonus, got {}",
        bonus(&r)
    );

    assert!(r.native_runtime.errors().is_empty(), "{:?}", r.native_runtime.errors());
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn rhythmic_blows_hold_waits_for_rear_cancel_and_weaving_keeps_combo() {
    let Some((mut r, g)) = brawler_rig() else { return };
    r.native_ping.set_values(60., 0.);
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 100, "attackSpeedBonus": 30}),
        false,
    );
    r.dispatch.emitted_packets.clear();

    // 1. Hold/spam 260100 every 15ms with a 60ms simulated server confirming each cast's
    //    stage and marker abnormality: blows must play in exact order and each intermediate
    //    blow (260102..=260105) must wait for its rearStartTime (~660/1.3 ≈ 508ms minus wiggle),
    //    not burn straight to finisher 260106 in < 100ms.
    let mut started: Vec<(u64, u32)> = Vec::new();
    let mut pending_server: Vec<(u64, String, Value)> = Vec::new();
    let mut server_id = 100u32;
    let marker_for = |skill: u32| -> (Option<u32>, Option<u32>) {
        match skill {
            260100 => (None, Some(10153190)),
            260102 => (Some(10153190), Some(10153191)),
            260103 => (Some(10153191), Some(10153192)),
            260104 => (Some(10153192), Some(10153193)),
            260105 => (Some(10153193), Some(10153194)),
            260106 => (Some(10153194), Some(10153195)),
            _ => (None, None),
        }
    };
    for step in 0..=160u64 {
        let t = step * 15;
        if t > 0 {
            tick(&mut r, t);
        }
        // Deliver due simulated-server packets at t.
        let mut remaining = Vec::new();
        for item in pending_server.drain(..) {
            if item.0 <= t {
                r.packet(&item.1, item.2, false);
            } else {
                remaining.push(item);
            }
        }
        pending_server = remaining;

        cast(&mut r, 260100);
        for (name, ev) in take(&mut r) {
            if name == "S_ACTION_STAGE" && id(&ev["skill"]) / 10000 == 26 {
                let s = id(&ev["skill"]);
                started.push((t, s));
                server_id += 1;
                pending_server.push((
                    t + 60,
                    "S_ACTION_STAGE".into(),
                    json!({
                        "gameId": 111,
                        "id": server_id,
                        "skill": s,
                        "stage": 0,
                        "speed": ev["speed"],
                        "projectileSpeed": ev["projectileSpeed"],
                        "effectScale": 1.0,
                        "loc": ev["loc"],
                        "w": ev["w"]
                    }),
                ));
                let (consume, apply) = marker_for(s);
                if let Some(old_abn) = consume {
                    pending_server.push((
                        t + 60,
                        "S_ABNORMALITY_END".into(),
                        json!({"target": 111, "id": old_abn}),
                    ));
                }
                if let Some(new_abn) = apply {
                    pending_server.push((
                        t + 60,
                        "S_ABNORMALITY_BEGIN".into(),
                        json!({"target": 111, "source": 111, "id": new_abn, "duration": 6000, "stacks": 1}),
                    ));
                }
                if s == 260106 {
                    for cd_skill in [260100, 260102, 260103, 260104, 260105, 260106, 260107] {
                        pending_server.push((
                            t + 60,
                            "S_START_COOLTIME_SKILL".into(),
                            json!({"skill": cd_skill, "cooldown": 113550}),
                        ));
                    }
                }
            }
        }
        if started.iter().any(|&(_, s)| s == 260106) {
            break;
        }
    }
    let order: Vec<u32> = started.iter().map(|&(_, s)| s).collect();
    assert_eq!(
        order,
        vec![260100, 260102, 260103, 260104, 260105, 260106],
        "All Rhythmic Blows stages must play in order when held: {started:?}"
    );
    let t_260102 = started.iter().find(|&&(_, s)| s == 260102).unwrap().0;
    let t_260106 = started.iter().find(|&&(_, s)| s == 260106).unwrap().0;
    assert!(
        t_260102 <= 60,
        "Opener 260100 (rearStartTime=0) must still cancel immediately into 260102: {started:?}"
    );
    assert!(
        t_260106 >= 1400,
        "Finisher 260106 must wait for each intermediate blow's rear-cancel window (started at {t_260106}ms): {started:?}"
    );

    // 2. Weaving Punch (10100) between blows still continues at the next blow (260103).
    let Some((mut r2, g2)) = brawler_rig() else { return };
    r2.native_ping.set_values(60., 0.);
    r2.dispatch.emitted_packets.clear();
    cast(&mut r2, 260100);
    tick(&mut r2, 20);
    cast(&mut r2, 260100);
    tick(&mut r2, 40);
    let seq1: Vec<u32> = take(&mut r2)
        .into_iter()
        .filter(|(n, _)| n == "S_ACTION_STAGE")
        .map(|(_, e)| id(&e["skill"]))
        .collect();
    assert!(seq1.contains(&260102), "Expected 260102: {seq1:?}");
    // Server confirms 10153191 from 260102 so it isn't rolled back before weaving.
    tick(&mut r2, 100);
    r2.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 10153191, "duration": 6000, "stacks": 1}),
        false,
    );
    // Wait for 260102 to finish, weave Punch (10100), then press 260100 -> must cast 260103.
    tick(&mut r2, 800);
    r2.dispatch.emitted_packets.clear();
    cast(&mut r2, 10100);
    tick(&mut r2, 850);
    r2.dispatch.emitted_packets.clear();
    cast(&mut r2, 260100);
    tick(&mut r2, 880);
    let after_weave: Vec<u32> = take(&mut r2)
        .into_iter()
        .filter(|(n, _)| n == "S_ACTION_STAGE")
        .map(|(_, e)| id(&e["skill"]))
        .collect();
    assert!(
        after_weave.contains(&260103),
        "Weaving Punch after 260102 must continue at 260103: {after_weave:?}"
    );

    // 3. Even if 260107 runs locally with 10153195 active, spamming 260100 must not self-cancel 260107.
    let Some((mut r3, g3)) = brawler_rig() else { return };
    r3.native_ping.set_values(60., 0.);
    r3.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 10153195, "duration": 6000, "stacks": 1}),
        false,
    );
    r3.dispatch.emitted_packets.clear();
    cast(&mut r3, 260100);
    tick(&mut r3, 20);
    let enter_07 = take(&mut r3);
    assert!(
        enter_07.iter().any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 260107),
        "Expected 260107 from 10153195: {enter_07:?}"
    );
    cast(&mut r3, 260100);
    tick(&mut r3, 40);
    let spam_07 = take(&mut r3);
    assert!(
        !spam_07.iter().any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 260107),
        "260107 must not self-cancel on repeated 260100 press: {spam_07:?}"
    );
    assert!(r.native_runtime.errors().is_empty(), "{:?}", r.native_runtime.errors());
    assert!(r2.native_runtime.errors().is_empty(), "{:?}", r2.native_runtime.errors());
    assert!(r3.native_runtime.errors().is_empty(), "{:?}", r3.native_runtime.errors());
    g.close(&mut r.dispatch).unwrap();
    g2.close(&mut r2.dispatch).unwrap();
    g3.close(&mut r3.dispatch).unwrap();
}

#[test]
fn bull_rush_cancel_into_other_skill_does_not_teleport_back_to_charge_start() {
    let Some((mut r, g)) = brawler_rig() else { return };
    r.native_ping.set_values(120., 0.);
    r.dispatch.emitted_packets.clear();

    // 1. Start Bull Rush IX (50900, typeId=42) at x=100; server confirms stage 0 with animSeq
    //    whose fixed distance is 0 (movement is steered during the charge).
    r.packet(
        "C_START_SKILL",
        json!({
            "skill": 50900,
            "loc": {"x": 100., "y": 100., "z": 0.},
            "dest": {"x": 0., "y": 0., "z": 0.},
            "w": 0.,
            "moving": false,
            "continue": false
        }),
        false,
    );
    tick(&mut r, 150);
    r.packet(
        "S_ACTION_STAGE",
        json!({
            "gameId": 111,
            "id": 500,
            "skill": 50900,
            "stage": 0,
            "speed": 1.0,
            "projectileSpeed": 1.0,
            "effectScale": 1.0,
            "loc": {"x": 100., "y": 100., "z": 0.},
            "w": 0.,
            "animSeq": [{"duration": 2950, "xyRate": 1.0, "zRate": 1.0, "distance": 0.0}]
        }),
        false,
    );
    // 2. Player charges forward to x=500 and cancels Bull Rush into Punch (10100) while
    //    server_stage_skill is still 50900 (type 42).
    tick(&mut r, 700);
    r.dispatch.emitted_packets.clear();
    r.packet(
        "C_START_SKILL",
        json!({
            "skill": 10100,
            "loc": {"x": 500., "y": 100., "z": 0.},
            "dest": {"x": 0., "y": 0., "z": 0.},
            "w": 0.,
            "moving": false,
            "continue": false
        }),
        false,
    );
    tick(&mut r, 720);
    let cancel_out = take(&mut r);
    assert!(
        cancel_out.iter().any(|(n, e)| n == "S_ACTION_STAGE" && id(&e["skill"]) == 10130),
        "Cancelling Bull Rush into Punch should start chained 10130: {cancel_out:?}"
    );
    // 3. Before the server confirms 10130 (server_stage_skill is STILL 50900), player moves
    //    further to x=540 and sends another skill press, then 10130 ends locally.
    //    Anti-desync must NOT rewrite loc back to x=100 or emit S_INSTANT_MOVE!
    tick(&mut r, 760);
    r.dispatch.emitted_packets.clear();
    let forwarded = r.packet(
        "C_START_SKILL",
        json!({
            "skill": 220100,
            "loc": {"x": 540., "y": 100., "z": 0.},
            "dest": {"x": 0., "y": 0., "z": 0.},
            "w": 0.,
            "moving": false,
            "continue": false
        }),
        false,
    );
    if let Some(raw) = forwarded {
        let parsed = super::lifecycle::decode(&mut r, "C_START_SKILL", &raw);
        assert!(
            parsed["loc"]["x"].as_f64().unwrap() >= 500.,
            "Outgoing C_START_SKILL loc was teleported back to Bull Rush start: {parsed}"
        );
    }
    tick(&mut r, 1500);
    let after = take(&mut r);
    for (name, ev) in &after {
        if name == "C_START_SKILL" {
            assert!(
                ev["loc"]["x"].as_f64().unwrap() >= 500.,
                "Forwarded C_START_SKILL loc was teleported back to Bull Rush start: {ev}"
            );
        }
        assert_ne!(
            name, "S_INSTANT_MOVE",
            "Anti-desync must not emit S_INSTANT_MOVE back to Bull Rush start: {after:?}"
        );
    }
    assert!(r.native_runtime.errors().is_empty(), "{:?}", r.native_runtime.errors());
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn bull_rush_ranks_ii_vi_ix_override_sets_use_dest_and_computes_dash_destination() {
    let Some((mut r, g)) = brawler_rig() else { return };
    let root = crate::test_env::reference_path("mods/ping-remover-legacy").unwrap();
    let config: Value =
        serde_json::from_slice(&std::fs::read(root.join("skills.json")).unwrap()).unwrap();

    for race in ["female/elin", "female/human", "male/human", "male/popori"] {
        let table = crate::prediction::skills::table::parse(
            &std::fs::read(root.join(format!("skills/{race}/Brawler.json"))).unwrap(),
        )
        .unwrap();
        r.host
            .kernel
            .tables
            .replace(table, config["brawler"].clone())
            .unwrap();
        r.host
            .runtime
            .clone()
            .emit(&mut r.dispatch, "prediction.skills.loaded", &Value::Null);
        for rank in [50100, 50200, 50300, 50400, 50500, 50600, 50700, 50800, 50900] {
            let typed = r.host.kernel.tables.typed(rank).expect("bull rush rank");
            assert_eq!(
                typed.use_dest.as_ref(),
                &[0., 2.],
                "{race} Bull Rush {rank} must have useDest [0, 2]"
            );
        }
    }

    let dest = r
        .host
        .evaluate(|e| {
            e.destination(
                50900,
                1,
                &json!({"dist": 1.0}),
                toolbox_core::Vec3 { x: 100., y: 200., z: 50. },
                0.,
            )
        })
        .unwrap();
    assert!((dest.x - 235.).abs() < 1e-3, "Expected x=235 (100 + 135), got {dest:?}");
    assert!((dest.y - 200.).abs() < 1e-3, "Expected y=200, got {dest:?}");
    assert!((dest.z - 50.).abs() < 1e-3, "Expected z=50, got {dest:?}");
    g.close(&mut r.dispatch).unwrap();
}
