use super::*;
use toolbox_native::ngsp::{is_off, skills, CLASSES, ID, SKILLS_OFF};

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
    /// The class whose skills are shown.
    fn ngsp_class(&self) -> &'static str {
        let selected = self.selected_class.as_deref();
        CLASSES.into_iter().find(|class| Some(*class) == selected).unwrap_or(CLASSES[0])
    }
    /// Lets NGSP play these skills, or leaves them to the server.
    fn switch_skills(&mut self, class: &'static str, changed: &[u32], on: bool, label: String, cx: &mut Context<Self>) {
        let off: Vec<u32> = skills(class)
            .into_iter()
            .map(|(skill, _)| skill)
            .filter(|skill| if changed.contains(skill) { !on } else { is_off(&self.data, class, *skill) })
            .collect();
        let mut all = self.data[SKILLS_OFF].as_object().cloned().unwrap_or_default();
        if off.is_empty() {
            all.remove(class);
        } else {
            all.insert(class.into(), off.into());
        }
        let all = Value::Object(all);
        if self.data[SKILLS_OFF] == all {
            return;
        }
        if let Some(data) = self.save(SKILLS_OFF, &label, |c| c.set_setting(ID, SKILLS_OFF, all), cx) {
            self.data = data;
        }
    }
    fn ngsp_skills(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let p = self.colors;
        let chosen = self.ngsp_class();
        let mut classes = self.fps_wrap();
        for class in CLASSES {
            let off = skills(class).iter().filter(|(skill, _)| is_off(&self.data, class, *skill)).count();
            let label = if off == 0 { class.to_owned() } else { format!("{class} ({off} off)") };
            classes = classes.child(self.push_button(
                format!("ngsp.class.{class}"),
                label,
                class == chosen,
                false,
                move |view, _| view.selected_class = Some(class.into()),
                cx,
            ));
        }
        let list = skills(chosen);
        let mut rows = div().flex().flex_col().gap(px(p.pick(6., 2.)));
        for three in list.chunks(3) {
            let mut row = div().flex().gap(px(28.));
            for column in 0..3 {
                let mut cell = div().flex_1().flex_basis(px(0.)).min_w_0().flex().items_center().gap(px(10.));
                if let Some(&(skill, name)) = three.get(column) {
                    let on = !is_off(&self.data, chosen, skill);
                    cell = cell
                        .child(div().flex_1().min_w_0().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(name))
                        .child(self.on_button(
                            format!("ngsp.skill.{chosen}.{skill}"),
                            on,
                            false,
                            move |view, cx| {
                                let label = format!("{name} is {}", if on { "off" } else { "on" });
                                view.switch_skills(chosen, &[skill], !on, label, cx);
                            },
                            cx,
                        ));
                }
                row = row.child(cell);
            }
            rows = rows.child(row);
        }
        let off = list.iter().filter(|(skill, _)| is_off(&self.data, chosen, *skill)).count();
        let mut all = self.fps_wrap();
        for (key, label, on, done) in
            [("ngsp.all.on", "Turn All On", true, off == 0), ("ngsp.all.off", "Turn All Off", false, off == list.len())]
        {
            all = all.child(self.push_button(
                key.into(),
                label.into(),
                false,
                done,
                move |view, cx| {
                    let every: Vec<_> = skills(chosen).into_iter().map(|(skill, _)| skill).collect();
                    let label = format!("All {chosen} skills are {}", if on { "on" } else { "off" });
                    view.switch_skills(chosen, &every, on, label, cx);
                },
                cx,
            ));
        }
        vec![
            self.fps_card("Skills for Each Class", "Pick a class, then choose which of its skills NGSP plays right away.")
                .child(classes)
                .into_any_element(),
            self.pot_card(false)
                .gap(px(10.))
                .py(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(p.pick(16., 17.)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("{chosen} Skills")),
                                )
                                .child(self.fps_small("A skill that is off waits for the server, as if NGSP was off. Turn one off if it acts up. It counts from your next press.")),
                        )
                        .child(all),
                )
                .child(rows)
                .children(self.pot_note(SKILLS_OFF, cx))
                .into_any_element(),
        ]
    }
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
        ];
        cards.extend(self.ngsp_skills(cx));
        cards.extend([
            self.fps_card("Warrior Combos", "Other classes aren't changed by this.")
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
        ]);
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

    /// Files from before the skill switches keep everything they have.
    #[cfg(feature = "ui-verify")]
    #[test]
    fn older_settings_files_can_turn_skills_off() -> anyhow::Result<()> {
        let old = json!({"enabled":false,"serverTimeout":225,"notifications":true,"warriorChainGuard":true});
        let mut page = page_test::Page::open_with("ngsp_100", "config.json", 2400., |file| Ok(std::fs::write(file, old.to_string())?))?;
        assert_eq!(page.saved(), old);
        page.click("ngsp.skill.Warrior.1");
        assert_eq!(page.error(), None);
        let saved = page.saved();
        assert_eq!(saved[SKILLS_OFF], json!({"Warrior":[1]}));
        for (key, value) in old.as_object().unwrap() {
            assert_eq!(&saved[key], value, "{key}");
        }
        page.close()
    }

    #[cfg(feature = "ui-verify")]
    #[test]
    fn every_class_has_a_switch_for_each_skill() -> anyhow::Result<()> {
        let mut page = page_test::Page::open("ngsp_100", 2000.)?;
        for class in CLASSES {
            page.click_saves_nothing(&format!("ngsp.class.{class}"));
            let list = skills(class);
            assert!(list.len() > 10, "{class}");
            for (skill, name) in &list {
                assert!(page.shows(&format!("ngsp.skill.{class}.{skill}")), "{class} {name}");
            }
            let first = list[0].0;
            let key = format!("ngsp.skill.{class}.{first}");
            page.click_changes(&key, |saved| saved[SKILLS_OFF][class] = json!([first]));
            page.click_changes(&key, |saved| { saved[SKILLS_OFF].as_object_mut().unwrap().remove(class); });
            page.click_saves_nothing("ngsp.all.on");
        }
        // One class doesn't change another.
        page.click("ngsp.all.off");
        page.click("ngsp.class.Lancer");
        page.click("ngsp.skill.Lancer.1");
        let every: Vec<_> = skills("Valkyrie").into_iter().map(|(skill, _)| skill).collect();
        assert_eq!(page.saved()[SKILLS_OFF], json!({"Lancer":[1],"Valkyrie":every}));
        page.click_saves_nothing("ngsp.class.Valkyrie");
        page.click_changes("ngsp.all.on", |saved| saved[SKILLS_OFF] = json!({"Lancer":[1]}));
        page.close()
    }

    #[cfg(feature = "ui-verify")]
    #[test]
    fn clicking_the_page_saves_every_setting() -> anyhow::Result<()> {
        let mut page = page_test::Page::open("ngsp_100", 2400.)?;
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
        let missing = page.missing(|key| dials.contains(&key) || key == SKILLS_OFF || [SWITCHES, SKILLS, POTIONS].concat().iter().any(|(name, ..)| *name == key));
        assert_eq!(missing, ["enabled", "warriorDiagnostics"]);
        page.close()
    }
}
