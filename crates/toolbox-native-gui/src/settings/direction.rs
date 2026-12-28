use super::*;
use toolbox_native::skill_direction::{option, ID, OPTIONS};

const LEAP: &[cards::Switch] = &[
    ("leap.wasd", "Leap Where You Hold W A S D", "Hold W, A, S or D before you use it. Two keys together go diagonal."),
    ("leap.default_back", "Leap Back Without a Key", "Goes backwards when you hold none of the keys. With the other switch off, it always goes backwards."),
];
const PARRY: &[cards::Switch] =
    &[("parry.wasd", "Parry Where You Hold W A S D", "Hold W, A, S or D before you use it. Without a key, it goes where the game sends it.")];
const ROLL: &[cards::Switch] =
    &[("roll.default_back", "Roll Back Without a Key", "Goes backwards when you hold none of the keys. With a key, the game already rolls that way.")];
pub(super) const SWITCHES: [&[cards::Switch]; 3] = [LEAP, PARRY, ROLL];
const INPUT: &str = "inputMode";
const INPUTS: [(&str, &str, &str); 2] = [("remote", "All Keys", "direction.remote"), ("physical", "This Keyboard Only", "direction.physical")];

pub(super) fn focus_keys() -> impl Iterator<Item = String> {
    OPTIONS.into_iter().map(str::to_owned)
}
pub(super) fn field<'a>(data: &'a Value, key: &str) -> Option<&'a Value> {
    option(data, key).or_else(|| data.get(key))
}
/// Whether this is one of the switches, which are saved deeper than other settings.
pub(super) fn is_option(id: &str, key: &str) -> bool {
    id == ID && OPTIONS.contains(&key)
}
pub(super) fn saved_label(key: &str) -> Option<&'static str> {
    (key == INPUT).then_some("Which Keys Count")
}

impl SettingsWindow {
    pub(super) fn direction_section(&self, on: bool, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut cards = Vec::new();
        if !on {
            cards.push(self.mod_off("Skill Direction Warrior is off. Turn it on in My Mods."));
        }
        for (title, switches) in ["Leaping Strike", "Cross Parry", "Evasive Roll"].into_iter().zip(SWITCHES) {
            let mut card = self.fps_card(title, "");
            for &(key, title, tip) in switches {
                let on = field(&self.data, key).is_some_and(|value| *value == true);
                card = card.child(self.switch_row(key, title, tip, on, cx)).children(self.pot_note(key, cx));
            }
            cards.push(card.into_any_element());
        }
        let mut buttons = div().flex().flex_shrink_0().gap(px(7.));
        for (value, name, key) in INPUTS {
            buttons = buttons.child(self.push_button(
                key.into(),
                name.into(),
                self.data[INPUT] == value,
                false,
                move |view, cx| {
                    view.persist(INPUT, Value::String(value.into()), cx);
                },
                cx,
            ));
        }
        cards.push(
            self.pot_card(false)
                .py(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(self.pot_text(
                            "Which Keys Count",
                            "Keep All Keys if you play over remote desktop, or if a program presses keys for you. This Keyboard Only ignores those.",
                        ))
                        .child(buttons),
                )
                .children(self.pot_note(INPUT, cx))
                .into_any_element(),
        );
        cards.push(self.play_card(
            "In the Toolbox chat channel, type \"sdw\" and one of these: \"on\" or \"off\" turns it on or off, \"status\" shows your settings, \"keys\" shows for 7 seconds which keys it sees.",
        ));
        cards
    }
}

#[cfg(all(test, feature = "ui-verify"))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clicking_the_page_saves_every_setting() -> anyhow::Result<()> {
        let mut page = page_test::Page::open(ID, 1400.)?;
        let start = page.saved();
        for (key, title, _) in SWITCHES.concat() {
            let (skill, name) = key.split_once('.').unwrap();
            let on = start["skills"][skill][name] == true;
            for on in [!on, on] {
                page.click_changes(key, |saved| saved["skills"][skill][name] = json!(on));
            }
            assert_eq!(field_label(ID, key), title);
        }
        page.click_saves("direction.physical", INPUT, json!("physical"));
        page.click_saves_nothing("direction.physical");
        page.click_saves("direction.remote", INPUT, json!("remote"));
        assert_eq!((page.saved(), page.error()), (start, None));
        // The On switch is in My Mods, and the log is only for finding mistakes.
        assert_eq!(page.missing(|key| key == INPUT || key == "skills"), ["debug", "enabled"]);
        page.close()
    }

    #[test]
    fn every_option_has_a_switch() {
        let mut shown = SWITCHES.concat().iter().map(|(key, ..)| *key).collect::<Vec<_>>();
        shown.sort_unstable();
        let mut all = OPTIONS;
        all.sort_unstable();
        assert_eq!(shown, all);
    }
}
