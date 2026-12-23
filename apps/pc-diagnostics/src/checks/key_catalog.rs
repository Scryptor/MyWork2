//! Один встроенный справочник для схемы, обработки событий окна и формата v1.
use crate::Layout;
use std::{collections::BTreeMap, sync::LazyLock};

pub const KEY_CATALOG: &str = include_str!("../../data/keyboard.csv");

#[derive(Debug)]
pub struct Position {
    pub id: &'static str,
    pub label: &'static str,
    pub section: &'static str,
    pub scan: u16,
    pub alternate_scan: Option<u16>,
    pub vk_hint: Option<u8>,
    pub appcommand: Option<u16>,
}

impl Position {
    pub fn in_layout(&self, layout: Layout) -> bool {
        self.section == "base" || self.section == "numpad" && layout == Layout::Full104
    }
}

// В таблице нет кавычек, запятых внутри полей и переносов строк.
// Ошибка в составленном при сборке справочнике должна выявляться тестом.
fn parse(row: &'static str) -> Position {
    let fields: Vec<_> = row.split(',').collect();
    assert_eq!(fields.len(), 8);
    let code = |s: &str| {
        (!s.is_empty()).then(|| u16::from_str_radix(s.strip_prefix("0x").unwrap(), 16).unwrap())
    };
    Position {
        id: fields[0],
        label: fields[1],
        section: fields[2],
        scan: code(fields[3]).unwrap(),
        alternate_scan: code(fields[4]),
        vk_hint: code(fields[5]).map(|n| u8::try_from(n).unwrap()),
        appcommand: (!fields[7].is_empty()).then(|| fields[7].parse().unwrap()),
    }
}

pub fn catalog() -> &'static [Position] {
    static ALL: LazyLock<Vec<Position>> =
        LazyLock::new(|| KEY_CATALOG.lines().skip(1).map(parse).collect());
    &ALL
}

static BY_ID: LazyLock<BTreeMap<&str, &Position>> =
    LazyLock::new(|| catalog().iter().map(|p| (p.id, p)).collect());

pub fn position(id: &str) -> Option<&'static Position> {
    BY_ID.get(id).copied()
}

/// Сортировка по идентификаторам обязательна в файле. Для плиток нужен порядок CSV.
pub fn layout_ids(layout: Layout) -> impl Iterator<Item = &'static str> {
    BY_ID
        .values()
        .filter_map(move |p| p.in_layout(layout).then_some(p.id))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeySignal {
    Physical { scan: u16, vk: u8 },
    Command(u16),
}

impl KeySignal {
    pub fn new(scan: u16, vk: u8) -> Self {
        Self::Physical { scan, vk }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum KeyCode {
    Scan(u16),
    Virtual(u8),
    Missing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum KeyMatch {
    Known(&'static str),
    Ambiguous(KeyCode),
    Unknown(KeyCode),
    Ignored,
}

pub fn resolve_key(signal: KeySignal) -> KeyMatch {
    use KeyMatch::*;
    match signal {
        KeySignal::Command(command) => catalog()
            .iter()
            .find(|p| p.appcommand == Some(command))
            .map_or(Unknown(KeyCode::Missing), |p| Known(p.id)),
        KeySignal::Physical { scan: 0xff, .. } => Ignored,
        KeySignal::Physical { scan: 0, vk: 0 } => Unknown(KeyCode::Missing),
        KeySignal::Physical { scan: 0, vk } => {
            // Windows передаёт также общие Shift, Ctrl и Alt без стороны.
            let code = KeyCode::Virtual(vk);
            let mut candidates = catalog().iter().filter(|p| p.vk_hint == Some(vk));
            if matches!(vk, 0x10..=0x12) {
                return Ambiguous(code);
            }
            match (candidates.next(), candidates.next()) {
                (Some(p), None) => Known(p.id),
                (Some(_), Some(_)) => Ambiguous(code),
                _ => Unknown(code),
            }
        }
        KeySignal::Physical { scan, vk } => {
            let mut candidates = catalog()
                .iter()
                .filter(|p| p.scan == scan || p.alternate_scan == Some(scan));
            let Some(first) = candidates.next() else {
                return Unknown(KeyCode::Scan(scan));
            };
            if candidates.next().is_none() {
                return Known(first.id);
            }
            // 0045 у Pause / Num Lock, 0076 у F24 / Lang5. Без подтверждения
            // выбор по первому совпадению дал бы ложный результат.
            catalog()
                .iter()
                .find(|p| {
                    (p.scan == scan || p.alternate_scan == Some(scan)) && p.vk_hint == Some(vk)
                })
                .map_or(Ambiguous(KeyCode::Scan(scan)), |p| Known(p.id))
        }
    }
}
