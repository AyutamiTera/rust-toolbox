//! Which way a skill goes for the keys that are held.
use serde_json::Value;
use std::f64::consts::PI;

const UNIT: f64 = PI / 32768.;
pub const W: u8 = 1;
pub const A: u8 = 2;
pub const S: u8 = 4;
pub const D: u8 = 8;

/// The skills this mod turns: ID, name in the settings, name, and the packet that starts it.
pub const SKILLS: [(u32, &str, &str, &str); 3] = [
    (120800, "leap", "Leaping Strike", "C_START_SKILL"),
    (320100, "parry", "Cross Parry", "C_PRESS_SKILL"),
    (20100, "roll", "Evasive Roll", "C_START_SKILL"),
];

/// How far the held keys turn away from the front. Opposite keys cancel each other.
pub fn offset(mask: u8) -> Option<f64> {
    let held = |key: u8| i8::from(mask & key != 0);
    let (forward, right) = (held(W) - held(S), held(D) - held(A));
    (forward != 0 || right != 0).then(|| f64::from(right).atan2(f64::from(forward)))
}

/// Turns an angle in the game's own steps. It never ends up at 0, which emulators take for "no
/// angle", and stays a little off the step so that cutting off the rest can't change it.
pub fn rotate(w: f64, delta: f64) -> f64 {
    let steps = |angle: f64| (angle / UNIT + 0.5).floor() as i64;
    let mut units = (steps(w) + steps(delta) + 32768).rem_euclid(65536) - 32768;
    if units == 0 {
        units = 2;
    }
    (units as f64 + units.signum() as f64 * 0.125) * UNIT
}

/// Whether any switch needs to know which keys are held.
#[cfg(feature = "mod")]
pub fn needs_input(skills: &Value) -> bool {
    skills["leap"]["wasd"] == true || skills["parry"]["wasd"] == true || skills["roll"]["default_back"] == true
}

/// How far to turn a skill. `keys` is what is held, if that is known.
pub fn delta(skill: &str, options: &Value, keys: Option<u8>) -> Option<f64> {
    let back = options["default_back"] == true;
    if skill == "roll" {
        // The game already turned it to the held keys. Unknown keys aren't the same as no keys.
        return (back && keys == Some(0)).then_some(PI);
    }
    if options["wasd"] == true {
        if let Some(delta) = offset(keys?) {
            return Some(delta);
        }
    }
    back.then_some(PI)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_give_eight_directions() {
        let degrees = |mask| offset(mask).map(|angle: f64| angle.to_degrees().round() as i32);
        for (mask, angle) in [(W, 0), (S, 180), (A, -90), (D, 90), (W | D, 45), (W | A, -45), (S | D, 135), (S | A, -135), (W | A | D, 0)] {
            assert_eq!(degrees(mask), Some(angle), "{mask}");
        }
        assert_eq!((degrees(0), degrees(W | S), degrees(A | D), degrees(15)), (None, None, None, None));
    }

    #[test]
    fn a_turned_angle_survives_the_trip_and_is_never_zero() {
        for from in (-32768..32768).step_by(7) {
            for turn in [0., PI, PI / 2., -PI / 4.] {
                let turned = rotate(from as f64 * UNIT, turn);
                let sent = (turned / UNIT).trunc();
                let wanted = (from + (turn / UNIT).round() as i64 + 32768).rem_euclid(65536) - 32768;
                assert_eq!(sent as i64, if wanted == 0 { 2 } else { wanted });
                assert_ne!(sent, 0.);
            }
        }
    }

    #[test]
    fn each_skill_follows_its_own_switches() {
        let leap = |wasd: bool, back: bool, keys| delta("leap", &json!({"wasd":wasd,"default_back":back}), keys);
        assert_eq!(leap(true, false, Some(D)), Some(PI / 2.));
        assert_eq!((leap(true, false, Some(0)), leap(true, true, Some(0))), (None, Some(PI)));
        assert_eq!((leap(true, true, None), leap(false, true, None), leap(false, false, Some(S))), (None, Some(PI), None));
        let roll = |back: bool, keys| delta("roll", &json!({"default_back":back}), keys);
        assert_eq!((roll(true, Some(0)), roll(true, Some(A | D)), roll(true, None), roll(false, Some(0))), (Some(PI), None, None, None));
        assert_eq!(delta("parry", &json!({"wasd":true}), Some(0)), None);
    }
}
