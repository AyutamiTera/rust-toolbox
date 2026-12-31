//! What the server says about the casts of every class but Lancer and Berserker, which have
//! their own handling. A cast is shown at once, and taken back only when the server refused it
//! and all of its repeats.
use super::*;

/// Whether the server's answers are matched to the casts of this skill.
pub(super) fn follows(host: &Host, job: u32, skill: u32) -> bool {
    let base = skill / 10000;
    let own = match job {
        1 | 3 => true,
        // Arcane Pulse has its own reply handling.
        sorcerer_arcane_pulse::SORCERER => sorcerer_arcane_pulse::is_arcane_pulse_family(skill),
        // The combos that the ninja modules follow themselves.
        11 => matches!(base, 3 | 21),
        _ => false,
    };
    if own {
        return false;
    }
    // A held charge is several server actions for one press.
    let tables = &host.kernel.tables;
    let level = skill / 100 % 100;
    tables
        .typed(skill)
        .is_some_and(|data| !data.is_moving_charge)
        && !tables
            .typed(base * 10000 + level * 100)
            .is_some_and(|data| data.is_moving_charge)
}

/// The same skill to the eye: another rank of it, or a version that plays just as long.
pub(super) fn looks_same(host: &Host, shown: u32, played: u32) -> bool {
    if shown == played {
        return true;
    }
    if shown / 10000 != played / 10000 {
        return false;
    }
    if shown % 100 == played % 100 {
        return true;
    }
    let tables = &host.kernel.tables;
    let (Some(a), Some(b)) = (tables.typed(shown), tables.typed(played)) else {
        return false;
    };
    a.stage_count == b.stage_count
        && (0..a.stage_count.max(1)).all(|stage| {
            match (
                host.animation_length(shown, stage, 1.),
                host.animation_length(played, stage, 1.),
            ) {
                (Ok(a), Ok(b)) => (a - b).abs() < 1.,
                _ => false,
            }
        })
}

impl Emulator {
    /// Remembers a cast that is on screen now, so that the server's answer finds it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn remember_cast(
        &self,
        sent: u64,
        request: u32,
        skill: u32,
        previous_local: u32,
        parent: Option<u32>,
        previous_server: u32,
        held: bool,
    ) {
        let shown = self.host.kernel.core.action_snap();
        if !shown.in_action
            || shown.last_stage_skill != skill
            || shown.last_stage_id == previous_local
        {
            return;
        }
        let speed = self
            .stage_speed_is_real(skill)
            .then_some(shown.speed_real)
            .filter(|s| s.is_finite() && *s > 0.);
        let mut state = self.state.lock().unwrap();
        state.predictions.record(
            sent,
            request,
            skill,
            shown.last_stage_id,
            speed,
            parent,
            previous_server,
        );
        state
            .predictions
            .starts_at(shown.last_stage_id, shown.last_stage_loc, held);
    }

    /// The server refused a skill. Repeats of it may still be on their way, so the animation only
    /// stops if none of them was accepted by the time all are answered.
    pub(super) fn refused(self: &Arc<Self>, skill: u32) -> Result<()> {
        let host = &self.host;
        let (due, gen) = {
            let mut state = self.state.lock().unwrap();
            (
                state.predictions.refuse(host.now(), skill),
                state.generation,
            )
        };
        for (local, skill, sent) in due {
            let left = (sent as f64 + host.answer_time(skill) - host.now() as f64).max(1.);
            self.settle(skill, local, left, self.still_repeats(local)?, gen)?;
        }
        Ok(())
    }

    /// Whether one of the ninja modules, which repeat until the server says yes, still does so.
    fn still_repeats(&self, local: u32) -> Result<bool> {
        let helpers = self.helpers()?;
        Ok(helpers.qa.repeats(local) || helpers.retry.repeats(local))
    }

    /// Takes a refused cast back after `left`. If it was still `repeated` until just now, the
    /// answer to the last repeat is waited for first.
    fn settle(
        self: &Arc<Self>,
        skill: u32,
        local: u32,
        left: f64,
        repeated: bool,
        gen: u64,
    ) -> Result<()> {
        let actor = self.clone();
        self.host.timer(left, move |host, dispatch| {
            if actor.closed.load(Ordering::Acquire)
                || actor.state.lock().unwrap().generation != gen
            {
                return Ok(());
            }
            let repeats = actor.still_repeats(local)?;
            if repeats || repeated {
                return actor.settle(skill, local, host.answer_time(skill), repeats, gen);
            }
            actor.take_back(dispatch, local)
        })?;
        Ok(())
    }

    /// Ends the animation of a cast that never happened, where the server has the player.
    fn take_back(&self, dispatch: &mut Dispatch, local: u32) -> Result<()> {
        let action = self.host.kernel.core.action_snap();
        let (affected, start) = {
            let mut state = self.state.lock().unwrap();
            let start = state.predictions.start_of(local);
            (
                state.predictions.drop_refused(local, action.last_stage_id),
                start,
            )
        };
        if !affected || !action.in_action {
            return Ok(());
        }
        let current = action.last_stage_id;
        drop(action);
        self.stop_owned(dispatch, Some(current))?;
        let end = self.host.kernel.core.action_snap().last_end_loc;
        if let (Some(start), Some(end)) = (start, end) {
            if (end.x - start.x).hypot(end.y - start.y) > 25. {
                self.host.instant(
                    dispatch,
                    Some(json!({"x": start.x, "y": start.y, "z": start.z})),
                    None,
                )?;
            }
        }
        Ok(())
    }
}
