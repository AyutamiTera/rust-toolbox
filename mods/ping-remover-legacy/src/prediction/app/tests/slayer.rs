//! Slayer Overhand Strike (OHS) and easy-ohs regression tests against the real
//! Slayer skill table: 301604 lifetime across Savage Strike, multi-OHS chaining
//! under high attack speed (<500ms lock), drift resync, retry conversion pairs,
//! real-server slow-OHS rescue, reply-tracking compatibility, glyph cooldown
//! reset clearing 81030, non-OHS safety, easy_ohs toggle, and override repairs.
use super::*;
use serde_json::Value;

fn slayer_rig() -> Option<(Rig, Arc<Graph>)> {
    let policies = Arc::new(ClassPolicies::default());
    let mut r = Rig::with_policies(2, Some(policies.contracts(false)))?;
    *r.records.lock().unwrap() = json!({
        "abnormality": {
            "301600": {"id": 301600, "time": 5000, "bySkillCategory": [], "AbnormalityEffect": []},
            "301602": {"id": 301602, "time": 5000, "bySkillCategory": [], "AbnormalityEffect": []},
            "301603": {"id": 301603, "time": 5000, "bySkillCategory": [], "AbnormalityEffect": []},
            "301604": {"id": 301604, "time": 5000, "bySkillCategory": [], "AbnormalityEffect": []},
            "301802": {"id": 301802, "time": 5000, "bySkillCategory": [], "AbnormalityEffect": []},
            "300805": {"id": 300805, "time": 20000, "bySkillCategory": [], "AbnormalityEffect": []},
            "300801": {"id": 300801, "time": 20000, "bySkillCategory": [], "AbnormalityEffect": []}
        }
    });
    let g = graph(&mut r, policies);
    r.native_ping.set_values(50., 10.);
    r.native_ping.add_result(50.);
    r.host.kernel.settings.mutate(|s| {
        s["delay"] = json!(0);
        s["easy_ohs"] = json!(true);
    });
    let root = crate::test_env::reference_path("mods/ping-remover-legacy")?;
    let mut table = crate::prediction::skills::table::parse(
        &std::fs::read(root.join("skills/female/elin/Slayer.json")).unwrap(),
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
        .replace(table, config["slayer"].clone())
        .unwrap();
    crate::prediction::skills::overrides::apply(&r.host.kernel.tables, 2, false).unwrap();
    r.host
        .runtime
        .clone()
        .emit(&mut r.dispatch, "prediction.skills.loaded", &Value::Null);
    r.packet(
        "S_SKILL_LIST",
        json!({"skills": [
            {"id": 40200, "active": true},
            {"id": 80100, "active": true},
            {"id": 80130, "active": true},
            {"id": 81000, "active": true},
            {"id": 81030, "active": true},
            {"id": 81100, "active": true},
            {"id": 81130, "active": true},
            {"id": 81200, "active": true},
            {"id": 81230, "active": true},
            {"id": 121100, "active": true},
            {"id": 121101, "active": true},
            {"id": 270100, "active": true},
            {"id": 270130, "active": true},
            {"id": 270131, "active": true}
        ]}),
        false,
    );
    r.packet(
        "S_USER_STATUS",
        json!({"gameId": 111, "status": 1}),
        false,
    );
    // Slayer base attackSpeed is 110 -> 110 + 66 = 176 => aspd = 1.6.
    // 81030 hit floor 606 / 1.6 = 378.75ms (< 500ms server self-redirect lock).
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 110, "attackSpeedBonus": 66}),
        false,
    );
    r.packet(
        "C_PLAYER_LOCATION",
        json!({"loc": {"x": 100., "y": 100., "z": 0.}, "w": 0., "type": 0}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    Some((r, g))
}

fn now_rel(r: &Rig) -> u64 {
    r.host.now() - 1700000001000
}

fn tick(r: &mut Rig, until: u64) {
    let from = now_rel(r);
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

fn take_dir(r: &mut Rig) -> Vec<(bool, String, Value)> {
    std::mem::take(&mut r.dispatch.emitted_packets)
        .into_iter()
        .map(|p| {
            let op = u16::from_le_bytes([p.data[2], p.data[3]]);
            let (name, v) = r.dispatch.resolve_message(op).unwrap();
            let (_, d) = r.dispatch.get_compiled_definition(&name, Some(v)).unwrap();
            (
                p.outgoing,
                name,
                Value::Object(crate::game_model::packet(&d.parse(&p.data).unwrap())),
            )
        })
        .collect()
}

fn server_stage(r: &mut Rig, server_id: u32, skill: u32, speed: f64) {
    r.packet(
        "S_ACTION_STAGE",
        json!({
            "gameId": 111,
            "id": server_id,
            "skill": skill,
            "stage": 0,
            "speed": speed,
            "projectileSpeed": speed,
            "effectScale": 1.,
            "loc": {"x": 100., "y": 100., "z": 0.},
            "w": 0.
        }),
        false,
    );
}

fn server_end(r: &mut Rig, server_id: u32, skill: u32, kind: u32) {
    r.packet(
        "S_ACTION_END",
        json!({
            "gameId": 111,
            "id": server_id,
            "skill": skill,
            "type": kind,
            "loc": {"x": 100., "y": 100., "z": 0.},
            "w": 0.
        }),
        false,
    );
}

#[test]
fn savage_strike_keeps_301604_past_990ms_and_chains_270130_into_fast_ohs() {
    let Some((mut r, g)) = slayer_rig() else { return };

    // Cast Savage Strike 1 (270100) from idle, then chain Savage Strike 2 (270131).
    cast(&mut r, 270100);
    tick(&mut r, 15);
    assert!(r.host.kernel.effects.has_abnormality(301604, false));

    // Advance past 270100 pending window (250 / 1.6 = 156ms) and chain 270131.
    tick(&mut r, 200);
    cast(&mut r, 270100);
    tick(&mut r, 220);
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 270131);

    // Server confirms 301604 (5000ms) for both hits.
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );

    // Advance well past the old buggy 990ms consume timer (1500ms after Savage Strike 1 ended).
    tick(&mut r, 1800);
    assert!(
        r.host.kernel.effects.has_abnormality(301604, false),
        "301604 must not be stripped at 990ms after Savage Strike"
    );

    // Chained Savage Strike 1 (270130) from Heart Thrust (121100) must also chain into 81030
    // even without 301604 active.
    r.packet(
        "S_ABNORMALITY_END",
        json!({"target": 111, "id": 301604}),
        false,
    );
    assert!(!r.host.kernel.effects.has_abnormality(301604, false));
    r.dispatch.emitted_packets.clear();
    let base = now_rel(&r);
    cast(&mut r, 121100);
    tick(&mut r, base + 20);
    // Wait until Heart Thrust cancel window opens, then chain 270130.
    tick(&mut r, base + 700);
    cast(&mut r, 270100);
    tick(&mut r, base + 720);
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 270130);
    // Wait past 270130 pendingStartTime (250 / 1.6 = 156ms) and chain 81000 -> 81030.
    tick(&mut r, base + 950);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, base + 970);
    let emitted = take_dir(&mut r);
    assert!(
        emitted
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
        "270130 must chain directly into fast OHS 81030: {emitted:?}"
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn chaining_four_ohs_in_a_row_under_icb_never_flashes_slow_ohs_and_resyncs_drift() {
    let Some((mut r, g)) = slayer_rig() else { return };

    // Activate Backstabbing Savage Strike (301604) and In Cold Blood (300805).
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300805, "duration": 20000, "stacks": 1}),
        false,
    );
    r.dispatch.emitted_packets.clear();

    // OHS #1 from idle (t=0 -> starts locally at t=12ms with jitter=10).
    cast(&mut r, 81000);
    tick(&mut r, 20);
    let ohs1_out = take_dir(&mut r);
    assert!(
        ohs1_out
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
        "OHS #1 must predict fast 81030: {ohs1_out:?}"
    );
    assert!(
        !ohs1_out
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81000),
        "OHS #1 must never flash slow 81000"
    );
    let ohs1_start = r.host.kernel.core.action_snap().last_stage_time;
    // Server confirms OHS #1 on time (12 + 50 = 62ms).
    tick(&mut r, 62);
    server_stage(&mut r, 501, 81030, 1.6);

    // Chain OHS #2, #3, #4 in a row, pressing right inside the hit-safe buffer window
    // (<500ms lock at aspd 1.6: hit floor = 606/1.6 = 378.75ms).
    // Inject +35ms server lag on OHS #2 to verify drift resync via delay_action_start.
    let mut prev_start = ohs1_start;
    for chain_idx in 2..=4u32 {
        // Press near the buffer window (~350ms after local start, 28ms before hit floor).
        let press_at = (prev_start - 1700000001000.) as u64 + 350;
        tick(&mut r, press_at);
        r.dispatch.emitted_packets.clear();
        cast(&mut r, 81000);

        // Advance past hit floor + jitter + 2 + 1ms conversion packet (before 15ms retry).
        tick(&mut r, press_at + 45);
        let emitted = take_dir(&mut r);

        // Must never emit fake slow 81000 stage.
        assert!(
            !emitted
                .iter()
                .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81000),
            "OHS #{chain_idx} flashed fake slow 81000: {emitted:?}"
        );
        // Must end previous 81030 with type 4 and start new fast 81030.
        assert!(
            emitted.iter().any(|(out, n, e)| !*out
                && n == "S_ACTION_END"
                && id(&e["skill"]) == 81030
                && id(&e["type"]) == 4),
            "OHS #{chain_idx} must end previous 81030 with type 4: {emitted:?}"
        );
        assert!(
            emitted
                .iter()
                .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
            "OHS #{chain_idx} must predict fast 81030: {emitted:?}"
        );
        // Must send initial C_START_SKILL(81000) AND 1ms conversion C_START_SKILL(81000).
        let sent_ohs = emitted
            .iter()
            .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
            .count();
        assert_eq!(
            sent_ohs, 2,
            "OHS #{chain_idx} must send exactly the 2-packet conversion pair before retry: {emitted:?}"
        );

        let local_start = r.host.kernel.core.action_snap().last_stage_time;
        let gap = local_start - prev_start;
        assert!(
            gap >= 378.,
            "OHS #{chain_idx} cancelled OHS #{} too early ({gap}ms < 378.75ms hit floor)",
            chain_idx - 1
        );

        // Server receives conversion pair: transient slow 81000 then fast 81030 1ms later.
        let extra_lag = if chain_idx == 2 { 35 } else { 0 };
        let srv_slow_at = (local_start - 1700000001000.) as u64 + 50 + extra_lag;
        tick(&mut r, srv_slow_at);
        r.dispatch.emitted_packets.clear();
        server_end(&mut r, 500 + chain_idx * 2 - 3, 81030, 6);
        server_stage(&mut r, 500 + chain_idx * 2 - 2, 81000, 1.6);
        tick(&mut r, srv_slow_at + 1);
        server_end(&mut r, 500 + chain_idx * 2 - 2, 81000, 4);
        server_stage(&mut r, 500 + chain_idx * 2 - 1, 81030, 1.6);
        tick(&mut r, srv_slow_at + 20);
        let confirm_emitted = take_dir(&mut r);
        assert!(
            !confirm_emitted
                .iter()
                .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81000),
            "OHS #{chain_idx} transient server 81000 must not flicker client: {confirm_emitted:?}"
        );
        assert!(
            !confirm_emitted
                .iter()
                .any(|(out, n, _)| *out && n == "C_START_SKILL"),
            "OHS #{chain_idx} must cancel rescue and stop retries once server confirms 81030: {confirm_emitted:?}"
        );

        let synced_start = r.host.kernel.core.action_snap().last_stage_time;
        if chain_idx == 2 {
            assert!(
                synced_start >= local_start + 30.,
                "OHS #2 late server confirmation must delay local start to prevent drift (before={local_start}, after={synced_start})"
            );
        }
        prev_start = synced_start;
    }

    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn retry_of_ohs_conversion_cast_sends_conversion_pair_and_stops_on_confirm() {
    let Some((mut r, g)) = slayer_rig() else { return };
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300805, "duration": 20000, "stacks": 1}),
        false,
    );

    // OHS #1 confirmed on server.
    cast(&mut r, 81000);
    tick(&mut r, 62);
    server_stage(&mut r, 601, 81030, 1.6);

    // Chain OHS #2 at t=405ms (past hit floor + jitter, immediate execute -> delay 0).
    tick(&mut r, 405);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 407);
    let initial = take_dir(&mut r);
    let initial_sent = initial
        .iter()
        .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
        .count();
    assert_eq!(initial_sent, 2, "Initial conversion pair expected: {initial:?}");

    // Withhold server confirmation past the 15ms retry interval -> Retry #1 must fire at 420
    // AND send its 1ms conversion partner at 421.
    tick(&mut r, 422);
    let retry1 = take_dir(&mut r);
    let retry1_sent = retry1
        .iter()
        .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
        .count();
    assert_eq!(
        retry1_sent, 2,
        "Retry #1 must also send a 2-packet conversion pair: {retry1:?}"
    );

    // Server confirms OHS #2 at t=430ms -> subsequent retries must stop immediately.
    tick(&mut r, 430);
    server_end(&mut r, 601, 81030, 6);
    server_stage(&mut r, 602, 81030, 1.6);
    r.dispatch.emitted_packets.clear();
    tick(&mut r, 520);
    let after = take_dir(&mut r);
    assert!(
        !after
            .iter()
            .any(|(out, n, _)| *out && n == "C_START_SKILL"),
        "Retries must stop immediately upon server 81030 confirmation: {after:?}"
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn real_server_slow_ohs_rescue_recovers_without_flickering_client_or_looping() {
    let Some((mut r, g)) = slayer_rig() else { return };
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300805, "duration": 20000, "stacks": 1}),
        false,
    );

    // OHS #1 confirmed on server.
    cast(&mut r, 81000);
    tick(&mut r, 62);
    server_stage(&mut r, 701, 81030, 1.6);

    // Chain OHS #2 at t=640ms (past lock_margin = 620ms so only 1 wire packet is sent initially).
    tick(&mut r, 640);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 645);
    let initial = take_dir(&mut r);
    let sent = initial
        .iter()
        .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
        .count();
    assert_eq!(sent, 1, "Past lock_margin should send 1 packet initially: {initial:?}");

    // Server unexpectedly enters slow 81000 (even after a type=4 end!) and stays stuck there.
    tick(&mut r, 695);
    r.dispatch.emitted_packets.clear();
    server_end(&mut r, 701, 81030, 4);
    server_stage(&mut r, 702, 81000, 1.6);
    tick(&mut r, 700);
    let rescue = take_dir(&mut r);
    assert!(
        !rescue
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81000),
        "Real server slow 81000 must not stomp predicted 81030 on client: {rescue:?}"
    );
    let rescue_sent = rescue
        .iter()
        .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
        .count();
    assert_eq!(
        rescue_sent, 1,
        "Stuck server slow 81000 must trigger exactly one rescue C_START_SKILL(81000): {rescue:?}"
    );

    // Duplicate server packet with same server_id 702 must NOT loop rescue.
    server_stage(&mut r, 702, 81000, 1.6);
    tick(&mut r, 710);
    let dup = take_dir(&mut r);
    assert!(
        !dup.iter().any(|(out, n, _)| *out && n == "C_START_SKILL"),
        "Rescue must never loop on the same server slow stage id: {dup:?}"
    );

    // Server completes conversion to fast 81030 cleanly.
    server_end(&mut r, 702, 81000, 4);
    server_stage(&mut r, 703, 81030, 1.6);
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 81030);
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn conversion_pair_extra_cannot_start_after_server_accepts_81030_keeps_animation_intact() {
    let Some((mut r, g)) = slayer_rig() else { return };
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300805, "duration": 20000, "stacks": 1}),
        false,
    );

    // OHS #1 confirmed on server.
    cast(&mut r, 81000);
    tick(&mut r, 62);
    server_stage(&mut r, 951, 81030, 1.6);

    // Chain OHS #2 at t=520ms (inside lock_margin = 620ms so conversion pair is sent,
    // while server OHS #1 is already >= 500ms old).
    tick(&mut r, 520);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 522);
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 81030);

    // Server accepts Packet #1 directly into 81030, then 1ms later refuses Packet #2
    // because OHS #2 is only 1ms old. Reply tracking must NOT take back OHS #2.
    tick(&mut r, 570);
    r.dispatch.emitted_packets.clear();
    server_end(&mut r, 951, 81030, 4);
    server_stage(&mut r, 952, 81030, 1.6);
    tick(&mut r, 571);
    r.packet("S_CANNOT_START_SKILL", json!({"skill": 81000}), false);
    tick(&mut r, 850);
    let action = r.host.kernel.core.action_snap();
    assert!(
        action.in_action && action.last_stage_skill == 81030,
        "Refusal of extra conversion packet after 81030 confirmation must not take back OHS #2"
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn crest_reset_clears_both_81000_and_81030_cooldown_and_icb_300801_skips_predicted_cd() {
    let Some((mut r, g)) = slayer_rig() else { return };
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );

    // Cast OHS #1 outside ICB.
    cast(&mut r, 81000);
    tick(&mut r, 62);
    server_stage(&mut r, 801, 81030, 1.6);

    // Server puts both 81000 and 81030 on 3500ms cooldown at hit time.
    tick(&mut r, 385);
    r.packet(
        "S_START_COOLTIME_SKILL",
        json!({"skill": 81000, "cooldown": 3500}),
        false,
    );
    r.packet(
        "S_START_COOLTIME_SKILL",
        json!({"skill": 81030, "cooldown": 3500}),
        false,
    );
    assert!(r.host.kernel.core.is_on_cooldown(81000, None).unwrap());
    assert!(r.host.kernel.core.is_on_cooldown(81030, None).unwrap());

    // Glyph reset arrives for base 81000.
    r.dispatch.emitted_packets.clear();
    r.packet(
        "S_CREST_MESSAGE",
        json!({"type": 6, "skill": 81000}),
        false,
    );
    let reset_packets = take_dir(&mut r);
    assert!(
        !r.host.kernel.core.is_on_cooldown(81000, None).unwrap(),
        "81000 cooldown must be cleared after crest reset"
    );
    assert!(
        !r.host.kernel.core.is_on_cooldown(81030, None).unwrap(),
        "81030 cooldown must ALSO be cleared after crest reset for 81000"
    );
    assert!(
        reset_packets.iter().any(|(out, n, e)| !*out
            && n == "S_DECREASE_COOLTIME_SKILL"
            && id(&e["skill"]) == 81030
            && id(&e["cooldown"]) == 0),
        "Client must receive S_DECREASE_COOLTIME_SKILL(81030, 0) on reset: {reset_packets:?}"
    );

    // Immediately chain OHS #2 -> must succeed without -12 cooldown refusal!
    tick(&mut r, 415);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 420);
    let chain_out = take_dir(&mut r);
    assert!(
        chain_out
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
        "Chained OHS #2 must start immediately after crest reset: {chain_out:?}"
    );
    assert!(
        !chain_out
            .iter()
            .any(|(out, n, _)| !*out && n == "S_CANNOT_START_SKILL"),
        "Must not refuse OHS #2 after crest reset: {chain_out:?}"
    );

    // Verify In Cold Blood II (300801) also skips predicted OHS cooldown.
    tick(&mut r, 1500);
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300801, "duration": 20000, "stacks": 1}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 2100);
    assert!(
        !r.host.kernel.core.is_on_cooldown(81030, None).unwrap(),
        "300801 (ICB II) must suppress predicted OHS cooldown"
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn non_ohs_skill_cancels_convert_timer_and_easy_ohs_false_respects_hit_floor() {
    let Some((mut r, g)) = slayer_rig() else { return };
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.packet(
        "S_ABNORMALITY_BEGIN",
        json!({"target": 111, "source": 111, "id": 300805, "duration": 20000, "stacks": 1}),
        false,
    );

    // OHS #1 -> OHS #2 conversion starts at t=405, then Savage Strike (270100, pendingType=3)
    // immediately cancels OHS #2. Verify 270100 is never duplicated by easy-ohs AND OHS #2
    // retries stop immediately once Savage Strike takes over.
    cast(&mut r, 81000);
    tick(&mut r, 62);
    server_stage(&mut r, 901, 81030, 1.6);
    tick(&mut r, 405);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    // Press Savage Strike right after OHS #2 starts.
    cast(&mut r, 270100);
    tick(&mut r, 440);
    let emitted = take_dir(&mut r);
    assert!(
        emitted
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 270100),
        "Savage Strike must super-cancel OHS #2 into 270100: {emitted:?}"
    );
    let ohs_sends = emitted
        .iter()
        .filter(|(out, n, e)| *out && n == "C_START_SKILL" && id(&e["skill"]) == 81000)
        .count();
    assert!(
        ohs_sends <= 2,
        "OHS #2 must stop retrying once Savage Strike cancels it (no 15ms retry burst): {emitted:?}"
    );

    // Verify monotonic cancel timing near targeting[1] = 676 (676 / 1.6 = 422.5ms):
    // pressing OHS #2 at age=418ms (well past 378.75ms hit floor + 10ms jitter) must start
    // immediately with zero targeting[1] hitch.
    tick(&mut r, 1500);
    r.packet(
        "S_ABNORMALITY_REFRESH",
        json!({"target": 111, "id": 301604, "duration": 5000, "stacks": 1}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 1520);
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 81030);
    let mono_start = r.host.kernel.core.action_snap().last_stage_time;
    let near_t1 = (mono_start - 1700000001000.) as u64 + 418;
    tick(&mut r, near_t1);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    let immediate = take_dir(&mut r);
    assert!(
        immediate
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
        "Pressing near targeting[1] (age=418ms) must fire immediately without hitch: {immediate:?}"
    );

    // Now test easy_ohs = false at slow ASpd (1.0 -> hit floor 606ms > 500ms lock):
    // pressing at age=505ms (>=500ms, <606ms) must NOT cancel before hit floor!
    tick(&mut r, 2500);
    r.host
        .kernel
        .settings
        .mutate(|s| s["easy_ohs"] = json!(false));
    r.packet(
        "S_PLAYER_STAT_UPDATE",
        json!({"hp": 100000, "maxHp": 100000, "mp": 5000, "maxMp": 5000, "stamina": 3000, "attackSpeed": 110, "attackSpeedBonus": 0}),
        false,
    );
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, 2520);
    let start_slow = r.host.kernel.core.action_snap().last_stage_time;
    assert_eq!(r.host.kernel.core.action_snap().last_stage_skill, 81030);
    // Press at age=505ms (101ms before 606ms hit floor, outside 90ms wiggle) -> refused!
    let early_press = (start_slow - 1700000001000.) as u64 + 505;
    tick(&mut r, early_press);
    r.dispatch.emitted_packets.clear();
    cast(&mut r, 81000);
    tick(&mut r, early_press + 20);
    let early_out = take_dir(&mut r);
    assert!(
        !early_out
            .iter()
            .any(|(out, n, e)| !*out && n == "S_ACTION_STAGE" && id(&e["skill"]) == 81030),
        "With easy_ohs=false at slow ASpd, must not cancel OHS before 606ms hit floor: {early_out:?}"
    );
    g.close(&mut r.dispatch).unwrap();
}

#[test]
fn overrides_repair_high_level_ohs_and_strip_stray_fixed_speed() {
    let Some((mut r, g)) = slayer_rig() else { return };
    let tables = &r.host.kernel.tables;

    // female/elin table originally had 81100/81200 missing abnormalityRedirect and wrong
    // connectSkills["8-30"]=8, 81130/81230 missing abnormalityRedirectToMe, and 80130/80730 fixedSpeed=true.
    for (base_id, fast_id, level) in [(81100, 81130, 11), (81200, 81230, 12)] {
        let base = tables.typed(base_id).expect("base OHS exists");
        assert!(
            base.abnormality_redirect
                .iter()
                .any(|&(abn, target)| abn == 301604 && target == fast_id),
            "{base_id} must redirect 301604 -> {fast_id}"
        );
        assert_eq!(
            base.connect_skill(8, 30),
            Some(level),
            "{base_id} connectSkills 8-30 must match level {level}"
        );
        let fast = tables.typed(fast_id).expect("fast OHS exists");
        assert!(
            fast.abnormality_redirect_to_me_ids.contains(&301604),
            "{fast_id} must include 301604 in abnormalityRedirectToMe"
        );
    }
    for fast_id in [80130, 80730] {
        let fast = tables.typed(fast_id).expect("fast OHS exists");
        assert!(
            !fast.fixed_speed,
            "{fast_id} must not have stray fixedSpeed=true"
        );
    }
    let s270130 = tables.typed(270130).expect("270130 exists");
    assert!(s270130.chain(8).is_some(), "270130 must chain into family 8");
    g.close(&mut r.dispatch).unwrap();
}
