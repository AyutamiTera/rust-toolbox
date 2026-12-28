use super::*;

const MODE: &str = "mode";
const STANCE: &str = "stance";
/// (saved value, name, key)
const MODES: [(&str, &str, &str); 4] = [
    ("all", "Everyone", "auras.all"),
    ("self", "Only Me", "auras.self"),
    ("others", "Only Others", "auras.others"),
    ("off", "Nobody", "auras.off"),
];
const STANCES: [(&str, &str, &str); 2] = [("on", "Hide", "auras.stance.on"), ("off", "Show", "auras.stance.off")];

pub(super) fn saved_label(key: &str) -> Option<&'static str> {
    match key {
        MODE => Some("Hide the Glow On"),
        STANCE => Some("Defensive Stance"),
        _ => None,
    }
}

impl SettingsWindow {
    pub(super) fn auras_section(&self, on: bool, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut cards = Vec::new();
        if !on {
            cards.push(self.mod_off("No More Auras is off. Turn it on in My Mods."));
        } else if self.data[MODE] == "off" {
            cards.push(self.mod_off("It is set to Nobody, so every glow is shown."));
        }
        let choices: [(&'static str, &'static str, &[(&'static str, &'static str, &'static str)]); 2] = [
            (MODE, "Hides the glow of Hymn of Courage, War Drums and the Warrior's defensive stance on these players.", &MODES),
            (STANCE, "The glow of the Warrior's defensive stance. Choose Show to hide only the other two.", &STANCES),
        ];
        for (key, tip, values) in choices {
            let mut buttons = div().flex().flex_shrink_0().gap(px(7.));
            for &(value, name, button) in values {
                buttons = buttons.child(self.push_button(
                    button.into(),
                    name.into(),
                    self.data[key] == value,
                    false,
                    move |view, cx| {
                        view.persist(key, Value::String(value.into()), cx);
                    },
                    cx,
                ));
            }
            cards.push(
                self.pot_card(false)
                    .py(px(12.))
                    .child(div().flex().items_center().gap_4().child(self.pot_text(saved_label(key).unwrap_or(key), tip)).child(buttons))
                    .children(self.pot_note(key, cx))
                    .into_any_element(),
            );
        }
        cards.push(
            self.fps_card("Good to Know", "")
                .child(self.fps_small("The buffs still work. Only what you see changes, and only on your PC."))
                .child(self.fps_small("It rests while you fight. A glow that starts in a fight goes away after it."))
                .into_any_element(),
        );
        cards.push(self.play_card(
            "In the Toolbox chat channel, type \"auras\" and one of these: \"all\", \"self\", \"others\" or \"off\". Type \"auras stance on\" or \"auras stance off\" for the stance.",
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
        let mut page = page_test::Page::open("no-more-auras", 1400.)?;
        let start = page.saved();
        assert_eq!(start, json!({"mode":"all","stance":"on"}));
        for (key, values) in [(MODE, &MODES[..]), (STANCE, &STANCES[..])] {
            page.click_saves_nothing(values[0].2);
            for (value, _, button) in values.iter().rev() {
                page.click_saves(button, key, json!(value));
            }
        }
        assert_eq!((page.saved(), page.error()), (start, None));
        assert!(page.missing(|key| saved_label(key).is_some()).is_empty());
        let known = toolbox_native::no_more_auras::MODES.map(|(mode, _)| mode);
        assert_eq!(MODES.map(|(mode, ..)| mode), known);
        page.close()
    }
}
