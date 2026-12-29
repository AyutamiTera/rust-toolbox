//! Actions whose conditions count when they run, not when they are planned.
//!
//! A list of actions works like this as soon as one of them has an option that needs it:
//! `enableIfWarriorEdge`, `disableIfWarriorEdge`, `cooldownCorrector` or `waitForAbnormality`.
//! So actions that exclude each other are judged by the same moment. A warrior's block cancel
//! with a condition always does, because its time is corrected once the server's cast is known.
//! All other actions are planned as before.
use super::*;

/// How long a buff is waited for.
const BUFF_MS: u64 = 1000;
/// How long the game may take to react to the click of a block.
const CLICK_MS: u64 = 60;
/// The pause before a lost click is made again.
const AGAIN_MS: u64 = 15;
const CLICKS: u8 = 4;
/// Cross Parry, the warrior's block.
const BLOCK: u32 = 32;

type Alive = Arc<dyn Fn() -> bool + Send + Sync>;

/// The last own cast.
#[derive(Default)]
struct Cast {
    number: u64,
    skill: u32,
    id: u64,
    fake: bool,
    started: u64,
    ended: bool,
    /// It has actions of this kind. Otherwise nothing here looks at it.
    used: bool,
    /// The server's version of a predicted cast.
    server: Option<(u64, u32)>,
}
pub(super) struct Job {
    action: Value,
    binding: Binding,
    delay: f64,
    /// It ends with this cast.
    cast: Option<u64>,
    block: bool,
    /// When the skills in `enableIfSkillCooldown` would be ready, as known at the cast.
    ready: HashMap<u32, f64>,
    stop: Option<(u32, Arc<AtomicU32>)>,
    keep_alive: Option<Alive>,
}
struct Wait {
    job: Arc<Job>,
    until: u64,
    received: bool,
    timer: u64,
}
struct Block {
    job: Arc<Job>,
    delay: f64,
    timer: u64,
}
/// A block that was clicked, until the game shows that it noticed.
struct Click {
    job: Arc<Job>,
    number: u8,
    timer: u64,
}
#[derive(Default)]
pub(super) struct Late {
    click: Option<Click>,
    edge: Option<f64>,
    cast: Cast,
    /// One for each action, so a second cast doesn't use two items.
    waits: Vec<Wait>,
    blocks: Vec<Block>,
}
impl Late {
    /// The timers are stopped by the caller. The edge stays, because the game only tells it once.
    pub fn stop(&mut self, reset: bool) {
        self.click = None;
        self.waits.clear();
        self.blocks.clear();
        self.cast = Cast { number: self.cast.number + 1, ..Cast::default() };
        if reset {
            self.edge = None;
        }
    }
}
fn set(action: &Value, key: &str) -> bool {
    toolbox_plugin::settings::truthy(&action[key])
}
fn has(action: &Value, key: &str) -> bool {
    !list(action.get(key)).iter().all(Value::is_null)
}
fn buff_to_wait_for(action: &Value) -> Option<u32> {
    let id = num(action.get("waitForAbnormality"));
    (id > 0.).then_some(id as u32)
}
/// True if an action needs its conditions to be checked when it runs.
pub(super) fn needed(action: &Value) -> bool {
    has(action, "enableIfWarriorEdge") || has(action, "disableIfWarriorEdge") || num(action.get("cooldownCorrector")) > 0. || buff_to_wait_for(action).is_some()
}
fn is_conditional(action: &Value) -> bool {
    ["enableIfSkillCooldown", "disableIfSkillCooldown", "enableIfAbnormality", "disableIfAbnormality"].iter().any(|key| !parsed_ids(action.get(key)).is_empty())
        || has(action, "enableIfWarriorEdge")
        || has(action, "disableIfWarriorEdge")
        || buff_to_wait_for(action).is_some()
}
/// Which sub skills an action is for. Empty means all.
pub(super) fn subs(action: &Value) -> Vec<f64> {
    let all = list(action.get("skillSubId"));
    let numbers = all.iter().filter(|value| !toolbox_plugin::js_number::number(value).is_nan());
    numbers.map(|value| toolbox_plugin::js_number::parse_int(&js_string(value), None)).collect()
}

impl Engine {
    /// True if the action is a block of the warrior that belongs to a cast.
    pub(super) fn is_block(&self, definition: &Definition, action: &Value, binding: &Binding, delay: f64) -> bool {
        let tap = action["action"].as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("keyTap"));
        if !tap || delay.is_nan() || delay <= 0. || !belongs_to_cast(action, true) || self.model.me.snapshot()["class"] != "warrior" {
            return false;
        }
        if set(action, "skill") {
            return num(action.get("skill")) == f64::from(BLOCK);
        }
        // The settings page saves the key of the block instead of the skill.
        definition.key_for(&json!({"skill":BLOCK})).ok().flatten().is_some_and(|key| key.source_name() == binding.source_name())
    }
    pub(super) fn late_job(
        &self,
        action: Value,
        binding: Binding,
        delay: f64,
        cast: bool,
        block: bool,
        stop: Option<(u32, Arc<AtomicU32>)>,
        keep_alive: Option<Alive>,
    ) -> Job {
        let state = self.state.lock().unwrap();
        let corrected = num(action.get("cooldownCorrector")) > 0.;
        let planned = |id: u32| Some((id, state.cooldowns.get(&id).map(|(start, cooldown)| *start as f64 + cooldown)?));
        let ready = if corrected { parsed_ids(action.get("enableIfSkillCooldown")).into_iter().filter_map(planned).collect() } else { HashMap::default() };
        let bound = cast && belongs_to_cast(&action, block || set(&action, "skill"));
        let cast = bound.then_some(state.late.cast.number);
        Job { action, binding, delay, cast, block, ready, stop, keep_alive }
    }
    pub(super) fn plan(self: &Arc<Self>, jobs: Vec<Job>) -> Result<()> {
        // Actions of the same time are judged by the same moment.
        let mut groups: Vec<(f64, Vec<Arc<Job>>)> = Vec::new();
        for job in jobs {
            let job = Arc::new(job);
            if buff_to_wait_for(&job.action).is_some() {
                self.wait_for_buff(job)?;
            } else if job.block {
                let delay = job.delay;
                self.arm(job, delay)?;
            } else {
                match groups.iter_mut().find(|(delay, _)| *delay == job.delay) {
                    Some((_, jobs)) => jobs.push(job),
                    None => groups.push((job.delay, vec![job])),
                }
            }
        }
        for (delay, jobs) in groups {
            self.timer(delay, None, move |engine, _, _| {
                let now = (engine.clock)();
                jobs.iter().try_for_each(|job| engine.fire(job, now))
            })?;
        }
        Ok(())
    }
    fn fire(self: &Arc<Self>, job: &Arc<Job>, now: u64) -> Result<()> {
        if !self.allowed(job, now) {
            return Ok(());
        }
        if job.stop.as_ref().is_some_and(|(base, last)| last.load(Ordering::Acquire) != *base) {
            return Ok(());
        }
        let action = &job.action;
        if !action["action"].as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("keyRepeat")) {
            if job.block && !set(action, "holdDuration") {
                return self.click(job, 1);
            }
            return self.tap(job.binding.clone(), action["holdDuration"].clone());
        }
        let (engine, repeated) = (Arc::downgrade(self), job.clone());
        let alive = move || {
            let Some(engine) = engine.upgrade() else { return false };
            engine.allowed(&repeated, (engine.clock)()) && repeated.keep_alive.as_ref().is_none_or(|alive| alive())
        };
        self.repeat(job.binding.clone(), action["duration"].clone(), action["interval"].clone(), job.stop.clone(), Some(Arc::new(alive)))
    }
    /// Clicks a block. The game loses a click that comes in the same moment as another key.
    fn click(self: &Arc<Self>, job: &Arc<Job>, number: u8) -> Result<()> {
        let timer = self.timer(CLICK_MS as f64, None, |engine, _, id| engine.click_again(id))?;
        self.state.lock().unwrap().late.click = Some(Click { job: job.clone(), number, timer });
        self.tap(job.binding.clone(), Value::Null)
    }
    fn click_again(self: &Arc<Self>, timer: u64) -> Result<()> {
        let click = self.state.lock().unwrap().late.click.take_if(|click| click.timer == timer);
        match click {
            // Not in the next skill, and only while it is still wanted.
            Some(click) if click.number < CLICKS && self.allowed(&click.job, (self.clock)()) => self.click(&click.job, click.number + 1),
            _ => Ok(()),
        }
    }
    /// The game presses or releases a skill.
    pub fn block_pressed(self: &Arc<Self>, skill: u32, down: bool) -> Result<()> {
        if skill / 10000 != BLOCK {
            return Ok(());
        }
        let before = {
            let mut state = self.state.lock().unwrap();
            if down {
                state.late.click.take().map(|click| click.timer)
            } else {
                state.late.click.as_ref().map(|click| click.timer)
            }
        };
        let Some(before) = before else { return Ok(()) };
        self.cancel(before);
        if !down {
            // Only the release got through, so the game missed the press.
            let timer = self.timer(AGAIN_MS as f64, None, |engine, _, id| engine.click_again(id))?;
            if let Some(click) = &mut self.state.lock().unwrap().late.click {
                click.timer = timer;
            }
        }
        Ok(())
    }
    /// Whether everything the action asks for is true right now.
    fn allowed(&self, job: &Job, now: u64) -> bool {
        let action = &job.action;
        let state = self.state.lock().unwrap();
        if job.cast.is_some_and(|number| number != state.late.cast.number || state.late.cast.ended) {
            return false;
        }
        let now = now as f64;
        let ready = |id: u32| state.cooldowns.get(&id).map_or(0., |(start, cooldown)| *start as f64 + cooldown);
        // The skill may be ready because the server said so, or because the hit will make it ready.
        // The correction is never taken off the server's new time, which has it already.
        let corrector = Some(num(action.get("cooldownCorrector"))).filter(|ms| *ms > 0.).unwrap_or(0.);
        let on_cooldown = |id: &u32| ready(*id) > now && job.ready.get(id).copied().unwrap_or_else(|| ready(*id)) - now > corrector;
        if !parsed_ids(action.get("enableIfSkillCooldown")).iter().all(on_cooldown) || parsed_ids(action.get("disableIfSkillCooldown")).iter().any(|id| ready(*id) > now) {
            return false;
        }
        let at = |edges: &Value| state.late.edge.is_some_and(|edge| list(Some(edges)).iter().any(|wanted| !wanted.is_null() && num(Some(wanted)) == edge));
        if has(action, "enableIfWarriorEdge") && !at(&action["enableIfWarriorEdge"]) || at(&action["disableIfWarriorEdge"]) {
            return false;
        }
        drop(state);
        let me = &self.model.me;
        let active = |id: &u32| me.abnormality(*id).is_some_and(|(_, remaining)| remaining > 0);
        parsed_ids(action.get("enableIfAbnormality")).iter().chain(buff_to_wait_for(action).iter()).all(active)
            && !parsed_ids(action.get("disableIfAbnormality")).iter().any(active)
            && action["inCombat"].as_bool().is_none_or(|combat| combat == me.in_combat())
    }

    /// Waits for a new buff from the server, not for one that may be left from before.
    fn wait_for_buff(self: &Arc<Self>, job: Arc<Job>) -> Result<()> {
        let before = {
            let mut state = self.state.lock().unwrap();
            let place = state.late.waits.iter().position(|wait| wait.job.action == job.action);
            place.map(|place| state.late.waits.remove(place).timer)
        };
        if let Some(timer) = before {
            self.cancel(timer);
        }
        let timer = self.timer(BUFF_MS as f64, None, |engine, _, id| {
            engine.state.lock().unwrap().late.waits.retain(|wait| wait.timer != id);
            Ok(())
        })?;
        self.state.lock().unwrap().late.waits.push(Wait { job, until: (self.clock)() + BUFF_MS, received: false, timer });
        Ok(())
    }
    /// The server gave someone a buff, or renewed it.
    pub fn buff(self: &Arc<Self>, target: u64, id: u32) -> Result<()> {
        if !self.model.me.is(target) {
            return Ok(());
        }
        let now = (self.clock)();
        let started: Vec<_> = {
            let mut state = self.state.lock().unwrap();
            let waits = state.late.waits.iter_mut().filter(|wait| !wait.received && now < wait.until && buff_to_wait_for(&wait.job.action) == Some(id));
            waits.map(|wait| (std::mem::replace(&mut wait.received, true), wait.timer, wait.job.delay)).collect()
        };
        for (_, before, delay) in started {
            self.cancel(before);
            // Later, so the game has the buff before the key is pressed.
            let timer = self.timer(delay, None, |engine, _, id| {
                let wait = {
                    let mut state = engine.state.lock().unwrap();
                    let place = state.late.waits.iter().position(|wait| wait.timer == id);
                    place.map(|place| state.late.waits.remove(place))
                };
                wait.map_or(Ok(()), |wait| engine.fire(&wait.job, (engine.clock)()))
            })?;
            if let Some(wait) = self.state.lock().unwrap().late.waits.iter_mut().find(|wait| wait.timer == before) {
                wait.timer = timer;
            }
        }
        Ok(())
    }
    pub fn stat_edge(&self, edge: Option<f64>) {
        self.state.lock().unwrap().late.edge = edge;
    }

    /// Starts the time of a block. It counts from the start of the cast.
    fn arm(self: &Arc<Self>, job: Arc<Job>, delay: f64) -> Result<()> {
        let started = self.state.lock().unwrap().late.cast.started;
        let left = (started as f64 + delay - (self.clock)() as f64).max(0.);
        let timer = self.timer(left, None, |engine, _, id| {
            let block = {
                let mut state = engine.state.lock().unwrap();
                let place = state.late.blocks.iter().position(|block| block.timer == id);
                place.map(|place| state.late.blocks.remove(place))
            };
            block.map_or(Ok(()), |block| engine.fire(&block.job, (engine.clock)()))
        })?;
        self.state.lock().unwrap().late.blocks.push(Block { job, delay, timer });
        Ok(())
    }
    fn drop_blocks(&self) {
        let blocks = std::mem::take(&mut self.state.lock().unwrap().late.blocks);
        for block in blocks {
            self.cancel(block.timer);
        }
    }
    /// Dying or changing the zone ends what is waited for.
    pub fn drop_waits(&self) {
        let waits = std::mem::take(&mut self.state.lock().unwrap().late.waits);
        for wait in waits {
            self.cancel(wait.timer);
        }
        self.drop_blocks();
    }
    /// An own cast starts.
    pub(super) fn cast_started(&self, skill: u32, id: u64, fake: bool) {
        self.drop_blocks();
        let mut state = self.state.lock().unwrap();
        state.late.click = None;
        let number = state.late.cast.number + 1;
        state.late.cast = Cast { number, skill, id, fake, started: (self.clock)(), ..Cast::default() };
    }
    /// The last cast has actions of this kind.
    pub(super) fn cast_used(&self) {
        self.state.lock().unwrap().late.cast.used = true;
    }
    /// The server's stage of a cast. True if it only confirms the predicted one, which may have
    /// been another version of the skill.
    pub(super) fn cast_confirmed(self: &Arc<Self>, skill: u32, event: &Value) -> Result<bool> {
        let (same, other) = {
            let state = self.state.lock().unwrap();
            let cast = &state.late.cast;
            let same = cast.used && cast.fake && cast.skill / 10000 == skill / 10000;
            (same, same && !cast.ended && cast.skill != skill)
        };
        if same {
            self.correct_blocks(skill, event)?;
        }
        Ok(other)
    }
    /// Moves the blocks to where the server's cast ends, if it is slower than thought.
    pub(super) fn correct_blocks(self: &Arc<Self>, skill: u32, event: &Value) -> Result<()> {
        let blocks = {
            let mut state = self.state.lock().unwrap();
            let late = &mut state.late;
            let cast = &mut late.cast;
            // The late start of an earlier part of the skill doesn't confirm the last part.
            let same = skill == cast.skill || cast.skill % 100 == 30 && skill == cast.skill - 30;
            if late.blocks.is_empty() || cast.server.is_some() || cast.ended || !same {
                return Ok(());
            }
            cast.server = Some((event["id"].as_u64().unwrap_or(0), skill));
            std::mem::take(&mut late.blocks)
        };
        let speed = num(event.get("speed"));
        for block in blocks {
            let action = &block.job.action;
            let subs = subs(action);
            if !subs.is_empty() && !subs.contains(&f64::from(skill % 100)) {
                self.cancel(block.timer);
                continue;
            }
            let delay = num(action.get("delay")) / speed;
            // Never earlier. Less than a millisecond is only rounding.
            if action["fixedDelay"] != true && speed > 0. && delay.is_finite() && delay - block.delay >= 1. {
                self.cancel(block.timer);
                self.arm(block.job, delay)?;
            } else {
                self.state.lock().unwrap().late.blocks.push(block);
            }
        }
        Ok(())
    }
    /// An own cast ended, in the prediction or at the server.
    pub fn cast_ended(&self, skill: u32, id: u64, fake: bool) {
        let over = {
            let mut state = self.state.lock().unwrap();
            let cast = &mut state.late.cast;
            if !cast.used {
                return;
            }
            cast.ended |= cast.skill == skill && cast.id == id && cast.fake == fake;
            cast.ended || !fake && cast.server == Some((id, skill))
        };
        if over {
            self.drop_blocks();
        }
    }
}
/// Whether an action ends with the cast that started it. A conditional tap of a skill does unless
/// the profile says something else.
fn belongs_to_cast(action: &Value, skill: bool) -> bool {
    if !action["stopOnNextCast"].is_null() {
        return set(action, "stopOnNextCast");
    }
    let tap = action["action"].as_str().is_some_and(|kind| kind.eq_ignore_ascii_case("keyTap"));
    tap && skill && is_conditional(action)
}

#[cfg(test)]
#[path = "late_tests.rs"]
mod tests;
