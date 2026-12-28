use super::*;

const OPEN: &str = "checker.open";

impl SettingsWindow {
    pub(super) fn checker_section(&self, on: bool, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut cards = Vec::new();
        if !on {
            cards.push(self.mod_off("Broker Checker is off. Turn it on in My Mods."));
        }
        let open = self.main_button(
            OPEN,
            "Open Window",
            false,
            |view, _| {
                let opened = view.controller.lock().is_ok_and(|controller| controller.open_broker_checker());
                view.error = (!opened).then(|| (OPEN.into(), "Turn the mod on and start TERA first".into()));
            },
            cx,
        );
        let note = self.error.as_ref().filter(|(key, _)| key == OPEN).map(|(_, message)| {
            div().small(self.colors).text_color(rgb(self.colors.error())).child(format!("{message}."))
        });
        cards.push(
            self.pot_card(false)
                .py(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(self.pot_text("Its Own Window", "Everything is set there. It opens over the game, and remembers what you looked for."))
                        .child(open),
                )
                .children(note)
                .into_any_element(),
        );
        let mut steps = self.fps_card("How to Use It", "");
        for step in [
            "1. Open the broker in the game and search for weapons or armor.",
            "2. Open the window and press Scan all pages. Leave the broker open while it reads.",
            "3. Pick the effect and the stats you want. Only the listings that fit stay.",
            "4. Press a listing's page number to show that page at the broker. Check the item there before you buy it.",
        ] {
            steps = steps.child(self.fps_small(step));
        }
        cards.push(steps.child(self.fps_small("It only looks. It never buys anything.")).into_any_element());
        cards.push(self.play_card(
            "In the Toolbox chat channel, type \"bc\" to open the window. \"bc scan\" reads all pages, \"bc stop\" stops, and \"bc clear\" empties the list.",
        ));
        cards
    }
}

#[cfg(all(test, feature = "ui-verify"))]
mod tests {
    use super::*;

    #[test]
    fn the_page_says_what_is_missing_when_the_window_cannot_open() -> anyhow::Result<()> {
        let mut page = page_test::Page::open("broker-checker", 1400.)?;
        page.click_saves_nothing(OPEN);
        assert_eq!(page.error().as_deref(), Some("Turn the mod on and start TERA first"));
        page.close()
    }
}
