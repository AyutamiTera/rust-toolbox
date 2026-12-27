//! Compact copy-on-write, slab-backed tables for TCC's game database.
//! Keeps bulk static rows in contiguous sorted arrays + UTF-8 slabs (few allocations,
//! minimal heap overhead, O(1) `Clone` via `Arc`) while preserving mutable edits and test inserts.
use crate::{
    abnormality::Abnormality,
    db::{Item, Monster, SystemMessageData},
    enums::{AbnormalityType, Class, RareGrade, Species},
    skill::Skill,
};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut, Index, Range},
    sync::{Arc, Mutex},
};
use toolbox_core::FastHashMap;

/// Copy-on-write wrapper around `Arc<T>` so cloning `Db` never clones untouched tables.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CowTable<T: Clone>(Arc<T>);

impl<T: Clone> CowTable<T> {
    #[inline]
    pub fn new(value: T) -> Self {
        Self(Arc::new(value))
    }
}
impl<T: Clone> Clone for CowTable<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}
impl<T: Clone> Deref for CowTable<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: Clone> DerefMut for CowTable<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}
impl<'a, T: Clone> IntoIterator for &'a CowTable<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;
    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        (&*self.0).into_iter()
    }
}
impl<T: Clone + Index<Idx>, Idx> Index<Idx> for CowTable<T> {
    type Output = T::Output;
    #[inline]
    fn index(&self, index: Idx) -> &Self::Output {
        &(*self.0)[index]
    }
}

/// Simple contiguous UTF-8 string pool builder used during bulk load.
#[derive(Default)]
pub(super) struct TextPool {
    buf: String,
}
impl TextPool {
    #[inline]
    pub(super) fn push(&mut self, text: &str) -> (u32, u32) {
        if text.is_empty() {
            return (0, 0);
        }
        let off = u32::try_from(self.buf.len()).expect("TCC text slab overflow");
        let len = u32::try_from(text.len()).expect("TCC string too long");
        self.buf.push_str(text);
        (off, len)
    }
    pub(super) fn finish(self) -> Box<str> {
        self.buf.into_boxed_str()
    }
}

/// Temporary string interner for repeated icon/detail names during bulk load.
#[derive(Default)]
pub(super) struct Interner {
    list: Vec<Box<str>>,
    index: FastHashMap<Box<str>, u16>,
}
impl Interner {
    pub(super) fn intern(&mut self, text: &str) -> u16 {
        if let Some(&id) = self.index.get(text) {
            return id;
        }
        let id = u16::try_from(self.list.len()).expect("TCC interner limit");
        let boxed: Box<str> = text.into();
        self.list.push(boxed.clone());
        self.index.insert(boxed, id);
        id
    }
    pub(super) fn intern_lower(&mut self, text: &str) -> u16 {
        if text.bytes().all(|b| !b.is_ascii_uppercase()) {
            return self.intern(text);
        }
        let lower = text.to_lowercase();
        self.intern(&lower)
    }
    pub(super) fn finish(self) -> Box<[Box<str>]> {
        self.list.into_boxed_slice()
    }
}

#[inline]
fn slice_str(slab: &str, off: u32, len: u32) -> &str {
    if len == 0 {
        ""
    } else {
        let s = off as usize;
        &slab[s..s + len as usize]
    }
}

#[inline]
fn class_slot(class: Class) -> usize {
    match class {
        Class::Warrior => 0,
        Class::Lancer => 1,
        Class::Slayer => 2,
        Class::Berserker => 3,
        Class::Sorcerer => 4,
        Class::Archer => 5,
        Class::Priest => 6,
        Class::Mystic => 7,
        Class::Reaper => 8,
        Class::Gunner => 9,
        Class::Brawler => 10,
        Class::Ninja => 11,
        Class::Valkyrie => 12,
        Class::Common => 13,
        Class::None => 14,
    }
}

#[inline]
fn grade_to_u8(grade: RareGrade) -> u8 {
    grade.id() as u8
}
#[inline]
fn u8_to_grade(v: u8) -> RareGrade {
    RareGrade::from_i32(v as i32).unwrap_or(RareGrade::Common)
}

#[inline]
fn species_to_u8(species: Species) -> u8 {
    species.id() as u8
}
#[inline]
fn u8_to_species(v: u8) -> Species {
    Species::from_i32(v as i32).unwrap_or(Species::Unknown)
}

#[inline]
fn abn_kind_to_u8(kind: AbnormalityType) -> u8 {
    match kind {
        AbnormalityType::DOT => 0,
        AbnormalityType::Stun => 1,
        AbnormalityType::Debuff => 2,
        AbnormalityType::Buff => 3,
        AbnormalityType::Special => 4,
    }
}
#[inline]
fn u8_to_abn_kind(v: u8) -> AbnormalityType {
    match v {
        0 => AbnormalityType::DOT,
        1 => AbnormalityType::Stun,
        2 => AbnormalityType::Debuff,
        4 => AbnormalityType::Special,
        _ => AbnormalityType::Buff,
    }
}

// ============================================================================
// 1. NameTable (u32 -> String)
// ============================================================================

#[derive(Debug, Default)]
struct NameSlab {
    ids: Box<[u32]>,
    spans: Box<[(u32, u32)]>,
    text: Box<str>,
}

#[derive(Clone, Debug, Default)]
pub struct NameTable {
    base: Arc<NameSlab>,
    extra: CowTable<BTreeMap<u32, String>>,
}

impl NameTable {
    pub(super) fn from_rows(mut rows: Vec<(u32, u32, u32)>, text: TextPool) -> Self {
        rows.sort_by_key(|&(id, _, _)| id);
        // Deduplicate keeping the last entry (matching HashMap::insert semantics).
        let mut ids = Vec::with_capacity(rows.len());
        let mut spans = Vec::with_capacity(rows.len());
        for (id, off, len) in rows {
            if ids.last() == Some(&id) {
                *spans.last_mut().unwrap() = (off, len);
            } else {
                ids.push(id);
                spans.push((off, len));
            }
        }
        Self {
            base: Arc::new(NameSlab {
                ids: ids.into_boxed_slice(),
                spans: spans.into_boxed_slice(),
                text: text.finish(),
            }),
            extra: CowTable::default(),
        }
    }
    #[inline]
    pub fn len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.ids.len();
        }
        let added = self
            .extra
            .keys()
            .filter(|id| self.base.ids.binary_search(id).is_err())
            .count();
        self.base.ids.len() + added
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.base.ids.is_empty() && self.extra.is_empty()
    }
    #[inline]
    pub fn get(&self, id: &u32) -> Option<&str> {
        if !self.extra.is_empty() {
            if let Some(val) = self.extra.get(id) {
                return Some(val.as_str());
            }
        }
        let idx = self.base.ids.binary_search(id).ok()?;
        let (off, len) = self.base.spans[idx];
        Some(slice_str(&self.base.text, off, len))
    }
    pub fn insert(&mut self, id: u32, name: String) {
        self.extra.insert(id, name);
    }
    pub fn extend<I: IntoIterator<Item = (u32, String)>>(&mut self, iter: I) {
        self.extra.extend(iter);
    }
}

// ============================================================================
// 2. ItemTable (u32 -> Item)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct ItemRef<'a> {
    pub id: u32,
    pub name: &'a str,
    pub grade: RareGrade,
    pub exp_id: u32,
    pub cooldown: u32,
    pub icon: &'a str,
}

#[derive(Clone, Copy, Debug)]
struct PackedItem {
    name_off: u32,
    exp_id: u32,
    cooldown: u32,
    name_len: u16,
    icon_id: u16,
    grade: u8,
}

#[derive(Debug, Default)]
struct ItemSlab {
    ids: Box<[u32]>,
    rows: Box<[PackedItem]>,
    names: Box<str>,
    icons: Box<[Box<str>]>,
}

#[derive(Clone, Debug, Default)]
pub struct ItemTable {
    base: Arc<ItemSlab>,
    extra: CowTable<BTreeMap<u32, Item>>,
}

pub(super) struct ItemBuilder {
    rows: Vec<(u32, PackedItem)>,
    names: TextPool,
    icons: Interner,
    extra: BTreeMap<u32, Item>,
}
impl ItemBuilder {
    pub(super) fn new() -> Self {
        Self {
            rows: Vec::new(),
            names: TextPool::default(),
            icons: Interner::default(),
            extra: BTreeMap::new(),
        }
    }
    pub(super) fn push(
        &mut self,
        id: u32,
        grade: RareGrade,
        name: &str,
        exp_id: u32,
        cooldown: u32,
        icon: &str,
    ) {
        if let Ok(name_len) = u16::try_from(name.len()) {
            let (name_off, _) = self.names.push(name);
            let icon_id = self.icons.intern_lower(icon);
            self.rows.push((
                id,
                PackedItem {
                    name_off,
                    exp_id,
                    cooldown,
                    name_len,
                    icon_id,
                    grade: grade_to_u8(grade),
                },
            ));
        } else {
            self.extra.insert(
                id,
                Item {
                    id,
                    name: name.into(),
                    grade,
                    exp_id,
                    cooldown,
                    icon: icon.to_lowercase(),
                },
            );
        }
    }
    pub(super) fn finish(mut self) -> ItemTable {
        self.rows.sort_by_key(|&(id, _)| id);
        let mut ids = Vec::with_capacity(self.rows.len());
        let mut rows = Vec::with_capacity(self.rows.len());
        for (id, row) in self.rows {
            if ids.last() == Some(&id) {
                *rows.last_mut().unwrap() = row;
            } else {
                ids.push(id);
                rows.push(row);
            }
        }
        ItemTable {
            base: Arc::new(ItemSlab {
                ids: ids.into_boxed_slice(),
                rows: rows.into_boxed_slice(),
                names: self.names.finish(),
                icons: self.icons.finish(),
            }),
            extra: CowTable::new(self.extra),
        }
    }
}

impl ItemTable {
    #[inline]
    pub fn len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.ids.len();
        }
        let added = self
            .extra
            .keys()
            .filter(|id| self.base.ids.binary_search(id).is_err())
            .count();
        self.base.ids.len() + added
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.base.ids.is_empty() && self.extra.is_empty()
    }
    #[inline]
    fn at(&self, idx: usize) -> ItemRef<'_> {
        let id = self.base.ids[idx];
        let r = self.base.rows[idx];
        ItemRef {
            id,
            name: slice_str(&self.base.names, r.name_off, u32::from(r.name_len)),
            grade: u8_to_grade(r.grade),
            exp_id: r.exp_id,
            cooldown: r.cooldown,
            icon: &self.base.icons[r.icon_id as usize],
        }
    }
    #[inline]
    pub fn get(&self, id: &u32) -> Option<ItemRef<'_>> {
        if !self.extra.is_empty() {
            if let Some(item) = self.extra.get(id) {
                return Some(ItemRef {
                    id: item.id,
                    name: &item.name,
                    grade: item.grade,
                    exp_id: item.exp_id,
                    cooldown: item.cooldown,
                    icon: &item.icon,
                });
            }
        }
        let idx = self.base.ids.binary_search(id).ok()?;
        Some(self.at(idx))
    }
    pub fn insert(&mut self, id: u32, item: Item) {
        self.extra.insert(id, item);
    }
    pub fn values(&self) -> impl Iterator<Item = ItemRef<'_>> {
        let base_iter = (0..self.base.ids.len()).filter_map(|i| {
            let id = self.base.ids[i];
            if !self.extra.is_empty() && self.extra.contains_key(&id) {
                return None;
            }
            Some(self.at(i))
        });
        let extra_iter = self.extra.values().map(|item| ItemRef {
            id: item.id,
            name: &item.name,
            grade: item.grade,
            exp_id: item.exp_id,
            cooldown: item.cooldown,
            icon: &item.icon,
        });
        base_iter.chain(extra_iter)
    }
}

// ============================================================================
// 3. MonsterTable ((zone, template) -> Monster)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct MonsterRef<'a> {
    pub zone: u32,
    pub template: u32,
    pub name: &'a str,
    pub max_hp: i64,
    pub is_boss: bool,
    pub is_hidden: bool,
    pub species: Species,
}

const MONSTER_BOSS: u8 = 1 << 0;
const MONSTER_HIDDEN: u8 = 1 << 1;

#[derive(Clone, Copy, Debug)]
struct PackedMonster {
    max_hp: i64,
    name_off: u32,
    name_len: u16,
    flags: u8,
    species: u8,
}

#[derive(Debug, Default)]
struct MonsterSlab {
    keys: Box<[(u32, u32)]>,
    rows: Box<[PackedMonster]>,
    names: Box<str>,
}

#[derive(Clone, Debug, Default)]
pub struct MonsterTable {
    base: Arc<MonsterSlab>,
    /// Lightweight per-monster boss/hidden edits so toggling a monster never clones 15k rows.
    flag_overrides: CowTable<FastHashMap<(u32, u32), (Option<bool>, Option<bool>)>>,
    extra: CowTable<BTreeMap<(u32, u32), Monster>>,
}

pub(super) struct MonsterBuilder {
    rows: Vec<((u32, u32), PackedMonster)>,
    names: TextPool,
}
impl MonsterBuilder {
    pub(super) fn new() -> Self {
        Self {
            rows: Vec::new(),
            names: TextPool::default(),
        }
    }
    pub(super) fn push(
        &mut self,
        zone: u32,
        template: u32,
        name: &str,
        max_hp: i64,
        is_boss: bool,
        is_hidden: bool,
        species: Species,
    ) {
        let (name_off, name_len) = self.names.push(name);
        let name_len = u16::try_from(name_len).unwrap_or(u16::MAX);
        let flags = (u8::from(is_boss) * MONSTER_BOSS) | (u8::from(is_hidden) * MONSTER_HIDDEN);
        self.rows.push((
            (zone, template),
            PackedMonster {
                max_hp,
                name_off,
                name_len,
                flags,
                species: species_to_u8(species),
            },
        ));
    }
    pub(super) fn finish(mut self) -> MonsterTable {
        self.rows.sort_by_key(|&(k, _)| k);
        let mut keys = Vec::with_capacity(self.rows.len());
        let mut rows = Vec::with_capacity(self.rows.len());
        for (k, r) in self.rows {
            if keys.last() == Some(&k) {
                *rows.last_mut().unwrap() = r;
            } else {
                keys.push(k);
                rows.push(r);
            }
        }
        MonsterTable {
            base: Arc::new(MonsterSlab {
                keys: keys.into_boxed_slice(),
                rows: rows.into_boxed_slice(),
                names: self.names.finish(),
            }),
            flag_overrides: CowTable::default(),
            extra: CowTable::default(),
        }
    }
}

impl MonsterTable {
    #[inline]
    pub fn len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.keys.len();
        }
        let added = self
            .extra
            .keys()
            .filter(|k| self.base.keys.binary_search(k).is_err())
            .count();
        self.base.keys.len() + added
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.base.keys.is_empty() && self.extra.is_empty()
    }
    #[inline]
    fn at(&self, idx: usize) -> MonsterRef<'_> {
        let (zone, template) = self.base.keys[idx];
        let r = self.base.rows[idx];
        let mut is_boss = (r.flags & MONSTER_BOSS) != 0;
        let mut is_hidden = (r.flags & MONSTER_HIDDEN) != 0;
        if !self.flag_overrides.is_empty() {
            if let Some(&(boss_ov, hidden_ov)) = self.flag_overrides.get(&(zone, template)) {
                if let Some(b) = boss_ov {
                    is_boss = b;
                }
                if let Some(h) = hidden_ov {
                    is_hidden = h;
                }
            }
        }
        MonsterRef {
            zone,
            template,
            name: slice_str(&self.base.names, r.name_off, u32::from(r.name_len)),
            max_hp: r.max_hp,
            is_boss,
            is_hidden,
            species: u8_to_species(r.species),
        }
    }
    #[inline]
    pub fn get(&self, key: &(u32, u32)) -> Option<MonsterRef<'_>> {
        if !self.extra.is_empty() {
            if let Some(m) = self.extra.get(key) {
                return Some(MonsterRef {
                    zone: m.zone,
                    template: m.template,
                    name: &m.name,
                    max_hp: m.max_hp,
                    is_boss: m.is_boss,
                    is_hidden: m.is_hidden,
                    species: m.species,
                });
            }
        }
        let idx = self.base.keys.binary_search(key).ok()?;
        Some(self.at(idx))
    }
    pub fn insert(&mut self, key: (u32, u32), monster: Monster) {
        self.extra.insert(key, monster);
    }
    pub fn set_flags(
        &mut self,
        key: (u32, u32),
        is_boss: Option<bool>,
        is_hidden: Option<bool>,
    ) -> Option<(bool, bool, bool, bool)> {
        if !self.extra.is_empty() && self.extra.contains_key(&key) {
            let m = self.extra.get_mut(&key)?;
            let old = (m.is_boss, m.is_hidden);
            if let Some(b) = is_boss {
                m.is_boss = b;
            }
            if let Some(h) = is_hidden {
                m.is_hidden = h;
            }
            return Some((old.0, old.1, m.is_boss, m.is_hidden));
        }
        let idx = self.base.keys.binary_search(&key).ok()?;
        let (old_boss, old_hidden) = {
            let cur = self.at(idx);
            (cur.is_boss, cur.is_hidden)
        };
        let new_boss = is_boss.unwrap_or(old_boss);
        let new_hidden = is_hidden.unwrap_or(old_hidden);
        if (new_boss, new_hidden) != (old_boss, old_hidden) {
            let entry = self.flag_overrides.entry(key).or_insert((None, None));
            if is_boss.is_some() {
                entry.0 = is_boss;
            }
            if is_hidden.is_some() {
                entry.1 = is_hidden;
            }
        }
        Some((old_boss, old_hidden, new_boss, new_hidden))
    }
    pub fn values(&self) -> impl Iterator<Item = MonsterRef<'_>> {
        let base_iter = (0..self.base.keys.len()).filter_map(|i| {
            let key = self.base.keys[i];
            if !self.extra.is_empty() && self.extra.contains_key(&key) {
                return None;
            }
            Some(self.at(i))
        });
        let extra_iter = self.extra.values().map(|m| MonsterRef {
            zone: m.zone,
            template: m.template,
            name: &m.name,
            max_hp: m.max_hp,
            is_boss: m.is_boss,
            is_hidden: m.is_hidden,
            species: m.species,
        });
        base_iter.chain(extra_iter)
    }
    pub fn hidden(&self) -> Vec<MonsterRef<'_>> {
        let mut out: Vec<MonsterRef<'_>> = self.values().filter(|m| m.is_hidden).collect();
        out.sort_by_key(|m| (m.zone, m.template));
        out
    }
    pub(super) fn apply_load_override(
        &mut self,
        key: (u32, u32),
        is_boss: Option<bool>,
        is_hidden: Option<bool>,
        fallback_name: Option<&str>,
    ) {
        let Ok(idx) = self.base.keys.binary_search(&key) else {
            return;
        };
        let (name_empty, max_hp, cur_boss, cur_hidden, species) = {
            let cur = self.at(idx);
            (cur.name.is_empty(), cur.max_hp, cur.is_boss, cur.is_hidden, cur.species)
        };
        if name_empty {
            let name = fallback_name.map_or_else(
                || format!("Unknown {}.{}", key.0, key.1),
                str::to_owned,
            );
            self.extra.insert(
                key,
                Monster {
                    zone: key.0,
                    template: key.1,
                    name,
                    max_hp,
                    is_boss: is_boss.unwrap_or(cur_boss),
                    is_hidden: is_hidden.unwrap_or(cur_hidden),
                    species,
                },
            );
            return;
        }
        if let Some(slab) = Arc::get_mut(&mut self.base) {
            let r = &mut slab.rows[idx];
            if let Some(b) = is_boss {
                if b {
                    r.flags |= MONSTER_BOSS;
                } else {
                    r.flags &= !MONSTER_BOSS;
                }
            }
            if let Some(h) = is_hidden {
                if h {
                    r.flags |= MONSTER_HIDDEN;
                } else {
                    r.flags &= !MONSTER_HIDDEN;
                }
            }
        } else {
            let _ = self.set_flags(key, is_boss, is_hidden);
        }
    }
}

// ============================================================================
// 4. AbnormalityTable (u32 -> Abnormality)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct AbnormalityRef<'a> {
    pub id: u32,
    pub name: &'a str,
    pub tooltip: &'a str,
    pub icon: &'a str,
    pub is_buff: bool,
    pub is_show: bool,
    pub infinity: bool,
    pub kind: AbnormalityType,
    pub shield_size: u32,
    pub is_shield: bool,
}
impl AbnormalityRef<'_> {
    pub fn can_show(&self) -> bool {
        self.is_show
            && !self.tooltip.contains("BTS")
            && !self.name.contains("BTS")
            && !self.name.contains("(Hidden)")
            && self.name != "Unknown"
            && !self.name.is_empty()
    }
    pub fn to_owned_abnormality(&self) -> Abnormality {
        Abnormality {
            id: self.id,
            name: self.name.to_owned(),
            tooltip: self.tooltip.to_owned(),
            icon: self.icon.to_owned(),
            is_buff: self.is_buff,
            is_show: self.is_show,
            infinity: self.infinity,
            kind: self.kind,
            shield_size: self.shield_size,
            is_shield: self.is_shield,
        }
    }
}

const ABN_IS_BUFF: u8 = 1 << 0;
const ABN_IS_SHOW: u8 = 1 << 1;
const ABN_INFINITY: u8 = 1 << 2;
const ABN_IS_SHIELD: u8 = 1 << 3;

#[derive(Clone, Copy, Debug)]
struct PackedAbnormality {
    name_off: u32,
    tip_off: u32,
    shield_size: u32,
    name_len: u16,
    tip_len: u16,
    icon_id: u16,
    flags: u8,
    kind: u8,
}

#[derive(Debug, Default)]
struct AbnormalitySlab {
    ids: Box<[u32]>,
    rows: Box<[PackedAbnormality]>,
    names: Box<str>,
    tooltips: Box<str>,
    icons: Box<[Box<str>]>,
}

#[derive(Debug, Default)]
pub struct AbnormalityTable {
    base: Arc<AbnormalitySlab>,
    kind_overrides: CowTable<FastHashMap<u32, AbnormalityType>>,
    extra: CowTable<BTreeMap<u32, Arc<Abnormality>>>,
    cache: Arc<Mutex<FastHashMap<u32, Arc<Abnormality>>>>,
}

impl Clone for AbnormalityTable {
    fn clone(&self) -> Self {
        Self {
            base: Arc::clone(&self.base),
            kind_overrides: self.kind_overrides.clone(),
            extra: self.extra.clone(),
            cache: Arc::new(Mutex::new(FastHashMap::default())),
        }
    }
}

pub(super) struct AbnormalityBuilder {
    ids: Vec<u32>,
    rows: Vec<PackedAbnormality>,
    seen: FastHashMap<u32, usize>,
    names: TextPool,
    tooltips: TextPool,
    icons: Interner,
    extra: BTreeMap<u32, Arc<Abnormality>>,
}
impl AbnormalityBuilder {
    pub(super) fn new() -> Self {
        Self {
            ids: Vec::new(),
            rows: Vec::new(),
            seen: FastHashMap::default(),
            names: TextPool::default(),
            tooltips: TextPool::default(),
            icons: Interner::default(),
            extra: BTreeMap::new(),
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push(
        &mut self,
        id: u32,
        name: &str,
        tooltip: &str,
        icon: &str,
        is_buff: bool,
        is_show: bool,
        infinity: bool,
        kind: AbnormalityType,
        shield_size: u32,
        is_shield: bool,
    ) {
        if let Some(&idx) = self.seen.get(&id) {
            let existing = &mut self.rows[idx];
            let existing_is_shield = (existing.flags & ABN_IS_SHIELD) != 0;
            if existing_is_shield || !is_shield {
                if kind == AbnormalityType::Debuff {
                    existing.kind = abn_kind_to_u8(AbnormalityType::Debuff);
                }
                if !is_buff {
                    existing.flags &= !ABN_IS_BUFF;
                }
                return;
            }
        }
        let flags = (u8::from(is_buff) * ABN_IS_BUFF)
            | (u8::from(is_show) * ABN_IS_SHOW)
            | (u8::from(infinity) * ABN_INFINITY)
            | (u8::from(is_shield) * ABN_IS_SHIELD);
        if let (Ok(name_len), Ok(tip_len)) =
            (u16::try_from(name.len()), u16::try_from(tooltip.len()))
        {
            let (name_off, _) = self.names.push(name);
            let (tip_off, _) = self.tooltips.push(tooltip);
            let icon_id = self.icons.intern_lower(icon);
            let row = PackedAbnormality {
                name_off,
                tip_off,
                shield_size,
                name_len,
                tip_len,
                icon_id,
                flags,
                kind: abn_kind_to_u8(kind),
            };
            if let Some(&idx) = self.seen.get(&id) {
                self.rows[idx] = row;
            } else {
                let idx = self.ids.len();
                self.ids.push(id);
                self.rows.push(row);
                self.seen.insert(id, idx);
            }
        } else {
            self.extra.insert(
                id,
                Arc::new(Abnormality {
                    id,
                    name: name.into(),
                    tooltip: tooltip.into(),
                    icon: icon.to_lowercase(),
                    is_buff,
                    is_show,
                    infinity,
                    kind,
                    shield_size,
                    is_shield,
                }),
            );
        }
    }
    pub(super) fn finish(self) -> AbnormalityTable {
        let mut order: Vec<usize> = (0..self.ids.len()).collect();
        order.sort_unstable_by_key(|&i| self.ids[i]);
        let ids: Box<[u32]> = order.iter().map(|&i| self.ids[i]).collect();
        let rows: Box<[PackedAbnormality]> = order.iter().map(|&i| self.rows[i]).collect();
        AbnormalityTable {
            base: Arc::new(AbnormalitySlab {
                ids,
                rows,
                names: self.names.finish(),
                tooltips: self.tooltips.finish(),
                icons: self.icons.finish(),
            }),
            kind_overrides: CowTable::default(),
            extra: CowTable::new(self.extra),
            cache: Arc::new(Mutex::new(FastHashMap::default())),
        }
    }
}

impl AbnormalityTable {
    #[inline]
    pub fn len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.ids.len();
        }
        let added = self
            .extra
            .keys()
            .filter(|id| self.base.ids.binary_search(id).is_err())
            .count();
        self.base.ids.len() + added
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.base.ids.is_empty() && self.extra.is_empty()
    }
    #[inline]
    fn at(&self, idx: usize) -> AbnormalityRef<'_> {
        let id = self.base.ids[idx];
        let r = self.base.rows[idx];
        let kind = if !self.kind_overrides.is_empty() {
            self.kind_overrides
                .get(&id)
                .copied()
                .unwrap_or_else(|| u8_to_abn_kind(r.kind))
        } else {
            u8_to_abn_kind(r.kind)
        };
        AbnormalityRef {
            id,
            name: slice_str(&self.base.names, r.name_off, u32::from(r.name_len)),
            tooltip: slice_str(&self.base.tooltips, r.tip_off, u32::from(r.tip_len)),
            icon: &self.base.icons[r.icon_id as usize],
            is_buff: (r.flags & ABN_IS_BUFF) != 0,
            is_show: (r.flags & ABN_IS_SHOW) != 0,
            infinity: (r.flags & ABN_INFINITY) != 0,
            kind,
            shield_size: r.shield_size,
            is_shield: (r.flags & ABN_IS_SHIELD) != 0,
        }
    }
    #[inline]
    pub fn get_ref(&self, id: &u32) -> Option<AbnormalityRef<'_>> {
        if !self.extra.is_empty() {
            if let Some(ab) = self.extra.get(id) {
                let kind = if !self.kind_overrides.is_empty() {
                    self.kind_overrides.get(id).copied().unwrap_or(ab.kind)
                } else {
                    ab.kind
                };
                return Some(AbnormalityRef {
                    id: ab.id,
                    name: &ab.name,
                    tooltip: &ab.tooltip,
                    icon: &ab.icon,
                    is_buff: ab.is_buff,
                    is_show: ab.is_show,
                    infinity: ab.infinity,
                    kind,
                    shield_size: ab.shield_size,
                    is_shield: ab.is_shield,
                });
            }
        }
        let idx = self.base.ids.binary_search(id).ok()?;
        Some(self.at(idx))
    }
    pub fn get(&self, id: &u32) -> Option<Arc<Abnormality>> {
        if !self.extra.is_empty() {
            if let Some(ab) = self.extra.get(id) {
                if let Some(&ov) = self.kind_overrides.get(id) {
                    if ab.kind != ov {
                        let mut owned = (**ab).clone();
                        owned.kind = ov;
                        return Some(Arc::new(owned));
                    }
                }
                return Some(Arc::clone(ab));
            }
        }
        let idx = self.base.ids.binary_search(id).ok()?;
        {
            let cache = self.cache.lock().unwrap();
            if let Some(cached) = cache.get(id) {
                return Some(Arc::clone(cached));
            }
        }
        let arc = Arc::new(self.at(idx).to_owned_abnormality());
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(*id, Arc::clone(&arc));
        Some(arc)
    }
    pub fn insert(&mut self, id: u32, ab: Arc<Abnormality>) {
        self.kind_overrides.remove(&id);
        self.extra.insert(id, ab);
        self.cache.lock().unwrap().remove(&id);
    }
    pub fn extend<I: IntoIterator<Item = (u32, Arc<Abnormality>)>>(&mut self, iter: I) {
        let mut cache = self.cache.lock().unwrap();
        for (id, ab) in iter {
            self.kind_overrides.remove(&id);
            self.extra.insert(id, ab);
            cache.remove(&id);
        }
    }
    pub fn set_kind(&mut self, id: u32, kind: AbnormalityType) {
        if !self.extra.is_empty() && self.extra.contains_key(&id) {
            if let Some(ab) = self.extra.get_mut(&id) {
                Arc::make_mut(ab).kind = kind;
            }
            self.kind_overrides.remove(&id);
            self.cache.lock().unwrap().remove(&id);
            return;
        }
        if self.base.ids.binary_search(&id).is_ok() {
            self.kind_overrides.insert(id, kind);
            self.cache.lock().unwrap().remove(&id);
        }
    }
    pub fn set_kind_if(&mut self, id: u32, from: AbnormalityType, to: AbnormalityType) {
        if self.get_ref(&id).is_some_and(|ab| ab.kind == from) {
            self.set_kind(id, to);
        }
    }
    pub fn mutate_entry(&mut self, id: u32, f: impl FnOnce(&mut Abnormality)) {
        if let Some(mut ab) = self.get(&id).map(|arc| (*arc).clone()) {
            f(&mut ab);
            self.insert(id, Arc::new(ab));
        }
    }
    pub fn values_ref(&self) -> impl Iterator<Item = AbnormalityRef<'_>> {
        let base_iter = (0..self.base.ids.len()).filter_map(|i| {
            let id = self.base.ids[i];
            if !self.extra.is_empty() && self.extra.contains_key(&id) {
                return None;
            }
            Some(self.at(i))
        });
        let extra_iter = self.extra.values().map(|ab| {
            let kind = if !self.kind_overrides.is_empty() {
                self.kind_overrides.get(&ab.id).copied().unwrap_or(ab.kind)
            } else {
                ab.kind
            };
            AbnormalityRef {
                id: ab.id,
                name: &ab.name,
                tooltip: &ab.tooltip,
                icon: &ab.icon,
                is_buff: ab.is_buff,
                is_show: ab.is_show,
                infinity: ab.infinity,
                kind,
                shield_size: ab.shield_size,
                is_shield: ab.is_shield,
            }
        });
        base_iter.chain(extra_iter)
    }
}

// ============================================================================
// 5. SkillTable (Class -> u32 -> Skill)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct SkillRef<'a> {
    pub id: u32,
    pub class: Class,
    pub name: &'a str,
    pub tooltip: &'a str,
    pub icon: &'a str,
    pub detail: &'a str,
}
impl SkillRef<'_> {
    pub fn to_skill(&self) -> Skill {
        Skill {
            id: self.id,
            class: self.class,
            name: self.name.to_owned(),
            tooltip: self.tooltip.to_owned(),
            icon: self.icon.to_owned(),
            detail: self.detail.to_owned(),
        }
    }
    pub fn is_plain_attack(&self) -> bool {
        let ignored: &[&str] = match self.class {
            Class::Archer => &["arrowshot_tex", "webtrap_tex", "focusstance_moveslow_tex"],
            Class::Berserker => &["comboattack_tex", "weapondefence_tex"],
            Class::Brawler => &[
                "comboattack01_tex",
                "comboattack02_tex",
                "comboattack03_tex",
                "comboattack04_tex",
                "smashattack01_tex",
                "smashattack02_tex",
                "smashattack03_tex",
                "smashattack04_tex",
                "pet_mushroom_tex",
                "rampage_tex",
            ],
            Class::Gunner => &[
                "cannonshot_tex",
                "gatlingshot_tex",
                "superrocketjump_tex",
                "command_electricballshot_tex",
            ],
            Class::Lancer => &["comboattack_tex", "defence_tex", "backstep_tex"],
            Class::Mystic => &[
                "elementalshot_tex",
                "mpsupplycharge_tex",
                "energiesofrestriction_tex",
                "energiesofquickness_tex",
                "energiesofwillpower_tex",
            ],
            Class::Ninja => &["c12_meleecombo"],
            Class::Priest => &["magicshot_tex", "adventgoddess_tex"],
            Class::Reaper => &["comboattack2_tex", "shieldattack_tex", "tornadoprison_tex"],
            Class::Slayer => &["comboattack_tex"],
            Class::Sorcerer => &[
                "fireball_tex",
                "tornadoprison_tex",
                "contractofquickness_tex",
            ],
            Class::Valkyrie => &["combo_tex"],
            Class::Warrior => &["comboattack_tex", "twinswordsdefence_tex"],
            Class::Common | Class::None => &[],
        };
        self.icon
            .strip_prefix("icon_skills.")
            .is_some_and(|icon| ignored.contains(&icon))
    }
}

#[derive(Clone, Copy, Debug)]
struct PackedSkill {
    name_off: u32,
    name_len: u16,
    icon_id: u16,
    detail_id: u16,
    class: Class,
}

#[derive(Debug)]
struct SkillSlab {
    ranges: [Range<usize>; 15],
    ids: Box<[u32]>,
    rows: Box<[PackedSkill]>,
    names: Box<str>,
    icons: Box<[Box<str>]>,
    details: Box<[Box<str>]>,
}
impl Default for SkillSlab {
    fn default() -> Self {
        Self {
            ranges: std::array::from_fn(|_| 0..0),
            ids: Box::new([]),
            rows: Box::new([]),
            names: Box::from(""),
            icons: Box::new([]),
            details: Box::new([]),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SkillTable {
    base: Arc<SkillSlab>,
    extra: CowTable<BTreeMap<Class, BTreeMap<u32, Skill>>>,
}

pub(super) struct SkillBuilder {
    buckets: [Vec<(u32, PackedSkill)>; 15],
    names: TextPool,
    icons: Interner,
    details: Interner,
}
impl SkillBuilder {
    pub(super) fn new() -> Self {
        Self {
            buckets: std::array::from_fn(|_| Vec::new()),
            names: TextPool::default(),
            icons: Interner::default(),
            details: Interner::default(),
        }
    }
    pub(super) fn push(&mut self, id: u32, class: Class, name: &str, detail: &str, icon: &str) {
        let (name_off, name_len) = self.names.push(name);
        let name_len = u16::try_from(name_len).unwrap_or(u16::MAX);
        let icon_id = self.icons.intern_lower(icon);
        let detail_id = self.details.intern_lower(detail);
        self.buckets[class_slot(class)].push((
            id,
            PackedSkill {
                name_off,
                name_len,
                icon_id,
                detail_id,
                class,
            },
        ));
    }
    pub(super) fn finish(mut self) -> SkillTable {
        let total: usize = self.buckets.iter().map(Vec::len).sum();
        let mut ids = Vec::with_capacity(total);
        let mut rows = Vec::with_capacity(total);
        let mut ranges: [Range<usize>; 15] = std::array::from_fn(|_| 0..0);
        for (slot, bucket) in self.buckets.iter_mut().enumerate() {
            bucket.sort_by_key(|&(id, _)| id);
            let start = ids.len();
            for &(id, row) in bucket.iter() {
                if ids.len() > start && ids.last() == Some(&id) {
                    *rows.last_mut().unwrap() = row;
                } else {
                    ids.push(id);
                    rows.push(row);
                }
            }
            ranges[slot] = start..ids.len();
        }
        SkillTable {
            base: Arc::new(SkillSlab {
                ranges,
                ids: ids.into_boxed_slice(),
                rows: rows.into_boxed_slice(),
                names: self.names.finish(),
                icons: self.icons.finish(),
                details: self.details.finish(),
            }),
            extra: CowTable::default(),
        }
    }
}

impl SkillTable {
    pub fn total_len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.ids.len();
        }
        let mut added = 0usize;
        for (&class, map) in self.extra.iter() {
            let range = self.base.ranges[class_slot(class)].clone();
            let slice = &self.base.ids[range];
            added += map
                .keys()
                .filter(|id| slice.binary_search(id).is_err())
                .count();
        }
        self.base.ids.len() + added
    }
    #[inline]
    fn at(&self, idx: usize) -> SkillRef<'_> {
        let id = self.base.ids[idx];
        let r = self.base.rows[idx];
        SkillRef {
            id,
            class: r.class,
            name: slice_str(&self.base.names, r.name_off, u32::from(r.name_len)),
            tooltip: "",
            icon: &self.base.icons[r.icon_id as usize],
            detail: &self.base.details[r.detail_id as usize],
        }
    }
    #[inline]
    pub fn get_skill(&self, class: Class, id: u32) -> Option<SkillRef<'_>> {
        if !self.extra.is_empty() {
            if let Some(s) = self.extra.get(&class).and_then(|m| m.get(&id)) {
                return Some(SkillRef {
                    id: s.id,
                    class: s.class,
                    name: &s.name,
                    tooltip: &s.tooltip,
                    icon: &s.icon,
                    detail: &s.detail,
                });
            }
        }
        let range = self.base.ranges[class_slot(class)].clone();
        let rel = self.base.ids[range.clone()].binary_search(&id).ok()?;
        Some(self.at(range.start + rel))
    }
    pub fn for_class(&self, class: Class) -> impl Iterator<Item = SkillRef<'_>> {
        let range = self.base.ranges[class_slot(class)].clone();
        let extra_map = self.extra.get(&class);
        let base_iter = range.filter_map(move |idx| {
            let id = self.base.ids[idx];
            if extra_map.is_some_and(|m| m.contains_key(&id)) {
                return None;
            }
            Some(self.at(idx))
        });
        let extra_iter = extra_map
            .into_iter()
            .flat_map(|m| m.values())
            .map(|s| SkillRef {
                id: s.id,
                class: s.class,
                name: &s.name,
                tooltip: &s.tooltip,
                icon: &s.icon,
                detail: &s.detail,
            });
        base_iter.chain(extra_iter)
    }
    pub fn insert(&mut self, class: Class, skills: BTreeMap<u32, Skill>) {
        self.extra.entry(class).or_default().extend(skills);
    }
    pub fn entry(&mut self, class: Class) -> std::collections::btree_map::Entry<'_, Class, BTreeMap<u32, Skill>> {
        self.extra.entry(class)
    }
}

// ============================================================================
// 6. MessageTable (String -> SystemMessageData)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct MessageRef<'a> {
    pub template: &'a str,
    pub channel: i32,
}
impl MessageRef<'_> {
    pub fn to_owned_data(&self) -> SystemMessageData {
        SystemMessageData {
            template: self.template.to_owned(),
            channel: self.channel,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PackedMessage {
    name_off: u32,
    name_len: u32,
    tpl_off: u32,
    tpl_len: u32,
    channel: i32,
}

#[derive(Debug, Default)]
struct MessageSlab {
    rows: Box<[PackedMessage]>,
    names: Box<str>,
    templates: Box<str>,
}

#[derive(Clone, Debug, Default)]
pub struct MessageTable {
    base: Arc<MessageSlab>,
    extra: CowTable<BTreeMap<String, SystemMessageData>>,
}

pub(super) struct MessageBuilder {
    rows: Vec<PackedMessage>,
    names: TextPool,
    templates: TextPool,
}
impl MessageBuilder {
    pub(super) fn new() -> Self {
        Self {
            rows: Vec::new(),
            names: TextPool::default(),
            templates: TextPool::default(),
        }
    }
    pub(super) fn push(&mut self, name: &str, template: &str, channel: i32) {
        let (name_off, name_len) = self.names.push(name);
        let (tpl_off, tpl_len) = self.templates.push(template);
        self.rows.push(PackedMessage {
            name_off,
            name_len,
            tpl_off,
            tpl_len,
            channel,
        });
    }
    pub(super) fn finish(mut self) -> MessageTable {
        let names = self.names.finish();
        let templates = self.templates.finish();
        self.rows.sort_by(|a, b| {
            slice_str(&names, a.name_off, a.name_len)
                .cmp(slice_str(&names, b.name_off, b.name_len))
        });
        let mut dedup: Vec<PackedMessage> = Vec::with_capacity(self.rows.len());
        for row in self.rows {
            if let Some(last) = dedup.last_mut() {
                if slice_str(&names, last.name_off, last.name_len)
                    == slice_str(&names, row.name_off, row.name_len)
                {
                    *last = row;
                    continue;
                }
            }
            dedup.push(row);
        }
        MessageTable {
            base: Arc::new(MessageSlab {
                rows: dedup.into_boxed_slice(),
                names,
                templates,
            }),
            extra: CowTable::default(),
        }
    }
}

impl MessageTable {
    #[inline]
    fn find_base(&self, name: &str) -> Option<usize> {
        self.base
            .rows
            .binary_search_by(|r| slice_str(&self.base.names, r.name_off, r.name_len).cmp(name))
            .ok()
    }
    #[inline]
    pub fn len(&self) -> usize {
        if self.extra.is_empty() {
            return self.base.rows.len();
        }
        let added = self
            .extra
            .keys()
            .filter(|k| self.find_base(k).is_none())
            .count();
        self.base.rows.len() + added
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.base.rows.is_empty() && self.extra.is_empty()
    }
    #[inline]
    pub fn get(&self, name: &str) -> Option<MessageRef<'_>> {
        if !self.extra.is_empty() {
            if let Some(m) = self.extra.get(name) {
                return Some(MessageRef {
                    template: &m.template,
                    channel: m.channel,
                });
            }
        }
        let idx = self.find_base(name)?;
        let r = self.base.rows[idx];
        Some(MessageRef {
            template: slice_str(&self.base.templates, r.tpl_off, r.tpl_len),
            channel: r.channel,
        })
    }
    pub fn insert(&mut self, name: String, data: SystemMessageData) {
        self.extra.insert(name, data);
    }
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        let base_iter = self.base.rows.iter().filter_map(|r| {
            let name = slice_str(&self.base.names, r.name_off, r.name_len);
            if !self.extra.is_empty() && self.extra.contains_key(name) {
                return None;
            }
            Some(name)
        });
        let extra_iter = self.extra.keys().map(String::as_str);
        base_iter.chain(extra_iter)
    }
}
