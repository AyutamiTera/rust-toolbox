//! Exalted Dreadspire names the next boss before it appears: its Phantom comes first and says
//! a line of its own.
use super::catalog::Id;

pub(super) const CONTINENT: Id = 9034;
pub(super) const ZONE: Id = 434;
/// How long to wait for the boss after its Phantom.
pub(super) const WAIT_MS: u64 = 45_000;

/// The first line of each Phantom, in the order of the bosses.
const LINES: [Id; 10] = [
    9034010, 9034015, 9034018, 9034021, 9034025, 9034030, 9034033, 9034036, 9034040, 9034044,
];

/// The boss that follows this Phantom.
pub(super) fn boss_of_phantom(template: Id) -> Option<Id> {
    (201..=210).contains(&template).then(|| (template - 200) * 1000)
}

/// The boss that follows a dungeon message such as `@dungeon:9034010`.
pub(super) fn boss_of_message(message: &str) -> Option<Id> {
    let message = message.to_ascii_lowercase();
    let (_, rest) = message.split_once("@dungeon:")?;
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let line: Id = rest[..end].parse().ok()?;
    let index = LINES.iter().position(|&known| known == line)?;
    Some((index as Id + 1) * 1000)
}
