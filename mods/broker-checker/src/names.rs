//! Reads the names and values of items and their options from the game's own texts.
//!
//! It knows the Russian texts, like the original. To add another language, put its words next to
//! the Russian ones: in `patterns!` for the options and families, and in `KINDS` for the items.
use crate::{Stat, VARIANTS};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a pattern of our own")
}
macro_rules! patterns {
    ($($name:ident = $pattern:expr;)*) => { $(static $name: LazyLock<Regex> = LazyLock::new(|| regex($pattern));)* };
}
patterns! {
    BREAK = r"(?i)<br\s*/?>|\$BR";
    TAG = r"<[^>]+>";
    COLOR = r#"(?i)^\s*<font\b[^>]*?\bcolor\s*=\s*["']?(#[\da-f]{6})["'\s>]"#;
    BRACKETS = r"^\[([^\]]+)\]";
    PERCENT = r"\$value\s*%";
    VALUE = r"\$value\s*%?";
    SPACES = r"\s+";
    // "Крит. урон повышается на $value"
    CHANGES = r"(?i)(?:повышается|повышаются|увеличивается|увеличиваются|снижается|снижаются)\s+на\s+|\$value";
    CRIT_TAKEN = r"(?i)меньше урона от критических ударов";
    YOU = r"(?i)^Вы получаете$";
    MAGICAL = r"(?i)(?:^|[^а-яёa-z])магическ(?:ий|ое|ая|ие|ого|ой|их|ую|ому|им|ими|ом)(?:$|[^а-яёa-z])";
    HEROIC = r"(?i)(?:^|[^а-яёa-z])героическ(?:ий|ое|ая|ие|ого|ой|их|ую|ому|им|ими|ом)(?:$|[^а-яёa-z])";
}

fn text(row: &Value, key: &str) -> String {
    match &row[key] {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}
fn clean(tooltip: &str) -> String {
    let lines = BREAK.replace_all(tooltip, "\n");
    TAG.replace_all(&lines, "").replace("&nbsp;", " ").trim().to_owned()
}
/// The color of an option's rank. The second rank has none in the texts: it is the usual green.
pub fn rank_color(text_row: &Value) -> String {
    let tooltip = text(text_row, "tooltip");
    match COLOR.captures(&tooltip) {
        Some(color) => color[1].to_uppercase(),
        None if tooltip.is_empty() => String::new(),
        None => "#58BB36".into(),
    }
}
/// The name of the support effect, like "Hymn of Courage III".
pub fn effect(text_row: &Value) -> String {
    let text = clean(&text(text_row, "tooltip"));
    let title = text.lines().next().unwrap_or("").trim();
    let name = BRACKETS.captures(title).map_or(title, |name| name.get(1).unwrap().as_str());
    if name.contains('$') { String::new() } else { name.to_owned() }
}
pub fn stat(text_row: &Value, passive: &Value) -> Option<Stat> {
    let tooltip = clean(&text(text_row, "tooltip"));
    let mut value: f64 = text(passive, "value").replace(',', ".").trim().parse().ok().filter(|value: &f64| value.is_finite())?;
    if tooltip.is_empty() {
        return None;
    }
    let factor = text(passive, "method").trim().parse() == Ok(3.);
    let percent = factor || PERCENT.is_match(&tooltip);
    if factor {
        value = ((value - 1.) * 100. * 1e6).round() / 1e6;
    }
    let name = if CRIT_TAKEN.is_match(&tooltip) {
        value = value.abs();
        "Снижение крит. урона".into()
    } else {
        let name = CHANGES.split(&tooltip).next().unwrap_or("").trim();
        if name.chars().count() < 2 || YOU.is_match(name) {
            let rest = VALUE.replace_all(&tooltip, "");
            let rest = SPACES.replace_all(&rest, " ");
            rest.strip_suffix('.').unwrap_or(&rest).trim().to_owned()
        } else {
            name.to_owned()
        }
    };
    (!name.is_empty()).then(|| Stat { name: if percent { format!("{name}, %") } else { name }, value, color: rank_color(text_row) })
}

/// Parts of an item's name in small letters, what it is called here, and where it is worn.
const KINDS: [(&[&str], &str); 22] = [
    (&["парные клинки"], "Парные клинки"),
    (&["двуручный меч"], "Двуручный меч"),
    (&["копьё", "копье"], "Копьё"),
    (&["топор"], "Топор"),
    (&["диск"], "Диск"),
    (&["лук"], "Лук"),
    (&["посох"], "Посох"),
    (&["жезл"], "Жезл"),
    (&["мегапуш"], "Мегапушка"),
    (&["силовые кулак"], "Силовые кулаки"),
    (&["сюрикен"], "Сюрикен"),
    (&["глеф"], "Глефа"),
    (&["косы"], "Косы"),
    (&["рукавиц"], "Рукавицы"),
    (&["понож"], "Поножи"),
    (&["перчатк"], "Перчатки"),
    (&["сапог"], "Сапоги"),
    (&["кирас"], "Кираса"),
    (&["манти"], "Мантия"),
    (&["наруч"], "Наручи"),
    (&["башмак"], "Башмаки"),
    (&["доспех"], "Доспех"),
];
/// The same by the name of the list at the broker, for clients in other languages.
const CATEGORIES: [(&str, &str); 22] = [
    ("dual", "Парные клинки"),
    ("twohand", "Двуручный меч"),
    ("lance", "Копьё"),
    ("axe", "Топор"),
    ("circle", "Диск"),
    ("bow", "Лук"),
    ("staff", "Посох"),
    ("rod", "Жезл"),
    ("blaster", "Мегапушка"),
    ("gauntlet", "Силовые кулаки"),
    ("shuriken", "Сюрикен"),
    ("glaive", "Глефа"),
    ("chain", "Косы"),
    ("handmail", "Рукавицы"),
    ("feetmail", "Поножи"),
    ("handleather", "Перчатки"),
    ("feetleather", "Сапоги"),
    ("bodyleather", "Кираса"),
    ("bodyrobe", "Мантия"),
    ("handrobe", "Наручи"),
    ("feetrobe", "Башмаки"),
    ("bodymail", "Доспех"),
];
pub fn kind(name: &str, category: &str) -> String {
    let low = name.to_lowercase();
    // The names of the places have to be whole words: "bow" isn't in "elbow".
    let has = |part: &str| low.match_indices(part).any(|(at, _)| !part.is_ascii() || !low[..at].ends_with(|letter: char| letter.is_ascii_alphabetic()));
    if let Some((_, kind)) = KINDS.iter().find(|(parts, _)| parts.iter().any(|part| has(part))) {
        return (*kind).into();
    }
    let code = category.to_lowercase();
    let known = CATEGORIES.iter().find(|(known, _)| *known == code).map(|(_, kind)| *kind);
    known.unwrap_or(if category.is_empty() { name } else { category }).to_owned()
}
/// Which of the four lists an item belongs to, or nothing.
pub fn group(name: &str, combat_type: &str) -> &'static str {
    if combat_type == "EQUIP_WEAPON" {
        return "Weapon";
    }
    let Some(part) = combat_type.strip_prefix("EQUIP_ARMOR") else { return "" };
    let part = part.strip_prefix('_').unwrap_or("");
    let is = |starts: &[&str]| starts.iter().any(|start| part.starts_with(start));
    if is(&["BODY", "CHEST", "TORSO", "UPPER"]) {
        return "Chest";
    }
    if is(&["ARM", "HAND", "GLOVE"]) {
        return "Hands";
    }
    if is(&["LEG", "FOOT", "FEET", "BOOT", "LOWER"]) {
        return "Feet";
    }
    match kind(name, "").as_str() {
        "Кираса" | "Мантия" | "Доспех" => "Chest",
        "Перчатки" | "Наручи" | "Рукавицы" => "Hands",
        "Сапоги" | "Башмаки" | "Поножи" => "Feet",
        _ => "",
    }
}
/// The item's family, which has nothing to do with how rare it is.
pub fn variant(name: &str) -> &'static str {
    let name = TAG.replace_all(name, "");
    let at = |pattern: &Regex| pattern.find(&name).map(|found| found.start());
    match (at(&MAGICAL), at(&HEROIC)) {
        (Some(magical), Some(heroic)) if heroic < magical => VARIANTS[1],
        (Some(_), _) => VARIANTS[0],
        (None, Some(_)) => VARIANTS[1],
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(tooltip: &str, value: &str, method: u32) -> (String, f64, String) {
        let stat = stat(&json!({"tooltip":tooltip}), &json!({"value":value,"method":method})).unwrap();
        (stat.name, stat.value, stat.color)
    }

    #[test]
    fn options_are_read_like_in_the_original() {
        let blue = "<font color = '#00BFFF'>";
        assert_eq!(
            read(&format!("{blue}Физический урон повышается на $value.</font>"), "5271", 1),
            ("Физический урон".into(), 5271., "#00BFFF".into())
        );
        assert_eq!(read("Скорость увеличивается на $value.", "1,05", 3), ("Скорость, %".into(), 5., "#58BB36".into()));
        assert_eq!(read("Вы получаете на $value% меньше урона от критических ударов.", "-0.1", 1), ("Снижение крит. урона, %".into(), 0.1, "#58BB36".into()));
        assert_eq!(read("+$value к урону по монстрам", "12", 1).0, "+к урону по монстрам");
        assert_eq!(read("Augmente la puissance de $value.", "2", 1).0, "Augmente la puissance de");
        assert!(stat(&json!({"tooltip":""}), &json!({"value":1})).is_none());
        assert!(stat(&json!({"tooltip":"Power $value"}), &json!({"value":"much"})).is_none());
        assert!(stat(&json!({"tooltip":"Power $value"}), &Value::Null).is_none());
    }

    #[test]
    fn effects_have_a_name_and_a_color() {
        let hymn = json!({"tooltip":"<font color = '#00BFFF'>[Hymn of Courage III]</font><font color = '#cccccc'>$BR- More $value</font>"});
        assert_eq!((effect(&hymn), rank_color(&hymn)), ("Hymn of Courage III".into(), "#00BFFF".into()));
        assert_eq!(effect(&json!({"tooltip":"More Power by $value"})), "");
        assert_eq!((effect(&Value::Null), rank_color(&Value::Null)), (String::new(), String::new()));
    }

    #[test]
    fn items_are_sorted_into_kinds_and_families() {
        for (name, code, expected) in [
            ("Героические парные клинки Махтнана (мифические)", "dual", ("Парные клинки", "Героические")),
            ("Магические перчатки Махтнана", "handLeather", ("Перчатки", "Магические")),
            ("Occult Mahtnan Shuriken (Mythical)", "shuriken", ("Сюрикен", "")),
            ("Героический лук Махтнана", "", ("Лук", "Героические")),
            ("Elbow Guard", "handMail", ("Рукавицы", "")),
            ("Geheimnisvolle Klinge", "twohand", ("Двуручный меч", "")),
            ("Перчатки теней (физ)", "", ("Перчатки", "")),
            ("Something", "newKind", ("newKind", "")),
            ("Something", "", ("Something", "")),
        ] {
            assert_eq!((kind(name, code).as_str(), variant(name)), expected, "{name}");
        }
        for (name, code, expected) in [
            ("", "EQUIP_WEAPON", "Weapon"),
            ("", "EQUIP_ARMOR_ARM", "Hands"),
            ("", "EQUIP_ARMOR_BODY", "Chest"),
            ("", "EQUIP_ARMOR_LEG", "Feet"),
            ("Льняная мантия", "EQUIP_ARMOR", "Chest"),
            ("Ring", "EQUIP_ACCESSORY", ""),
        ] {
            assert_eq!(group(name, code), expected, "{name} {code}");
        }
    }
}
