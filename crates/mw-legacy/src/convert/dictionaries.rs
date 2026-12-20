//! Справочники MyWork 3 при переносе: значения, которые писали в заказах (и у клиентов — «Откуда
//! узнали»), затем значения списков `settings/*.txt`, которых в заказах нет (файла нет или он не
//! менялся — стандартные значения MyWork 3; `super::catalogs`).
//!
//! Поля — те же, что у счёта использования (`usage_target` в `mw-core/src/usage.rs`). Поля-списки
//! заказа и строки файлов делятся по запятым, кроме запятой между цифрами. В справочнике
//! десятичную запятую заменяем точкой (`dictionary_items`). Удалённые заказы не считаются.
//! - Значение (пункт поля-списка) — хотя бы из двух заказов, у «Откуда узнали» — хотя бы у двух
//!   клиентов: значения одного заказа — чаще опечатки или модель в поле бренда, в справочник не
//!   идут (их число — в отчёте, без тех, что есть в списке). Значения файлов и стандартные значения
//!   MyWork 3 добавляются всегда.
//! - Значения сводятся без учёта регистра (`normalize_search`), у списков — ещё и без конечных
//!   «.», «;», «/», «,» (`dictionary_item`, и в строках файла); гарантии с одним сроком
//!   (`parse_warranty_term`: «90» и «90 дней») — одно значение. Текст без букв («-», «?», «0») —
//!   не значение, кроме гарантии со сроком («90» — 90 дней).
//! - Написание — из списка, если там есть такое значение, иначе самое частое в заказах, при
//!   равенстве — первое (`mw_domain::spelling::Spellings::most_frequent`; заглавные не уступают:
//!   «LG»); у гарантии — с единицей срока, если такое есть («30 дней», а не «30»).
//! - Порядок — по убыванию числа заказов (клиентов), при равенстве — по первому появлению (по
//!   номерам); затем значения списка, которых нет среди взятых из заказов, в порядке списка.
//! - Типы запчастей — только список (`Stock/TypeOvZIP.txt` или стандартный). В конец справочников
//!   затем идут значения склада, которых там нет (`append_stock_values`, `super::stock`).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use mw_core::{ImportedClient, ImportedOrder};
use mw_domain::dictionary::DictionaryKind;
use mw_domain::search::normalize_search;
use mw_domain::spelling::{Spellings, has_letter, tidy};
use mw_domain::warranty::parse_warranty_term;

use super::catalogs::ListedValues;
use super::orders::ListRewrites;
use crate::parse::lists::dictionary_items;
use crate::report::{WarningCode, Warnings};

/// Одно значение в заказах: ключ, написания, сколько заказов (клиентов).
struct Counted {
    key: String,
    spellings: Spellings,
    records: u64,
}

/// Значения одного вида справочника в порядке первого появления.
#[derive(Default)]
struct Tally {
    positions: HashMap<String, usize>,
    values: Vec<Counted>,
}

impl Tally {
    /// Одна запись (заказ, клиент) со своими значениями: повтор значения в записи — та же запись.
    fn add_record(&mut self, kind: DictionaryKind, items: impl IntoIterator<Item = String>) {
        let mut seen = HashSet::new();
        for item in items {
            let key = value_key(kind, &item);
            if !seen.insert(key.clone()) {
                continue;
            }
            let i = match self.positions.get(&key) {
                Some(i) => *i,
                None => {
                    self.positions.insert(key.clone(), self.values.len());
                    self.values.push(Counted {
                        key,
                        spellings: Spellings::default(),
                        records: 0,
                    });
                    self.values.len() - 1
                }
            };
            self.values[i].records += 1;
            self.values[i].spellings.add(&item, 1);
        }
    }
}

/// Ключ сведения значения: без учёта регистра; у гарантии со сроком — сам срок.
fn value_key(kind: DictionaryKind, text: &str) -> String {
    match parse_warranty_term(text).filter(|_| kind == DictionaryKind::Warranty) {
        Some(term) => format!("\u{0}{}:{}", term.unit.as_str(), term.value),
        None => normalize_search(text),
    }
}

/// Поле-список ли это (как `usage_target`).
fn is_list(kind: DictionaryKind) -> bool {
    matches!(
        kind,
        DictionaryKind::Completeness
            | DictionaryKind::Condition
            | DictionaryKind::Malfunction
            | DictionaryKind::WorkDone
    )
}

/// Значение ли это: есть буква; у гарантии — ещё и срок из одних цифр («90»).
fn is_value(kind: DictionaryKind, text: &str) -> bool {
    has_letter(text)
        || (kind == DictionaryKind::Warranty
            && parse_warranty_term(text).is_some_and(|term| term.value > 0))
}

/// Тексты вида справочника по записям MyWork 3 (как `usage_target`); `None` — мастера (они
/// пользователи). Типы запчастей — со склада, в заказах и у клиентов их нет.
fn texts<'a>(
    kind: DictionaryKind,
    orders: &[&'a ImportedOrder],
    clients: &[&'a ImportedClient],
) -> Option<Vec<&'a str>> {
    let of = |field: fn(&'a ImportedOrder) -> &'a str| orders.iter().map(|o| field(o)).collect();
    Some(match kind {
        DictionaryKind::DeviceType => of(|o| &o.device_type),
        DictionaryKind::Brand => of(|o| &o.brand),
        DictionaryKind::Color => of(|o| &o.color),
        DictionaryKind::Warranty => of(|o| &o.warranty),
        DictionaryKind::Completeness => of(|o| &o.completeness),
        DictionaryKind::Condition => of(|o| &o.device_condition),
        DictionaryKind::Malfunction => of(|o| &o.malfunction),
        DictionaryKind::WorkDone => of(|o| &o.work_done),
        DictionaryKind::ClientSource => clients.iter().map(|c| c.source.as_str()).collect(),
        DictionaryKind::PartType
        | DictionaryKind::ClientPart
        | DictionaryKind::CashIncome
        | DictionaryKind::CashExpense => Vec::new(),
        DictionaryKind::Master => return None,
    })
}

/// Справочник одного вида и сколько в нём значений из заказов и из списка; сколько значений (у
/// списков — пунктов) одного заказа в справочник не попало: такое же значение из списка попало.
struct Merged {
    values: Vec<String>,
    from_orders: usize,
    from_list: usize,
    once: usize,
}

fn merge(kind: DictionaryKind, texts: &[&str], listed: &ListedValues) -> Merged {
    let list = is_list(kind);
    let mut tally = Tally::default();
    for text in texts {
        let items: Vec<String> = if list {
            dictionary_items(text)
        } else {
            vec![tidy(text)]
        };
        tally.add_record(kind, items.into_iter().filter(|item| is_value(kind, item)));
    }
    // Значение из одного заказа (клиента) — чаще опечатка или модель в поле бренда: не берётся.
    let least = 2;
    let mut used: Vec<&Counted> = tally.values.iter().filter(|c| c.records >= least).collect();
    // Сортировка устойчивая: при равном числе — по первому появлению.
    used.sort_by_key(|c| Reverse(c.records));

    // Строки списка: у списков — без конечных знаков препинания, как пункты заказов.
    let listed_values: Vec<String> = listed
        .values
        .iter()
        .flat_map(|v| {
            if !list {
                return vec![v.clone()];
            }
            let mut items = dictionary_items(v);
            if items.len() > 1 {
                items.retain(|item| is_value(kind, item));
            }
            items
        })
        .filter(|v| !v.is_empty())
        .collect();
    let mut by_key: HashMap<String, &str> = HashMap::new();
    for value in &listed_values {
        by_key.entry(value_key(kind, value)).or_insert(value);
    }
    let mut taken = HashSet::new();
    let mut values = Vec::new();
    for c in used {
        let spelling = by_key
            .get(&c.key)
            .copied()
            .or_else(|| {
                if kind == DictionaryKind::Warranty {
                    c.spellings.most_frequent_among(has_letter)
                } else {
                    c.spellings.most_frequent()
                }
            })
            .unwrap_or_default();
        taken.insert(c.key.clone());
        values.push(spelling.to_owned());
    }
    let from_orders = values.len();
    for value in listed_values {
        if taken.insert(value_key(kind, &value)) {
            values.push(value);
        }
    }
    Merged {
        from_list: values.len() - from_orders,
        values,
        from_orders,
        once: tally
            .values
            .iter()
            .filter(|c| c.records < least && !taken.contains(&c.key))
            .count(),
    }
}

/// Справочники пакета импорта: каждый вид из `listed` ровно один раз (мастера — пустой список) и
/// строка отчёта на вид — сколько значений из заказов, сколько из списка, сколько значений одного
/// заказа в справочник не попало (есть в списке — попало и не считается); у полей-списков — ещё
/// сколько заказов получили поле в виде «пункт, пункт» (`rewrites`).
pub(crate) fn build_dictionaries(
    listed: &[(DictionaryKind, ListedValues)],
    orders: &[ImportedOrder],
    clients: &[ImportedClient],
    rewrites: &ListRewrites,
    w: &mut Warnings,
) -> Vec<(DictionaryKind, Vec<String>)> {
    let mut live: Vec<&ImportedOrder> = orders.iter().filter(|o| o.deleted_at.is_none()).collect();
    live.sort_by_key(|o| o.id);
    let mut clients: Vec<&ImportedClient> = clients.iter().collect();
    clients.sort_by_key(|c| c.id);
    listed
        .iter()
        .map(|(kind, list_values)| {
            let Some(texts) = texts(*kind, &live, &clients) else {
                return (*kind, Vec::new());
            };
            // У этих справочников в MyWork 2 нет исходного списка. Оставляем
            // стартовый набор без строки отчёта о разборе заказов и файлов.
            if matches!(
                kind,
                DictionaryKind::ClientPart | DictionaryKind::CashIncome | DictionaryKind::CashExpense
            ) {
                return (*kind, list_values.values.clone());
            }
            let list = is_list(*kind);
            let m = merge(*kind, &texts, list_values);
            let clients = *kind == DictionaryKind::ClientSource;
            let (records, once, first) = match (clients, list) {
                (true, _) => (
                    "из клиентов",
                    "значений у одного клиента",
                    "Сначала значения, которые есть хотя бы у двух клиентов, — по числу клиентов",
                ),
                (false, false) => (
                    "из заказов",
                    "значений из одного заказа",
                    "Сначала значения, которые есть хотя бы в двух заказах, — по числу заказов",
                ),
                (false, true) => (
                    "из заказов",
                    "пунктов из одного заказа",
                    "Сначала пункты, которые есть хотя бы в двух заказах, — по числу заказов",
                ),
            };
            let (rest, rest_text) = if list_values.standard {
                ("стандартных", "стандартные значения MyWork 3")
            } else {
                ("из файла", "значения файла MyWork 2")
            };
            // Типов запчастей в заказах нет: список склада (или стандартный), затем типы позиций.
            let (mut counts, mut message) = if *kind == DictionaryKind::PartType {
                let source = if list_values.standard {
                    "Стандартные значения MyWork 3: списка типов запчастей склада MyWork 2 нет или он не менялся."
                } else {
                    "Значения списка типов запчастей склада MyWork 2."
                };
                (format!("{rest} — {}", m.from_list), source.to_owned())
            } else {
                (
                    format!(
                        "{records} — {}, {rest} — {}, {once} — {}",
                        m.from_orders, m.from_list, m.once
                    ),
                    format!("{first}, затем {rest_text}, которых среди них нет."),
                )
            };
            if list {
                counts.push_str(&format!(
                    ", заказов с переписанным полем — {}",
                    rewrites.count(*kind)
                ));
                message.push_str(
                    " Поле заказа, где MyWork 2 разделяла пункты иначе, записано через запятую.",
                );
            }
            w.push(
                WarningCode::DictionaryFromOrders,
                "dictionary",
                kind.label_ru(),
                "",
                &counts,
                &message,
            );
            (*kind, m.values)
        })
        .collect()
}

/// Значения склада — в конец справочников; строка отчёта о справочнике получает «со склада — N».
pub(crate) fn append_stock_values(
    dictionary: &mut [(DictionaryKind, Vec<String>)],
    additions: &[(DictionaryKind, Vec<String>)],
    w: &mut Warnings,
) {
    for (kind, values) in additions {
        let Some((_, list)) = dictionary.iter_mut().find(|(k, _)| k == kind) else {
            continue;
        };
        list.extend(values.iter().cloned());
        if let Some(line) = w.find_mut(WarningCode::DictionaryFromOrders, kind.label_ru()) {
            line.value
                .push_str(&format!(", со склада — {}", values.len()));
            line.message.push_str(
                " В конце — значения склада MyWork 2 (списки склада, у типов запчастей — и типы \
                 позиций), которых среди них нет.",
            );
        }
    }
}
