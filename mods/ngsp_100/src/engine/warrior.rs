//! What only a Warrior gets: no skills without their chain, a single try for the fast Blade Draw,
//! and the chat commands for these, for the item queue and for the ping.
use super::*;

pub(super) const WARRIOR: u32 = 0;
/// Blade Draw during Deadly Gamble.
pub(super) const FAST_BLADE_DRAW: u32 = 370130;
/// The skills that are only worth it out of another one, with their versions for Deadly Gamble and
/// Defensive Stance. Reaping Slash (31) isn't one of them: it is used on its own, too.
const CHAINED: [(u32, &str); 9] = [
    (4, "Rain of Blows"),
    (36, "Rain of Blows"),
    (28, "Traverse Cut"),
    (39, "Traverse Cut"),
    (29, "Blade Draw"),
    (37, "Blade Draw"),
    (30, "Scythe"),
    (38, "Scythe"),
    (42, "Blade Frenzy"),
];

/// The skill's name if it is one of these without its chain. Versions that aren't known are fine.
pub(super) fn unchained(skill: SkillId) -> Option<&'static str> {
    (skill.kind == 1 && !skill.npc && skill.id % 100 == 0)
        .then(|| CHAINED.iter().find(|(group, _)| *group == skill.id / 10000))?
        .map(|(_, name)| *name)
}

#[derive(Default)]
pub(super) struct Counts {
    held_back: u32,
    last: Option<(&'static str, u32)>,
    /// How often the server played the slow version where the chained one was played here.
    different: u32,
    different_action: Option<u32>,
    single_tries: u32,
}

fn on_off(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

impl Ngsp {
    /// A setting that an app from before it doesn't know yet.
    pub(super) fn newer_flag(&self, key: &str) -> bool {
        self.settings.data_shared()[key].as_bool().unwrap_or_else(|| crate::defaults()[key] == true)
    }

    /// Whether the press is held back, as the skill would come without its chain.
    pub(super) fn guards(&self, job: u32, pressed: SkillId, skill: SkillId) -> bool {
        let Some(name) = unchained(skill).filter(|_| job == WARRIOR && self.newer_flag("warriorChainGuard")) else {
            return false;
        };
        let mut counts = self.counts.lock().unwrap();
        counts.held_back += 1;
        counts.last = Some((name, skill.id));
        drop(counts);
        self.diagnostics.held_back((self.clock)(), pressed.id, skill.id);
        true
    }

    /// Whether the skill is only asked for once.
    pub(super) fn single_try(&self, job: u32, skill: SkillId) -> bool {
        let single = job == WARRIOR && skill.id == FAST_BLADE_DRAW && self.newer_flag("warriorBladeRetry");
        self.counts.lock().unwrap().single_tries += u32::from(single);
        single
    }

    /// The server didn't have the chain that was played here. It can't be undone, only counted.
    pub(super) fn compare_chain(&self, here: Option<SkillId>, server: SkillId, action: u32) {
        let slower = here.is_some_and(|here| here.kind == 1 && here.id % 100 == 30 && here.id / 10000 == server.id / 10000)
            && unchained(server).is_some()
            && self.library.job() == WARRIOR
            && self.newer_flag("warriorChainGuard");
        if !slower {
            return;
        }
        let mut counts = self.counts.lock().unwrap();
        if counts.different_action.replace(action) != Some(action) {
            counts.different += 1;
        }
    }

    fn switched(&self, key: &str, word: Option<&str>) -> Result<bool> {
        let on = match word {
            Some("on") => true,
            Some("off") => false,
            None | Some("status") => return Ok(true),
            _ => return Ok(false),
        };
        self.settings.change(key, json!(on), true)?;
        Ok(true)
    }

    fn ping_line(&self) -> String {
        let mut samples = self.ping.samples();
        samples.retain(|sample| sample.is_finite() && *sample > 0.0);
        let (ping, jitter) = self.ping.values();
        if samples.is_empty() || !ping.is_finite() {
            return "Waiting for a ping sample.".into();
        }
        let average = samples.iter().sum::<f64>() / samples.len() as f64;
        let highest = samples.iter().copied().fold(0.0, f64::max);
        format!(
            "Ping {ping:.0} ms, jitter {:.0} ms. Average {average:.0} ms, highest {highest:.0} ms, from the game's last {} answers.",
            jitter.max(0.0),
            samples.len()
        )
    }

    pub(super) fn say_ping(&self, dispatch: &mut Dispatch, chat: &Chat) -> Result<()> {
        chat.message(dispatch, Some("NGSP"), &self.ping_line())
    }

    pub(super) fn install_warrior(self: &Arc<Self>, runtime: &mut Runtime, dispatch: &mut Dispatch, chat: &Arc<Chat>) -> Result<()> {
        let mut command = |name: &'static str, run: fn(&Arc<Self>, &mut Dispatch, &[&str]) -> Result<String>| {
            let (ngsp, chat) = (self.clone(), chat.clone());
            runtime.register_command(&self.owner, &[name], move |_, dispatch, args| {
                let lower: Vec<String> = args.iter().map(|arg| arg.to_lowercase()).collect();
                let words: Vec<&str> = lower.iter().map(String::as_str).collect();
                let line = run(&ngsp, dispatch, &words)?;
                chat.message(dispatch, Some("NGSP"), &line)?;
                Ok(Value::Null)
            })
        };
        command("ngping", |ngsp, _, _| Ok(ngsp.ping_line()))?;
        command("wch", |ngsp, _, words| {
            if words.first() == Some(&"list") {
                return Ok("Only with their chain: Rain of Blows, Traverse Cut, Blade Draw, Scythe and Blade Frenzy, also in Defensive Stance and Deadly Gamble.".into());
            }
            if !ngsp.switched("warriorChainGuard", words.first().copied())? {
                return Ok("Use wch on, wch off, wch status or wch list.".into());
            }
            let counts = ngsp.counts.lock().unwrap();
            let last = counts.last.map_or(String::new(), |(name, id)| format!(" Last: {name} ({id})."));
            Ok(format!(
                "Only Chained Skills is {}. Held back: {}. Played slower by the server: {}.{last}",
                on_off(ngsp.newer_flag("warriorChainGuard")), counts.held_back, counts.different
            ))
        })?;
        command("wbr", |ngsp, _, words| {
            if !ngsp.switched("warriorBladeRetry", words.first().copied())? {
                return Ok("Use wbr on, wbr off or wbr status.".into());
            }
            Ok(format!(
                "Single Blade Draw in Deadly Gamble is {}. Used: {} times.",
                on_off(ngsp.newer_flag("warriorBladeRetry")), ngsp.counts.lock().unwrap().single_tries
            ))
        })?;
        command("ngpot", |ngsp, dispatch, words| ngsp.item_command(dispatch, words))?;
        let (ngsp, chat) = (self.clone(), chat.clone());
        runtime.register_command(&self.owner, &["ngdiag"], move |_, dispatch, args| {
            let line = ngsp.diagnose_command(dispatch, args)?;
            chat.message(dispatch, Some("NGSP"), &line)?;
            Ok(Value::Null)
        })?;
        self.install_items(dispatch)?;
        if self.newer_flag("warriorDiagnostics") {
            if let Err(error) = self.start_diagnostics(dispatch) {
                self.runtime.record_error(format!("NGSP diagnostics: {error:#}"));
            }
        }
        Ok(())
    }
}
