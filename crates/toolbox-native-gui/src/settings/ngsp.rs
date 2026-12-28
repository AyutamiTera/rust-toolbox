use super::*;

pub(super) const SWITCHES: &[cards::Switch] = &[
    (
        "advancedCooldowns",
        "On-Time Cooldowns",
        "Cooldowns end a little sooner on your screen, to make up for your ping.",
    ),
    (
        "advancedNpcsAttacks",
        "On-Time Monster Attacks",
        "Monsters attack and turn a little faster on your screen, to make up for your ping.",
    ),
    (
        "advancedProjectiles",
        "On-Time Projectiles",
        "Other players' arrows and shots fly a little faster, to make up for your ping.",
    ),
    (
        "notifications",
        "Missing Buff Reminders",
        "Tells you in chat when you are missing a buff in a dungeon fight, such as nostrum.",
    ),
];
pub(super) const SKILLS: &[cards::Switch] = &[
    (
        "warriorChainGuard",
        "Only Chained Skills",
        "Holds back Rain of Blows, Traverse Cut, Blade Draw, Scythe and Blade Frenzy when they would come out slow, without their chain.",
    ),
    (
        "warriorBladeRetry",
        "Single Blade Draw in Deadly Gamble",
        "Sends the fast Blade Draw to the server once, not again and again. Keep it on unless Blade Draw often doesn't come out.",
    ),
];
pub(super) const POTIONS: &[cards::Switch] = &[
    (
        "warriorItemQueue",
        "Potions Wait for Your Chain",
        "A potion used in Blade Waltz or right after a parry waits until the chain is over, so it can't break it.",
    ),
    (
        "warriorItemCancel",
        "Skip Them Instead",
        "Doesn't use the potion at all at such a moment. You press it again later.",
    ),
];

impl SettingsWindow {
    pub(super) fn ngsp_section(
        &self,
        on: bool,
        by_chat: bool,
        ping_remover: bool,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut cards = vec![
            self.switch_card(self.pot_card(false).py(px(12.)), SWITCHES, cx),
            self.dial_card(
                &camera::SERVER_WAIT,
                "If the server doesn't confirm your skill in this time, it stops on your screen. Go higher if your skills get cut off. More time is added for your ping automatically.",
                cx,
            )
            .py(px(12.))
            .children(self.pot_note(camera::SERVER_WAIT.key, cx))
            .into_any_element(),
            self.fps_card("Warrior Skills", "Other classes aren't changed by this.")
                .child(self.fps_switches(SKILLS, cx))
                .children(SKILLS.iter().filter_map(|(key, ..)| self.pot_note(key, cx)))
                .into_any_element(),
            self.fps_card("Warrior Potions", "For the best HP and MP potions, both elixirs and the Federation Supplies draught. Other items are never held back.")
                .child(self.fps_switches(POTIONS, cx))
                .children(POTIONS.iter().filter_map(|(key, ..)| self.pot_note(key, cx)))
                .into_any_element(),
            self.dial_card(&camera::WALTZ_WAIT, "A potion never waits longer than this in Blade Waltz.", cx)
                .py(px(12.))
                .children(self.pot_note(camera::WALTZ_WAIT.key, cx))
                .into_any_element(),
            self.dial_card(&camera::PARRY_WAIT, "A potion never waits longer than this after a parry.", cx)
                .py(px(12.))
                .children(self.pot_note(camera::PARRY_WAIT.key, cx))
                .into_any_element(),
            self.play_card("In the Toolbox chat channel, type \"ngsp off\" or \"ngsp on\" to turn NGSP off or on. Type \"ngping\" to see your ping. For Warriors, \"wch\", \"wbr\" and \"ngpot\" show how the switches above are doing."),
        ];
        if !on {
            cards.insert(0, self.mod_off(if by_chat {
                "NGSP is off. To turn it on, type \"ngsp on\" in the Toolbox chat channel, or stop Toolbox and use My Mods."
            } else if ping_remover {
                "NGSP is off. It can't be on together with Ping-Remover. Turn NGSP on in My Mods, and Ping-Remover turns off by itself. Emulator Swapper can do this for you."
            } else {
                "NGSP is off. Turn it on in My Mods."
            }));
        }
        cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wait_is_saved_as_a_whole_number_the_mod_accepts() {
        let key = camera::SERVER_WAIT.key;
        assert!(camera::dial("camera-control", key).is_none());
        let dial = camera::dial("ngsp_100", key).unwrap();
        for (typed, saved) in [("250", 250), (" 300 ms ", 300), ("300ms", 300), ("250.6", 251), ("50", 50), ("2000", 2000)] {
            let value = dial.parse(typed).unwrap();
            assert_eq!(value, json!(saved), "{typed}");
            assert!(value.is_u64(), "{typed}");
        }
        for typed in ["49", "2001", "-1", "fast", "NaN"] {
            assert!(dial.parse(typed).is_err(), "{typed}");
        }
    }

    #[cfg(feature = "ui-verify")]
    #[test]
    fn clicking_the_page_saves_every_setting() -> anyhow::Result<()> {
        let mut page = page_test::Page::open("ngsp_100", 1400.)?;
        page.click_switches(SWITCHES);
        page.click_switches(SKILLS);
        page.click_switches(POTIONS);
        // The last switch has the keyboard now. Each press flips it once.
        let last = POTIONS.last().unwrap().0;
        let on = page.saved()[last] == true;
        for on in [!on, on] {
            page.press_key("space");
            assert_eq!(page.saved()[last], on);
        }
        let wait = camera::SERVER_WAIT.key;
        page.click_saves("camera.serverTimeout.1", wait, json!(200));
        page.press_key("enter");
        assert_eq!(page.saved()[wait], json!(250), "One step for each press");
        page.click_saves("camera.serverTimeout.0", wait, json!(200));
        page.click_saves("camera.serverTimeout.0", wait, json!(150));
        page.click_saves("camera.serverTimeout.3", wait, json!(300));
        page.click_saves("camera.serverTimeout.2", wait, json!(150));
        page.enter(wait, "225");
        assert_eq!(page.saved()[wait], json!(225));
        page.enter(wait, "5000");
        assert_eq!(page.saved()[wait], json!(225));
        assert_eq!(page.error().as_deref(), Some("Type a number from 50 to 2000."));
        page.press_key("escape");
        assert_eq!(page.error(), None);
        for (dial, less) in [(&camera::WALTZ_WAIT, 1000), (&camera::PARRY_WAIT, 2100)] {
            page.click_saves(&format!("camera.{}.0", dial.key), dial.key, json!(less));
            page.click_saves(&format!("camera.{}.2", dial.key), dial.key, json!(less + 100));
        }
        // The page covers every setting. The mod's own On switch is in My Mods.
        // The diagnostics are only for finding mistakes: "ngdiag" in chat.
        let dials = [wait, camera::WALTZ_WAIT.key, camera::PARRY_WAIT.key];
        let missing = page.missing(|key| dials.contains(&key) || [SWITCHES, SKILLS, POTIONS].concat().iter().any(|(name, ..)| *name == key));
        assert_eq!(missing, ["enabled", "warriorDiagnostics"]);
        page.close()
    }
}
