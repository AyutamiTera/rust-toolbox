//! Reading the tables. They are big, so the largest are streamed line by line into compact
//! slab-backed tables; whatever is missing or broken is left out and reported, and the rest still works.
use super::{
    compact::{
        AbnormalityBuilder, ItemBuilder, MessageBuilder, MonsterBuilder, SkillBuilder, TextPool,
    },
    *,
};
use std::{
    borrow::Cow,
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

/// One folder of tables in one language.
struct Source<'a> { folder: &'a Path, language: &'a str }
type Loaded<T> = (T, Vec<String>);

impl Db {
    /// Read every table of a language from `folder` (`<table>/<table>-<language>.<ext>`). Takes a moment: not for the packet thread.
    /// The second part says what is missing or broken, for the log.
    pub fn load(folder: &Path, language: &str) -> (Db, Vec<String>) {
        let source = &Source { folder, language };
        let mut db = Db { language: language.into(), folder: folder.into(), ..Db::default() };
        let mut problems = vec![];
        macro_rules! put { ($table:expr => $field:ident) => {{
            let (table, found) = $table;
            db.$field = table;
            problems.extend(found);
        }} }
        // Load tables sequentially so raw XML/TSV files and XML DOMs are dropped between
        // tables instead of peaking simultaneously across 5 worker threads.
        put!(source.map() => worlds);
        put!(source.dungeons() => dungeons);
        put!(source.item_exp() => item_exp);
        put!(source.names("regions") => regions);
        put!(source.names("social") => social);
        put!(source.names("guild_quests") => guild_quests);
        put!(source.names("acc_benefits") => benefits);
        put!(source.names("achi_grade") => achievement_grades);
        put!(source.servers() => servers);
        put!(source.abnormalities() => abnormalities);
        put!(source.items() => items);
        let ((monsters, zones, overrides), found) = source.monsters();
        (db.monsters, db.zones, db.overrides) = (monsters, zones, CowTable::new(overrides));
        problems.extend(found);
        put!(source.skills() => skills);
        put!(source.names("quests") => quests);
        put!(source.messages() => messages);
        let ((achievements, achievement_names), found) = source.achievements();
        (db.achievements, db.achievement_names) =
            (CowTable::new(achievements), CowTable::new(achievement_names));
        problems.extend(found);
        db.shrink_to_fit();
        (db, problems)
    }
}
fn number<T: std::str::FromStr>(text: &str) -> Option<T> { text.trim().parse().ok() }
/// `bool.Parse`.
fn truth(text: &str) -> Option<bool> { let text = text.trim(); if text.eq_ignore_ascii_case("true") { Some(true) } else { text.eq_ignore_ascii_case("false").then_some(false) } }
fn attribute<T: std::str::FromStr>(node: roxmltree::Node, name: &str) -> Option<T> { number(node.attribute(name)?) }
fn elements<'a, 'i: 'a>(node: roxmltree::Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> { node.descendants().filter(move |n| n.has_tag_name(name)) }

impl Source<'_> {
    fn path(&self, table: &str, extension: &str) -> String { update::table_path(table, self.language, extension) }
    fn read(&self, relative: &str) -> Result<String, String> {
        let bytes = std::fs::read(self.folder.join(relative)).map_err(|error| format!("{relative}: {error}"))?;
        Ok(String::from_utf8(bytes).unwrap_or_else(|broken| String::from_utf8_lossy(broken.as_bytes()).into_owned()))
    }
    /// Stream a table line by line without loading the whole file into memory; `row` says `None` for a line it can't use.
    fn rows(&self, relative: &str, separator: char, mut row: impl FnMut(&[&str]) -> Option<()>) -> Vec<String> {
        let file = match File::open(self.folder.join(relative)) {
            Ok(file) => file,
            Err(error) => return vec![format!("{relative}: {error}")],
        };
        let mut reader = BufReader::with_capacity(64 * 1024, file);
        let mut raw = Vec::with_capacity(512);
        let (mut broken, mut first, mut index) = (0usize, 0usize, 0usize);
        loop {
            raw.clear();
            let read = match reader.read_until(b'\n', &mut raw) {
                Ok(n) => n,
                Err(error) => return vec![format!("{relative}: {error}")],
            };
            if read == 0 {
                break;
            }
            if raw.last() == Some(&b'\n') {
                raw.pop();
            }
            if raw.last() == Some(&b'\r') {
                raw.pop();
            }
            let slice = if index == 0 && raw.starts_with(b"\xef\xbb\xbf") {
                &raw[3..]
            } else {
                &raw[..]
            };
            let line: Cow<'_, str> = match std::str::from_utf8(slice) {
                Ok(s) => Cow::Borrowed(s),
                Err(_) => String::from_utf8_lossy(slice),
            };
            if !line.trim().is_empty() {
                let mut stack = [""; 24];
                let mut count = 0usize;
                let mut overflow: Option<Vec<&str>> = None;
                for part in line.split(separator) {
                    if let Some(vec) = &mut overflow {
                        vec.push(part);
                    } else if count < stack.len() {
                        stack[count] = part;
                        count += 1;
                    } else {
                        let mut vec = Vec::with_capacity(32);
                        vec.extend_from_slice(&stack);
                        vec.push(part);
                        overflow = Some(vec);
                    }
                }
                let ok = match &overflow {
                    Some(vec) => row(vec.as_slice()),
                    None => row(&stack[..count]),
                };
                if ok.is_none() {
                    broken += 1;
                    if broken == 1 {
                        first = index + 1;
                    }
                }
            }
            index += 1;
        }
        if broken == 0 { vec![] } else { vec![format!("{relative}: {broken} lines can't be read, the first is line {first}")] }
    }
    fn table(&self, table: &str, row: impl FnMut(&[&str]) -> Option<()>) -> Vec<String> { self.rows(&self.path(table, "tsv"), '\t', row) }
    fn xml(&self, relative: &str, read: impl FnOnce(roxmltree::Node)) -> Vec<String> {
        let text = match self.read(relative) { Ok(text) => text, Err(problem) => return vec![problem] };
        let body = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let document = roxmltree::Document::parse(body);
        match document { Ok(document) => { read(document.root()); vec![] } Err(error) => vec![format!("{relative}: {error}")] }
    }

    /// Tables that are only a number and a name.
    fn names(&self, table: &str) -> Loaded<NameTable> {
        let mut rows = Vec::new();
        let mut pool = TextPool::default();
        let problems = self.table(table, |s| {
            let id = number(s[0])?;
            let (off, len) = pool.push(s.get(1)?);
            rows.push((id, off, len));
            Some(())
        });
        (NameTable::from_rows(rows, pool), problems)
    }
    fn abnormalities(&self) -> Loaded<AbnormalityTable> {
        let mut builder = AbnormalityBuilder::new();
        let problems = self.table("hotdot", |s| {
            if s.len() < 15 { return None; }
            let id = number(s[0])?;
            let is_buff = truth(s[3])?;
            let kind = AbnormalityType::from_name(s[2])?;
            let is_shield = s[1].contains("Absorb");
            let shield_size = if is_shield { number::<f64>(s[7])? as u32 } else { 0 };
            let is_show = truth(s[14])?;
            builder.push(
                id,
                s[8],
                s[11],
                s[13],
                is_buff,
                is_show,
                s[5] == "0",
                kind,
                shield_size,
                is_shield,
            );
            Some(())
        });
        let mut table = builder.finish();
        extra::abnormalities(&mut table);
        (table, problems)
    }
    fn items(&self) -> Loaded<ItemTable> {
        let mut builder = ItemBuilder::new();
        let problems = self.table("items", |s| {
            // The column with the experience id is gone in newer tables.
            let (exp_id, rest) = if s.len() == 6 { (number(s[3])?, &s[4..]) } else { (0, s.get(3..)?) };
            let id = number(s[0])?;
            builder.push(
                id,
                RareGrade::from_i32(number(s[1])?).unwrap_or(RareGrade::Common),
                s[2],
                exp_id,
                number(rest.first()?)?,
                rest.get(1)?,
            );
            Some(())
        });
        extra::items(&mut builder);
        (builder.finish(), problems)
    }
    fn skills(&self) -> Loaded<SkillTable> {
        let mut builder = SkillBuilder::new();
        let problems = self.table("skills", |s| {
            if s.len() < 8 { return None; }
            let (id, class) = (number(s[0])?, Class::from_name(s[3])?);
            builder.push(id, class, s[4], s[6], s[7]);
            Some(())
        });
        (builder.finish(), problems)
    }
    fn monsters(&self) -> Loaded<(MonsterTable, NameTable, BTreeMap<(u32, u32), Override>)> {
        let mut builder = MonsterBuilder::new();
        let mut zone_rows = Vec::new();
        let mut zone_pool = TextPool::default();
        let mut overrides = BTreeMap::new();
        let mut problems = self.xml(&self.path("monsters", "xml"), |root| for node in elements(root, "Zone") {
            let (Some(zone), Some(name)) = (attribute(node, "id"), node.attribute("name").filter(|name| !name.is_empty())) else { continue };
            let (off, len) = zone_pool.push(name);
            zone_rows.push((zone, off, len));
            for node in elements(node, "Monster") {
                let Some(template) = attribute(node, "id") else { continue };
                builder.push(
                    zone,
                    template,
                    node.attribute("name").unwrap_or("Unknown"),
                    attribute(node, "hp").unwrap_or(0),
                    node.attribute("isBoss") == Some("True"),
                    false,
                    attribute(node, "speciesId").and_then(Species::from_i32).unwrap_or(Species::Unknown),
                );
            }
        });
        let mut monsters = builder.finish();
        problems.extend(self.xml(update::MONSTER_OVERRIDE, |root| for zone in elements(root, "Zone") {
            for node in elements(zone, "Monster") {
                let (Some(zone), Some(template)) = (attribute(zone, "id"), attribute(node, "id")) else { continue };
                let flag = |name| node.attribute(name).and_then(truth);
                let entry = Override { is_boss: flag("isBoss"), is_hidden: flag("isHidden"),
                    other: node.attributes().filter(|a| !matches!(a.name(), "id" | "isBoss" | "isHidden")).map(|a| (a.name().into(), a.value().into())).collect() };
                // Like TCC, only change monsters the language has; the others stay in the file.
                monsters.apply_load_override((zone, template), entry.is_boss, entry.is_hidden, node.attribute("name"));
                overrides.insert((zone, template), entry);
            }
        }));
        ((monsters, NameTable::from_rows(zone_rows, zone_pool), overrides), problems)
    }
    fn map(&self) -> Loaded<CowTable<BTreeMap<u32, World>>> {
        let mut worlds = BTreeMap::new();
        fn id(node: roxmltree::Node, name: &str) -> u32 { attribute(node, name).unwrap_or(0) }
        fn size(node: roxmltree::Node, name: &str) -> f64 { attribute(node, name).unwrap_or(0.) }
        let problems = self.xml(&self.path("world_map", "xml"), |root| for node in elements(root, "World") {
            let mut world = World { id: id(node, "id"), name_id: id(node, "nameId"), guards: BTreeMap::new() };
            for node in elements(node, "Guard") {
                let sections = elements(node, "Section").map(|s| (id(s, "id"), Section { id: id(s, "id"), name_id: id(s, "nameId"), map: s.attribute("mapId").unwrap_or("").into(),
                    is_dungeon: s.attribute("type") == Some("dungeon"), top: size(s, "top"), left: size(s, "left"), width: size(s, "width"), height: size(s, "height") }));
                world.guards.insert(id(node, "id"), Guard { id: id(node, "id"), name_id: id(node, "nameId"), continent: id(node, "continentId"), sections: sections.collect() });
            }
            worlds.insert(world.id, world);
        });
        (CowTable::new(worlds), problems)
    }
    fn dungeons(&self) -> Loaded<CowTable<BTreeMap<u32, Dungeon>>> {
        let mut all = BTreeMap::new();
        let mut problems = self.table("dungeons", |s| {
            let id = number(s[0])?;
            // Not every language has the costs yet.
            all.insert(id, Dungeon { cost: s.get(2).and_then(|cost| number(cost)).unwrap_or(0), ..Dungeon::new(id, s.get(1)?) });
            Some(())
        });
        // The player's own list counts once there is one; it is written with the first change.
        let list = if self.folder.join(update::DUNGEON_LIST).exists() { update::DUNGEON_LIST } else { update::DEFAULT_DUNGEON_LIST };
        problems.extend(self.rows(list, '\t', |s| {
            if s[0].starts_with('#') { return Some(()); }
            if s.len() < 6 { return None; }
            let Some(dungeon) = all.get_mut(&number(s[0])?) else { return Some(()) };
            (dungeon.doubles_on_elite, dungeon.index) = (truth(s[4])?, number(s[5])?);
            (dungeon.show, dungeon.has_def, dungeon.short_name) = (true, true, s[1].into());
            dungeon.reset_mode = if s.get(6).is_some_and(|mode| mode.trim() == "Weekly") { ResetMode::Weekly } else { ResetMode::Daily };
            if let Some(runs) = number::<i16>(s[2]) { dungeon.max_base_runs = runs.into(); }
            if let Some(level) = number(s[3]) { dungeon.item_level = level; }
            Some(())
        }));
        problems.extend(self.rows(update::SECTION_IMAGES, '\t', |s| {
            if let Some(dungeon) = all.get_mut(&number(s.get(2)?)?) { dungeon.icon = (*s.get(3)?).into(); }
            Some(())
        }));
        (CowTable::new(all), problems)
    }
    fn item_exp(&self) -> Loaded<CowTable<FastHashMap<u32, FastHashMap<i32, i32>>>> {
        let mut all = FastHashMap::default();
        let problems = self.xml(&self.path("equip_exp", "xml"), |root| for node in elements(root, "EquipmentExp") {
            let steps = elements(node, "Exp").filter_map(|exp| Some((attribute(exp, "enchantStep")?, attribute(exp, "maxExp")?))).collect();
            if let Some(id) = attribute(node, "id") { all.insert(id, steps); }
        });
        (CowTable::new(all), problems)
    }
    fn messages(&self) -> Loaded<MessageTable> {
        let mut builder = MessageBuilder::new();
        let problems = self.table("sys_msg", |s| {
            let name = *s.get(1)?;
            let raw_tpl = *s.get(2)?;
            let channel = number(s[0])?;
            let tpl = extra::message_cow(name, raw_tpl);
            builder.push(name, &tpl, channel);
            Some(())
        });
        let mut table = builder.finish();
        extra::messages(&mut table);
        (table, problems)
    }
    fn achievements(&self) -> Loaded<(FastHashMap<u32, (u32, String)>, FastHashMap<u32, u32>)> {
        let (mut all, mut names) = (FastHashMap::default(), FastHashMap::default());
        let problems = self.table("achievements", |s| {
            let (id, name_id) = (number(s[0])?, number(s.get(1)?)?);
            all.insert(id, (name_id, (*s.get(2)?).to_owned()));
            names.insert(name_id, id);
            Some(())
        });
        ((all, names), problems)
    }
    /// `servers.txt`: address, region, number and name; servers without a number are only for finding a connection.
    fn servers(&self) -> Loaded<CowTable<Vec<Server>>> {
        let mut all = vec![];
        let problems = self.rows(update::SERVERS, '\n', |s| {
            let parts: Vec<_> = s[0].splitn(4, ' ').collect();
            let [_, region, id, name] = parts[..] else { return None };
            if !id.is_empty() { all.push(Server { id: number(id)?, name: name.trim().into(), region: region.into() }); }
            Some(())
        });
        (CowTable::new(all), problems)
    }
}
