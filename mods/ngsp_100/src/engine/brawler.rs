//! Skill Emulator parity for Brawler's Flying Kick (job 10, base skill 22: 220100 & 220130).
//!
//! Keeps all Flying Kick-specific data and state isolated so no other class or skill changes.
use super::*;
use std::collections::VecDeque;

pub(super) const BRAWLER: u32 = 10;
pub(super) const PUNCH: u32 = 1;
pub(super) const COUNTER: u32 = 2;
pub(super) const BULL_RUSH: u32 = 5;
pub(super) const FLYING_KICK: u32 = 22;
pub(super) const RHYTHMIC_BLOWS: u32 = 26;
pub(super) const QUICK_DASH: u32 = 40;
pub(super) const QUICK_DASH_CHAIN_BUFF: u32 = 10153150;
pub(super) const QUICK_DASH_CHAIN_DURATION_MS: u64 = 6000;
/// Hidden client redirect buff granted by Punch (`1-*`) so RMB (`21200`) sends Punch Counter (`21212`)
/// instead of normal block (`21210`).
pub(super) const PUNCH_COUNTER_READY_BUFF: u32 = 10153060;
const PUNCH_COUNTER_READY_DURATION_MS: u64 = 3000;
const PUNCH_COUNTER_ACTIVE_DURATION_MS: u64 = 2_147_483_647;
pub(super) const APEX_DISABLE_ABNORMAL: u32 = 425100;
pub(super) const APEX_CATEGORY: u32 = 9710;
pub(super) const RHYTHMIC_ASPD_BUFF: u32 = 10153211;
/// Rhythmic Blows chain buffs that redirect Flying Kick (`220100` -> `220130`).
pub(super) const RHYTHMIC_CHAIN_BUFFS: [u32; 6] = [
    10153190, 10153191, 10153192, 10153193, 10153194, 10153195,
];
/// Natural end guard added on top of the final stage end time (matches SE `addNaturalEndGuardEnabled`).
pub(super) const NATURAL_END_GUARD_MS: u64 = 32;
/// Adaptive start buffer bounds (matches SE `START_BUFFER_MIN_MS` / `START_BUFFER_MAX_MS`).
const START_BUFFER_MIN_MS: u64 = 16;
const START_BUFFER_MAX_MS: u64 = 64;
/// SE prevents an abnormality-only chain from repeating the same redirect within 500 ms.
pub(super) const ABNORMAL_CHAIN_REPEAT_MS: u64 = 500;
/// Maximum elapsed excess above `ping.avg` before falling back to `ping.avg` on cooldown confirmation.
const COOLDOWN_CONFIRMATION_MAX_EXCESS_MS: f64 = 64.0;
/// Rhythmic Blows chain & ASPD buff duration from patch-100 DataCenter.
const RHYTHMIC_BUFF_DURATION_MS: u64 = 4000;
/// Maximum stack count of `10153211` (+8% base attack speed per stack).
const RHYTHMIC_ASPD_MAX_STACKS: u64 = 8;
/// SE `_getAbnormalAttackSpeedFormula` method 3 multiplier for `10153211` (`f32(1.08) - 0.999999`).
const RHYTHMIC_ASPD_FACTOR: f64 = (1.08_f32 as f64) - 0.999999;

/// Predicted Rhythmic Blows (`10153211`) attack speed stacks until `S_PLAYER_STAT_UPDATE` catches up.
#[derive(Clone, Copy)]
pub(super) struct RbAspdPred {
    pub(super) until: u64,
    pub(super) predicted_stacks: u64,
    /// Server `10153211` stacks already reflected in `library`'s `attackSpeedBonus`.
    pub(super) baseline_stacks: u64,
    /// `attackSpeed + attackSpeedBonus` when `baseline_stacks` was last confirmed.
    pub(super) baseline_total: f64,
}

/// One root-motion sequence inside Flying Kick's stage 0 (`KickerStart`, `Kicker`, or `KickerR`).
#[derive(Clone, Copy)]
struct AnimSeq {
    duration: f32,
    xy_rate: f32,
    /// Raw `moveDistance1..7` samples from patch-100 `AnimationData` (before `xy_rate`).
    samples: [f32; 7],
}

const ZERO_SAMPLES: [f32; 7] = [0.0; 7];
const KICKER_R: AnimSeq = AnimSeq {
    duration: 468.0,
    xy_rate: 1.0,
    samples: ZERO_SAMPLES,
};

// Exact patch-100 `AnimationData` curves for all 4 Brawler templates (10111, 10211, 10911, 11011).
const HUMAN_M_START: [f32; 7] = [
    11.368422, 22.736845, 34.105267, 44.285992, 51.767437, 59.098755, 62.176617,
];
const HUMAN_M_KICKER: [f32; 7] = [
    13.928694, 27.857382, 51.984032, 114.717651, 126.163994, 137.610382, 140.793854,
];
const FEMALE_START: [f32; 7] = [
    12.000001, 24.0, 36.000004, 45.948532, 53.845612, 60.791912, 62.984356,
];
const POPORI_M_START: [f32; 7] = [
    6.42347, 15.617528, 28.274817, 40.136963, 51.203991, 60.791912, 62.984356,
];
const OTHER_KICKER: [f32; 7] = [
    14.276911, 28.553818, 55.648521, 115.862289, 127.594795, 139.327316, 140.793869,
];

pub(super) fn is_flying_kick(job: u32, skill_id: u32) -> bool {
    job == BRAWLER && skill_id / 10000 == FLYING_KICK
}

pub(super) fn is_bull_rush(job: u32, skill_id: u32) -> bool {
    job == BRAWLER && skill_id / 10000 == BULL_RUSH
}

pub(super) fn is_quick_dash(job: u32, skill_id: u32) -> bool {
    job == BRAWLER && skill_id / 10000 == QUICK_DASH
}

/// Hidden redirect abnormality that the game client needs immediately on stage 0 so RMB (`21200`)
/// routes Punch -> Punch Counter (`21212`) instead of normal block (`21210`), and routes RMB during
/// Punch Counter (`21201..21204`) to rear-cancel `21211` instead of immediate-cancel `21210`.
pub(super) fn client_buff_for_skill(job: u32, skill_id: u32) -> Option<(u32, u64)> {
    if job != BRAWLER {
        return None;
    }
    match (skill_id / 10000, skill_id % 100) {
        (PUNCH, _) => Some((PUNCH_COUNTER_READY_BUFF, PUNCH_COUNTER_READY_DURATION_MS)),
        (COUNTER, sub @ 1..=4) => Some((10153000 + sub, PUNCH_COUNTER_ACTIVE_DURATION_MS)),
        _ => None,
    }
}

/// Server-matched stage-0 `animSeq` for Bull Rush (`bulldozerSpeed = 340`, duration `2950 ms`).
pub(super) fn bull_rush_stage0_anim_seq() -> Vec<Value> {
    vec![json!({
        "duration": 2950.0,
        "xyRate": 1.0,
        "zRate": 1.0,
        "distance": 339.997
    })]
}

/// SE's 32-bit `divideAnimationTime(time, speed)` = `Math.trunc(Math.fround(f32(time) / f32(speed)))`.
pub(super) fn divide_animation_time(time: f64, speed: f64) -> u64 {
    if !time.is_finite() || !speed.is_finite() || speed <= 0.0 || time <= 0.0 {
        return 0;
    }
    let ratio = (time as f32) / (speed as f32);
    if !ratio.is_finite() || ratio <= 0.0 {
        0
    } else {
        ratio.trunc() as u64
    }
}

/// Raw animation end length after SE's `-100 ms` adjustment (`1915 - 100` / `1322 - 100`).
pub(super) fn base_length(skill_id: u32) -> f64 {
    if skill_id % 100 == 30 {
        1222.0
    } else {
        1815.0
    }
}

/// DataCenter `Pending.startTime` (`lockTime`) for Flying Kick.
pub(super) fn pending_lock_time(skill_id: u32) -> f64 {
    if skill_id % 100 == 30 {
        300.0
    } else {
        900.0
    }
}

fn sequences(template: u32, skill_id: u32) -> Vec<AnimSeq> {
    let (start_samples, kicker_samples) = match template {
        10111 => (HUMAN_M_START, HUMAN_M_KICKER),
        10911 => (POPORI_M_START, OTHER_KICKER),
        _ => (FEMALE_START, OTHER_KICKER),
    };
    if skill_id % 100 == 30 {
        vec![
            AnimSeq {
                duration: 854.0,
                xy_rate: 2.5,
                samples: kicker_samples,
            },
            KICKER_R,
        ]
    } else {
        vec![
            AnimSeq {
                duration: 593.0,
                xy_rate: 1.0,
                samples: start_samples,
            },
            AnimSeq {
                duration: 854.0,
                xy_rate: 1.3,
                samples: kicker_samples,
            },
            KICKER_R,
        ]
    }
}

/// SE's `_calculateMovementPosition` with 32-bit coordinate rounding.
pub(super) fn move_position(start: Vec3, distance: f32, w: f64) -> Vec3 {
    let d = f64::from(distance);
    Vec3 {
        x: (start.x + d * w.cos()) as f32 as f64,
        y: (start.y + d * w.sin()) as f32 as f64,
        z: start.z as f32 as f64,
    }
}

/// Stage 0 movement packet fields computed exactly like SE's `_getStageMovement`.
pub(super) struct StageMovement {
    pub(super) dest: Vec3,
    pub(super) end_loc: Vec3,
    pub(super) max_distance: f32,
    pub(super) anim_seq: Vec<Value>,
}

pub(super) fn stage_movement(
    template: u32,
    skill_id: u32,
    start: Vec3,
    w: f64,
    slow: f64,
) -> StageMovement {
    let seqs = sequences(template, skill_id);
    let mut base_distance: f32 = 0.0;
    for seq in &seqs {
        base_distance += seq.samples[6] * seq.xy_rate;
    }
    let slow_factor = (slow as f32).max(0.0001_f32);
    let target_distance = base_distance * slow_factor;
    let end_loc = move_position(start, target_distance, w);
    let actual_distance = (end_loc.x - start.x).hypot(end_loc.y - start.y) as f32;

    if base_distance - actual_distance > 8.0 {
        // Slowed by >8 units: zero `dest` and emit clipped `animSeq` matching SE's `_buildMovementAnimSeq`.
        let mut total: f32 = 0.0;
        let mut clipped = false;
        let anim_seq = seqs
            .iter()
            .map(|seq| {
                let mut movement = seq.samples[6] * seq.xy_rate;
                total += movement;
                if clipped {
                    movement = 0.0;
                } else if total > actual_distance {
                    movement = actual_distance - (total - movement);
                    clipped = true;
                }
                json!({
                    "duration": seq.duration as u32,
                    "xyRate": seq.xy_rate,
                    "zRate": 1,
                    "distance": movement
                })
            })
            .collect();
        StageMovement {
            dest: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
            end_loc,
            max_distance: actual_distance,
            anim_seq,
        }
    } else {
        StageMovement {
            dest: end_loc,
            end_loc,
            max_distance: actual_distance,
            anim_seq: Vec::new(),
        }
    }
}

/// SE's `_getStageMotionDistance`: 7-sample piecewise root-motion interpolation per sequence.
pub(super) fn interpolated_distance(
    template: u32,
    skill_id: u32,
    elapsed_ms: u64,
    speed: f64,
    max_distance: f32,
) -> f32 {
    let seqs = sequences(template, skill_id);
    let speed_f = (speed as f32).max(0.0001_f32);
    let elapsed_f = elapsed_ms as f32;
    let mut elapsed: f32 = 0.0;
    let mut distance: f32 = 0.0;

    'outer: for seq in &seqs {
        let step = seq.duration / 7.0_f32;
        if !(step > 0.0) || !step.is_finite() {
            continue;
        }
        let seq_base_distance = distance;
        for index in 0..7 {
            let next_elapsed = elapsed + step;
            let sample = seq.samples[index] * seq.xy_rate;
            let next_distance = seq_base_distance + sample;
            let from_time = elapsed / speed_f;
            let to_time = next_elapsed / speed_f;
            if elapsed_f <= to_time {
                let portion = if to_time > from_time {
                    ((elapsed_f - from_time) / (to_time - from_time)).max(0.0)
                } else {
                    1.0
                };
                distance += (next_distance - distance) * portion;
                break 'outer;
            }
            distance = next_distance;
            elapsed = next_elapsed;
        }
    }

    distance.clamp(0.0, max_distance)
}

/// Currently active locally-emulated Brawler Flying Kick cast.
#[derive(Clone, Copy)]
pub(super) struct ActiveFlyingKick {
    pub(super) skill_id: u32,
    pub(super) local_id: u32,
    pub(super) template: u32,
    pub(super) started_at: u64,
    /// When the skill ends before the 32 ms natural end guard (`started_at + end_time_ms`).
    pub(super) natural_end_at: u64,
    pub(super) speed: f64,
    pub(super) start_loc: Vec3,
    pub(super) end_loc: Vec3,
    pub(super) max_distance: f32,
    pub(super) w: f64,
    /// Exact client position observed from `C_NOTIFY_LOCATION_IN_ACTION`, if any.
    pub(super) client_loc: Option<(Vec3, f64)>,
}

impl ActiveFlyingKick {
    pub(super) fn in_natural_end_guard(&self, now: u64) -> bool {
        now >= self.natural_end_at
    }

    /// Computes mid-flight position for early cancels / follow-up replays (SE `_getActionPosition`).
    pub(super) fn position_at(&self, now: u64) -> (Vec3, f64) {
        if let Some(exact) = self.client_loc {
            return exact;
        }
        let elapsed = now.saturating_sub(self.started_at);
        let dist = interpolated_distance(
            self.template,
            self.skill_id,
            elapsed,
            self.speed,
            self.max_distance,
        );
        (move_position(self.start_loc, dist, self.w), self.w)
    }

    /// Computes final location on natural end (`type: 0`).
    pub(super) fn natural_end_position(&self) -> (Vec3, f64) {
        self.client_loc.unwrap_or((self.end_loc, self.w))
    }

    /// Computes fallback location on server rejection (`type: 2`).
    pub(super) fn rejection_position(&self) -> (Vec3, f64) {
        self.client_loc.unwrap_or((self.start_loc, self.w))
    }
}

/// A skill press held back until a cancel window or natural end guard opens.
#[derive(Clone)]
pub(super) struct QueuedPress {
    pub(super) name: &'static str,
    pub(super) version: u32,
    pub(super) fields: Value,
    /// True when the queued skill is Flying Kick itself; false when it is a follow-up exiting Flying Kick.
    pub(super) is_flying_kick: bool,
}

/// Snapshot of a prior local action interrupted by Flying Kick so a server rejection can restore it.
#[derive(Clone)]
pub(super) struct SuspendedPrior {
    pub(super) action: play::Action,
    pub(super) position: Option<play::Position>,
    pub(super) planned: Option<play::PlannedStage>,
    pub(super) action_id: u32,
    pub(super) confirmed: bool,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) active: Option<ActiveFlyingKick>,
    pub(super) suspended: Option<SuspendedPrior>,
    pub(super) queued: Option<QueuedPress>,
    pub(super) queue_timer: Option<u64>,
    /// Observed confirmation jitter (`latency - rtt`) for SE's Adaptive Start Buffer.
    pub(super) start_buffer_jitter: f64,
    /// In-flight Flying Kick cast waiting for `S_START_COOLTIME_SKILL`: `(started_at, expires_at)`.
    pub(super) pending_cooldown: Option<(u64, u64)>,
    /// Last timestamp when chained `220130` started (for SE's 500 ms abnormality-chain guard).
    pub(super) last_chained_at: Option<u64>,
    /// Predicted Rhythmic Blows chain buff (`10153190..=10153195`) expiry for Flying Kick chaining.
    pub(super) rb_chain_until: Option<u64>,
    /// Predicted Rhythmic Blows ASPD buff (`10153211`) until `S_PLAYER_STAT_UPDATE` confirms the stacks.
    pub(super) rb_aspd_pred: Option<RbAspdPred>,
    /// Currently active hidden client-emulated buff (`10153060` or `10153001..=10153004`)
    /// and whether the server's matching `S_ABNORMALITY_END` already arrived early.
    pub(super) active_client_buff: Option<(u32, bool)>,
    /// Pending server `S_ABNORMALITY_BEGIN`/`REFRESH` receipts to silence for client-emulated buffs.
    buff_begin_receipts: HashMap<u32, VecDeque<u64>>,
    /// Pending server `S_ABNORMALITY_END` receipts to silence for client-emulated buffs.
    buff_end_receipts: HashMap<u32, VecDeque<u64>>,
}

impl State {
    /// Adaptive start buffer margin in ms: `clamp(ceil(jitter) + 3, 16, 64)`.
    pub(super) fn buffer_margin(&self) -> u64 {
        let margin = (self.start_buffer_jitter.max(0.0).ceil() as u64).saturating_add(3);
        margin.clamp(START_BUFFER_MIN_MS, START_BUFFER_MAX_MS)
    }

    pub(super) fn observe_confirmation(&mut self, now: u64, started_at: u64, rtt: f64) {
        if !rtt.is_finite() || rtt <= 0.0 {
            return;
        }
        let latency = now.saturating_sub(started_at) as f64;
        let jitter = latency - rtt;
        if (0.0..=350.0).contains(&jitter) {
            self.start_buffer_jitter = jitter;
        }
    }

    pub(super) fn has_pending_cooldown(&self, now: u64) -> bool {
        self.pending_cooldown
            .is_some_and(|(_, until)| now < until)
    }

    /// Computes cooldown subtraction matching SE's `local_application` vs `ping.avg` logic.
    pub(super) fn cooldown_sooner(&mut self, now: u64, ping_avg: f64) -> Option<u32> {
        let (started_at, until) = self.pending_cooldown.take()?;
        if now > until {
            return None;
        }
        let elapsed = now.saturating_sub(started_at) as f64;
        let avg = if ping_avg.is_finite() && ping_avg >= 0.0 {
            ping_avg
        } else {
            0.0
        };
        if avg > 0.0 && elapsed > avg + COOLDOWN_CONFIRMATION_MAX_EXCESS_MS {
            Some(avg.round() as u32)
        } else {
            Some(elapsed.round() as u32)
        }
    }

    /// Records Rhythmic Blows (`26`) shot abnormalities (`10153190..=10153195` & `10153211`).
    pub(super) fn on_rhythmic_blows_cast(
        &mut self,
        skill_id: u32,
        now: u64,
        server_aspd_stacks: u64,
        current_total_aspd: f64,
    ) {
        let sub = skill_id % 100;
        if sub <= 6 {
            self.rb_chain_until = Some(now.saturating_add(RHYTHMIC_BUFF_DURATION_MS));
        }
        if (2..=6).contains(&sub) {
            let until = now.saturating_add(RHYTHMIC_BUFF_DURATION_MS);
            if let Some(mut pred) = self.rb_aspd_pred.filter(|pred| now < pred.until) {
                let next = (pred.predicted_stacks.max(server_aspd_stacks) + 1)
                    .min(RHYTHMIC_ASPD_MAX_STACKS);
                pred.until = until;
                pred.predicted_stacks = next;
                self.rb_aspd_pred = Some(pred);
            } else {
                let next = (server_aspd_stacks + 1).min(RHYTHMIC_ASPD_MAX_STACKS);
                if next > server_aspd_stacks {
                    self.rb_aspd_pred = Some(RbAspdPred {
                        until,
                        predicted_stacks: next,
                        baseline_stacks: server_aspd_stacks,
                        baseline_total: current_total_aspd,
                    });
                }
            }
        }
    }

    pub(super) fn on_rhythmic_blows_rejected(&mut self) {
        if let Some(mut pred) = self.rb_aspd_pred {
            if pred.predicted_stacks > pred.baseline_stacks + 1 {
                pred.predicted_stacks -= 1;
                self.rb_aspd_pred = Some(pred);
                return;
            }
        }
        self.rb_aspd_pred = None;
        self.rb_chain_until = None;
    }

    pub(super) fn on_abnormality(&mut self, id: u32, ended: bool) {
        if ended {
            if RHYTHMIC_CHAIN_BUFFS.contains(&id) {
                self.rb_chain_until = None;
            }
            if id == RHYTHMIC_ASPD_BUFF {
                self.rb_aspd_pred = None;
            }
        }
    }

    /// Reconciles predicted `10153211` stacks against `S_PLAYER_STAT_UPDATE` without losing
    /// in-flight stacks on unrelated HP/MP/Rage ticks or double-counting confirmed stacks.
    pub(super) fn on_stat_update(
        &mut self,
        now: u64,
        base_aspd: f64,
        bonus_aspd: f64,
        server_rb_stacks: u64,
    ) {
        let Some(mut pred) = self.rb_aspd_pred.filter(|pred| now < pred.until) else {
            self.rb_aspd_pred = None;
            return;
        };
        let total = base_aspd + bonus_aspd;
        if server_rb_stacks > pred.baseline_stacks {
            pred.baseline_stacks = server_rb_stacks;
            pred.baseline_total = total;
        } else if total > pred.baseline_total && base_aspd > 0.0 {
            let bonus_for = |stacks: u64| (base_aspd * (stacks as f64) * RHYTHMIC_ASPD_FACTOR).trunc();
            let diff = total - pred.baseline_total;
            let mut gained = 0;
            for k in 1..=(pred.predicted_stacks.saturating_sub(pred.baseline_stacks)) {
                let step = bonus_for(pred.baseline_stacks + k) - bonus_for(pred.baseline_stacks);
                if step > 0.0 && diff >= step - 0.5 {
                    gained = k;
                }
            }
            if gained > 0 {
                pred.baseline_stacks += gained;
                pred.baseline_total = total;
            }
        } else if total < pred.baseline_total {
            // Another buff wore off while Rhythmic Blows is still in flight; re-anchor baseline.
            pred.baseline_total = total;
        }
        self.rb_aspd_pred = (pred.baseline_stacks < pred.predicted_stacks).then_some(pred);
    }

    pub(super) fn has_predicted_rb_chain(&self, now: u64) -> bool {
        self.rb_chain_until.is_some_and(|until| now < until)
    }

    pub(super) fn begin_client_buff(&mut self, id: u32, now: u64, wait: u64) -> Option<u32> {
        let prev = self.active_client_buff.replace((id, false));
        let until = now.saturating_add(wait);
        if let Some((old, server_end_seen)) = prev {
            if !server_end_seen {
                self.buff_end_receipts.entry(old).or_default().push_back(until);
            }
        }
        self.buff_begin_receipts.entry(id).or_default().push_back(until);
        prev.map(|(old, _)| old)
    }

    pub(super) fn end_client_buff(&mut self, now: u64, wait: u64, rejected: bool) -> Option<u32> {
        let (id, server_end_seen) = self.active_client_buff.take()?;
        if rejected {
            if let Some(queue) = self.buff_begin_receipts.get_mut(&id) {
                queue.pop_back();
            }
        } else if !server_end_seen {
            self.buff_end_receipts
                .entry(id)
                .or_default()
                .push_back(now.saturating_add(wait));
        }
        Some(id)
    }

    /// Returns `true` when a server abnormality packet for a client-emulated Brawler buff
    /// (`10153060`, `10153001..=10153004`) should be silenced so it never desyncs the client.
    pub(super) fn reconcile_server_buff(&mut self, id: u32, ended: bool, now: u64) -> bool {
        let map = if ended {
            &mut self.buff_end_receipts
        } else {
            &mut self.buff_begin_receipts
        };
        if let Some(queue) = map.get_mut(&id) {
            while queue.front().is_some_and(|until| *until < now) {
                queue.pop_front();
            }
            if queue.pop_front().is_some() {
                return true;
            }
        }
        if ended {
            if let Some((active_id, server_end_seen)) = self.active_client_buff.as_mut() {
                if *active_id == id && !*server_end_seen {
                    *server_end_seen = true;
                    return true;
                }
            }
        }
        false
    }

    /// Computes Brawler's predicted attack speed matching SE's `_getPredictedAspd`.
    pub(super) fn predicted_aspd(
        &self,
        now: u64,
        base_aspd: f64,
        bonus_aspd: f64,
        extra_play_speed: f64,
    ) -> f64 {
        let raw_total = base_aspd + bonus_aspd + extra_play_speed;
        if !raw_total.is_finite() || raw_total <= 0.0 {
            return 0.0;
        }
        let delta = match self.rb_aspd_pred.filter(|pred| now < pred.until) {
            Some(pred) if pred.predicted_stacks > pred.baseline_stacks && base_aspd > 0.0 => {
                (base_aspd * (pred.predicted_stacks as f64) * RHYTHMIC_ASPD_FACTOR).trunc()
                    - (base_aspd * (pred.baseline_stacks as f64) * RHYTHMIC_ASPD_FACTOR).trunc()
            }
            _ => 0.0,
        };
        (raw_total + delta) / 100.0
    }
}

/// Updates a queued packet's `loc` (and relative `dest`) to the current player position before replay,
/// matching SE's `_cloneSkillReplayEvent`.
pub(super) fn update_replay_loc(name: &str, fields: &mut Value, loc: Vec3) {
    let old_loc = fields.get("loc").and_then(|v| {
        Some(Vec3 {
            x: v.get("x")?.as_f64()?,
            y: v.get("y")?.as_f64()?,
            z: v.get("z")?.as_f64()?,
        })
    });
    if name != "C_START_INSTANCE_SKILL_EX" {
        if let (Some(old), Some(dest)) = (old_loc, fields.get_mut("dest")) {
            if let (Some(dx), Some(dy), Some(dz)) = (
                dest.get("x").and_then(Value::as_f64),
                dest.get("y").and_then(Value::as_f64),
                dest.get("z").and_then(Value::as_f64),
            ) {
                if dx != 0.0 || dy != 0.0 || dz != 0.0 {
                    *dest = json!({
                        "x": dx + loc.x - old.x,
                        "y": dy + loc.y - old.y,
                        "z": dz + loc.z - old.z,
                    });
                }
            }
        }
    }
    fields["loc"] = json!({ "x": loc.x, "y": loc.y, "z": loc.z });
}
