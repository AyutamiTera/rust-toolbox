//! The menu that opens in a window of the game. Pressing a line runs its command.
const WHITE: &str = "#ffffff";
const GREEN: &str = "#f04ff1c";
const BLUE: &str = "#f004eff";
const YELLOW: &str = "#fdff00";
const LIGHT_RED: &str = "#FA8072";
const RED: &str = "#FF0000";
const RELOAD: &str = "#9966cc";

/// (empty lines before it, command, English, Russian, color)
const LINES: [(usize, &str, &str, &str, &str); 8] = [
    (6, "fuse 1", "Fuse common", "Слияние обычных", WHITE),
    (0, "fuse 2", "Fuse uncommon", "Слияние необычных", GREEN),
    (0, "fuse 3", "Fuse rare", "Слияние редких", BLUE),
    (4, "fuse collection", "Collection check on/off", "Проверка коллекции ВКЛ/ВЫКЛ", YELLOW),
    (0, "cardfusion register", "Register fragments", "Зарегистрировать фрагменты", GREEN),
    (4, "cardfusion stop", "Stop card operation", "Остановить операцию с картами", LIGHT_RED),
    (0, "fusestop", "Stop fusion", "Остановить слияние", RED),
    (6, "cardfusion reloadmenu", "Reload menu", "Обновить меню", RELOAD),
];

pub fn body(russian: bool) -> String {
    let title = if russian { "Слияние карт" } else { "Card Fusion" };
    let mut body = format!("<font color=\"#cccccc\" size=\"+22\">{title}</font><br>");
    for (gap, command, english, own, color) in LINES {
        body.push_str(&"<br>".repeat(gap));
        let name = if russian { own } else { english };
        body.push_str(&format!(
            "&nbsp;&nbsp;&nbsp;&nbsp;<a href=\"admincommand:/@{command};\"><font color=\"{color}\" size=\"+20\">[{name}]</font></a>"
        ));
    }
    body.push_str("<font size=\"+2\"><br><br></font>");
    body
}
