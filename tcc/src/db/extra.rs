//! What TCC adds to the game's tables: its own effects and messages, corrected texts, and lists written into its code.
use super::*;
use crate::text::font;

/// `PassivityDatabase`: how many seconds a passive ability rests after it worked.
pub fn passivity_cooldown(id: u32) -> Option<u32> {
    match id {
        6001..=6004 | 6012 | 6013 | 6017 | 6018 | 15162 | 6040 | 6041 => Some(60),
        60029..=60032 => Some(120),
        13000..=13037 | 13040..=13077 | 13080..=13117 => Some(180),
        _ => None,
    }
}

/// Effects that are special without being a favourite.
pub(super) const SPECIAL: [u32; 3] = [10241024, 30082019, 11042024];
#[rustfmt::skip]
const EFFECTS: &[(u32, AbnormalityType, &str, &str, &str)] = &[
    (10241024, AbnormalityType::Special, "icon_items.bloodchipa_tex", "Foglio's aura", "Reduces your ping by $H_W_GOOD80$COLOR_END ms when one of $H_W_GOODFoglio$COLOR_END's characters is nearby.$BRDoes not stack with Skill prediction."),
    (30082019, AbnormalityType::Special, "icon_status.third_eye_ab", "Fear Inoculum", "New $H_W_GOODTool$COLOR_END album release provides the following effects:$BR - increases attack speed by $H_W_GOOD25%$COLOR_END $BR - increases skill damage by $H_W_GOOD100%$COLOR_END $BR - decreases skill cooldowns by $H_W_GOOD80%$COLOR_END $BR - increases drop rate in dungeons by $H_W_GOOD800%$COLOR_END $BR$BREffect only applies while Tool music is playing."),
    (10240001, AbnormalityType::Buff, "icon_status.yellowaura_tex", "Zona Terradrax", "Sei in <font color='#fcee49'>zona gialla</font>. $BRPuoi andare in dungeon che consentono il mantenimento della distanza minima di $H_W_GOODun metro$COLOR_END tra le persone. Permane l'obbligo di indossare Annihilation Mask o Dark Light Mask. $BR$BR<font color='#777777'>Questo è un friendly reminder per invitare le persone ad essere più responsabili. Se lo stai leggendo probabilmente stai già rimanendo a casa, bravo bimbo.</font>"),
    (10240002, AbnormalityType::Buff, "icon_status.orangeaura_tex", "Zona Ignidrax", "Sei in <font color='#ffa047'>zona arancione</font>. $BRSono consentiti gli spostamenti solo all'interno del proprio villaggio. Divieto di andare in $H_W_BADraid da 10$COLOR_END o più per evitare assembramenti. I merchant e gli speciality store sono aperti fino alle 21. $BR$BR<font color='#777777'>Questo è un friendly reminder per invitare le persone ad essere più responsabili. Se lo stai leggendo probabilmente stai già rimanendo a casa, bravo bimbo.</font>"),
    (10240003, AbnormalityType::Buff, "icon_status.redaura_tex", "Zona Umbradrax", "Sei in <font color='#f24141'>zona rossa</font>. $BRSono consentiti gli spostamenti solo per motivi di necessità. Si può andare in dungeon al massimo in $H_W_GOOD3 persone$COLOR_END. I merchant e gli speciality store restano chiusi, ma possono effettuare consegne a domicilio. $BR$BR<font color='#777777'>Questo è un friendly reminder per invitare le persone ad essere più responsabili. Se lo stai leggendo probabilmente stai già rimanendo a casa, bravo bimbo.</font>"),
    (11042024, AbnormalityType::Special, "icon_status.vault_boy_ab", "Rad-X", "Your resistance to radiation increases by $H_W_GOOD75%$COLOR_END."),
];
/// TCC's own effects, and texts that are wrong in the game's tables.
pub(super) fn abnormalities(all: &mut AbnormalityTable) {
    for &(id, kind, icon, name, tooltip) in EFFECTS {
        all.insert(id, Arc::new(Abnormality { id, name: name.into(), tooltip: tooltip.into(), icon: icon.into(), is_buff: true, is_show: true, infinity: true, kind,
            ..Abnormality::default() }));
    }
    all.mutate_entry(781066, |e| e.tooltip = e.tooltip.replace("60", "3"));
    all.mutate_entry(44300011, |e| e.tooltip = "Increases Physical and Magic Amplification by $H_W_GOOD250$COLOR_END per stack".into());
    all.mutate_entry(44300080, |e| e.tooltip = e.tooltip.replace("3s", "2s"));
    all.mutate_entry(91100400, |e| e.tooltip = "Reduces Endurance, Power and Movement Speed by $H_W_BAD4%$COLOR_END$BRReduces Attack Speed by $H_W_BAD3%$COLOR_END".into());
    all.mutate_entry(777034, |e| e.tooltip = "Boss HP 100%~30%$BR - Increases Physical and Magic Amplification by $H_W_GOOD7k$COLOR_END$BR - Reduces HP by $H_W_BAD3%$COLOR_END per 1s$BR$BRBoss HP 30%~0%$BR - Increases Physical and Magic Amplification by $H_W_GOOD7k$COLOR_END$BR - Reduces HP by $H_W_BAD2%$COLOR_END per 1s$BR - $H_W_BADCannot be cleansed$COLOR_END".into());
    // Corrupted Skynest's two, and Menma's one that isn't a buff.
    for id in [30260001, 30260002] { all.mutate_entry(id, |e| e.is_buff = true); }
    all.mutate_entry(98200379, |e| e.is_buff = false);
}
/// Items whose table entry lacks a cooldown or a name.
pub(super) fn items(all: &mut super::compact::ItemBuilder) {
    for (id, name, grade, cooldown, icon) in [
        (149644, "Harrowhold Rejuvenation Potion", RareGrade::Uncommon, 30, "icon_items.potion1_tex"),
        (139520, "Minify", RareGrade::Common, 3, "icon_items.icon_janggoe_item_tex_minus"),
    ] { all.push(id, grade, name, 0, cooldown, icon); }
}

const WORLD_BOSS: &str = "#fcb7ff";
const SUPERIOR: &str = "eebe00";
/// The game's text of a system message, with TCC's colours for world bosses.
pub(super) fn message_cow<'a>(name: &str, text: &'a str) -> std::borrow::Cow<'a, str> {
    let is_wb = matches!(name, "SMT_WORLDSPAWN_NOTIFY_SPAWN" | "SMT_WORLDSPAWN_NOTIFY_DESPAWN");
    if !is_wb && !text.contains("&#xA") {
        return std::borrow::Cow::Borrowed(text);
    }
    let text = text.replace("&#xA", "\n");
    if !is_wb {
        return std::borrow::Cow::Owned(text);
    }
    let marked = |what: &str| format!("</font><font color = '{WORLD_BOSS}'>{what}</font><font color = '#cccccc'>");
    let text = text.replace("<font color = '#ff3300'>{npcname}</font>", &marked("{npcname}")).replace("{RegionName}", &marked("{RegionName}"));
    std::borrow::Cow::Owned(format!("<font color='#cccccc'>{text}</font>"))
}
/// Messages the game doesn't have, for things TCC notices by itself (`AddCustom`).
pub(super) fn messages(all: &mut MessageTable) {
    for (from, to) in [("SMT_GUILD_MEMBER_LOGON_NO_MESSAGE", "TCC_PARTY_MEMBER_LOGON"), ("SMT_GUILD_MEMBER_LOGOUT", "TCC_PARTY_MEMBER_LOGOUT")] {
        if let Some(template) = all.get(from).map(|m| m.template.to_owned()) { all.insert(to.into(), SystemMessageData { template, channel: ChatChannel::GroupAlerts.id() }); }
    }
    let gray = |text: &str| font(text, "cccccc");
    for (name, crit, source) in [("TCC_DAMAGE_RECEIVED", false, true), ("TCC_DAMAGE_RECEIVED_CRIT", true, true), ("TCC_DAMAGE_RECEIVED_UNKNOWN", false, false),
        ("TCC_DAMAGE_RECEIVED_UNKNOWN_CRIT", true, false)] {
        let mut text = [gray("Received "), font("{Amount}", ""), gray(" ("), font("{Perc}", ""), gray(")")].concat();
        if crit { text += &font(" crit", &format!("ff{SUPERIOR}")); }
        text += &if source { [gray(" damage from "), font("{Source}", ""), gray(".")].concat() } else { gray(" damage.") };
        all.insert(name.into(), SystemMessageData { template: text, channel: ChatChannel::Damage.id() });
    }
    if let Some(enchant) = all.get("SMT_MAX_ENCHANT_SUCCEED").map(|m| m.to_owned_data()) {
        all.insert("SMT_MAX_ENCHANT_SUCCEED".into(), SystemMessageData { template: font(&enchant.template, "c8c8b6"), channel: enchant.channel });
    }
    let bomb = [font("{UserName}", "ff5555"), font(" used ", ""), font("{ItemName}", SUPERIOR), font(".", "")].concat();
    all.insert("TCC_MT_USER_THROW_BOMB".into(), SystemMessageData { template: bomb, channel: ChatChannel::Group.id() });
}
