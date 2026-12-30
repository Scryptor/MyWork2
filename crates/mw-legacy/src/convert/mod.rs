//! Преобразование данных MyWork 2 в части пакета импорта.

pub(crate) mod access;
pub(crate) mod catalogs;
pub(crate) mod clients;
pub(crate) mod dictionaries;
pub(crate) mod history;
pub(crate) mod orders;
pub(crate) mod settings;
pub(crate) mod stock;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use chrono::NaiveDateTime;
use mw_core::{ImportBundle, ImportedLegacyRow, ImportedOrder, LegacyTarget};
use serde_json::json;

use crate::folder::{LegacyFolder, SkipReason};
use crate::report::{WarningCode, Warnings};
use crate::source::{FULL_CATALOG_COLUMNS, LegacyDb, LegacyTable, LegacyValue, SchemaSummary};

/// Файл, который нужно скопировать в `attachments`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedFile {
    /// Путь относительно корня старой папки.
    pub source: PathBuf,
    /// Путь относительно `attachments`.
    pub dest: PathBuf,
    /// `ClientFiles`, `Stock.Photo` или `Stock.PhotoFile`.
    pub legacy_source: &'static str,
    pub legacy_key: String,
    pub target: Option<LegacyTarget>,
}

/// Результат преобразования: пакет, предупреждения, файлы для копирования, сводка схемы.
pub(crate) struct Conversion {
    pub bundle: ImportBundle,
    pub warnings: Warnings,
    pub files: Vec<PlannedFile>,
    pub schema: SchemaSummary,
}

const KNOWN_TABLES: [&str; 8] = [
    "Catalog",
    "ClientsMap",
    "StatesMap",
    "HistoryBD",
    "GroupDostup",
    "Users",
    "Stock",
    "StockMap",
];

/// Ключ `n`-й строки таблицы (с нуля) в следах (`legacy_rows.source_key`) и в отчёте: `id` без
/// пробелов по краям, пусто — «строка N». По нему перенос склада из прошлого импорта находит следы
/// строк, ставших позициями и запчастями.
pub(crate) fn row_key(table: &LegacyTable, row: &[LegacyValue], n: usize) -> String {
    let id = table.text(row, "id");
    let id = id.trim();
    if id.is_empty() {
        line_key(n)
    } else {
        id.to_owned()
    }
}

/// «строка N» — ключ `n`-й строки (с нуля) без `id`.
fn line_key(n: usize) -> String {
    format!("строка {}", n + 1)
}

/// Строка таблицы целиком: ключ — `row_key`, у `by_row` — всегда номер строки.
fn table_rows(
    db: &LegacyDb,
    name: &str,
    by_row: bool,
    target: impl Fn(&str) -> Option<LegacyTarget>,
) -> Vec<ImportedLegacyRow> {
    let Some(table) = db.table(name) else {
        return Vec::new();
    };
    table
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let key = if by_row {
                line_key(i)
            } else {
                row_key(table, row, i)
            };
            ImportedLegacyRow {
                source: table.name.clone(),
                target: target(&key),
                source_key: key,
                raw: table.row_json(row),
            }
        })
        .collect()
}

/// Колонки, которые знает конвертер, по таблицам.
fn known_columns(table: &str) -> Option<&'static [&'static str]> {
    Some(match table.to_lowercase().as_str() {
        "catalog" => &FULL_CATALOG_COLUMNS,
        "clientsmap" => &[
            "id",
            "FIO",
            "Phone",
            "Adress",
            "Primechanie",
            "Blist",
            "date",
            "aboutUs",
        ],
        "statesmap" => &["id", "clientId", "State", "date"],
        "historybd" => &["id", "WHO", "WHAT", "FULLWHAT", "DATA", "IDINCATALOG"],
        "users" => &["id", "type", "name", "id_gruppi_dostupa", "user_pwd"],
        "stock" => &[
            "id",
            "Naimenovanie",
            "Kategoriya",
            "Podkategoriya",
            "Colour",
            "Brand",
            "Model",
            "CountOf",
            "Price",
            "Napominanie",
            "Photo",
            "Primechanie",
            "Photo2",
            "Photo3",
        ],
        "stockmap" => &["id", "clientId", "ZIPId", "countOfZIP", "priceOfZIP"],
        "groupdostup" => &[
            "id",
            "grName",
            "delZapis",
            "addZapis",
            "saveZapis",
            "graf",
            "sms",
            "stock",
            "clients",
            "stockAdd",
            "stockDel",
            "stockEdit",
            "clientAdd",
            "clientDel",
            "clientConcat",
            "settings",
            "dates",
            "editDates",
        ],
        _ => return None,
    })
}

fn kept_in(table: &str) -> &'static str {
    if table.eq_ignore_ascii_case("StatesMap") || table.eq_ignore_ascii_case("HistoryBD") {
        "в подробностях записи журнала (details.legacy)"
    } else {
        "в исходной строке (legacy_rows)"
    }
}

fn warn_unknown_columns(db: &LegacyDb, w: &mut Warnings) {
    for table in &db.tables {
        warn_table_unknown_columns(table, w);
    }
}

/// Колонки таблицы, которых разбор не знает (таблица без списка колонок не проверяется): по строке
/// на колонку, значение — сколько ячеек заполнено. Перенос склада из прошлого импорта проверяет так
/// восстановленные `Stock` и `StockMap`.
pub(crate) fn warn_table_unknown_columns(table: &LegacyTable, w: &mut Warnings) {
    let Some(known) = known_columns(&table.name) else {
        return;
    };
    for (i, column) in table.columns.iter().enumerate() {
        if known.iter().any(|k| k.eq_ignore_ascii_case(column)) {
            continue;
        }
        let filled = table
            .rows
            .iter()
            .filter(|r| r.get(i).is_some_and(|v| !v.as_text().trim().is_empty()))
            .count();
        w.push(
            WarningCode::UnknownColumn,
            &table.name,
            column,
            column,
            &filled.to_string(),
            &format!(
                "Неизвестная колонка. Значения сохранены {}.",
                kept_in(&table.name)
            ),
        );
    }
}

fn warn_skipped_entries(folder: &LegacyFolder, w: &mut Warnings) {
    for entry in &folder.skipped {
        let message = match &entry.reason {
            SkipReason::Link => "Ссылка или особый файл не перенесён.".to_owned(),
            SkipReason::Unreadable(reason) => {
                format!("Папка не прочитана, её файлы не перенесены: {reason}.")
            }
        };
        w.push(
            WarningCode::FileUnreadable,
            entry.source,
            &entry.path,
            "",
            "",
            &message,
        );
    }
}

/// Таблицы, ячейки которых попадают в поля нового заказа, клиента, истории, пользователей, ролей,
/// позиций склада и запчастей заказов.
const TEXT_CHECKED_TABLES: [&str; 8] = [
    "Catalog",
    "ClientsMap",
    "StatesMap",
    "HistoryBD",
    "Users",
    "GroupDostup",
    "Stock",
    "StockMap",
];

/// По одному предупреждению на испорченную ячейку (не UTF-8, двоичная) или ячейку с символом NUL; значение не печатается.
fn warn_text_cells(db: &LegacyDb, w: &mut Warnings) {
    for name in TEXT_CHECKED_TABLES {
        if let Some(table) = db.table(name) {
            warn_table_text_cells(table, w);
        }
    }
}

/// Испорченные ячейки и ячейки с NUL одной таблицы (как `warn_text_cells`); перенос склада из
/// прошлого импорта проверяет так восстановленные `Stock` и `StockMap`.
pub(crate) fn warn_table_text_cells(table: &LegacyTable, w: &mut Warnings) {
    for (n, row) in table.rows.iter().enumerate() {
        let key = row_key(table, row, n);
        for (column, value) in table.columns.iter().zip(row) {
            let mut message = match value {
                LegacyValue::InvalidText(_) | LegacyValue::Blob(_) => {
                    "Текст не является корректным UTF-8. Нечитаемые символы заменены.".to_owned()
                }
                LegacyValue::Text(s) if s.contains('\0') => {
                    "В тексте есть символ NUL. Он удалён.".to_owned()
                }
                _ => continue,
            };
            if table.name.eq_ignore_ascii_case("Users") && column.eq_ignore_ascii_case("user_pwd") {
                message = "Значение повреждено и в исходном виде не сохраняется.".to_owned();
            } else {
                message.push_str(&format!(
                    " Исходное значение сохранено {}.",
                    kept_in(&table.name)
                ));
            }
            w.push(
                WarningCode::TextInvalidUtf8,
                &table.name,
                &key,
                column,
                "",
                &message,
            );
        }
    }
}

/// Следы строк: заказы, клиенты, позиции склада (`stock_items` — номера строк `Stock`, ставших
/// позициями), запчасти (`parts` — ключ строки `StockMap` → заказ), неизвестные таблицы, счётчики.
fn legacy_rows(
    db: &LegacyDb,
    orders: &[ImportedOrder],
    client_rows: Vec<ImportedLegacyRow>,
    stock_items: &BTreeSet<i64>,
    parts: &HashMap<&str, i64>,
    w: &mut Warnings,
) -> Vec<ImportedLegacyRow> {
    let order_ids: BTreeSet<i64> = orders.iter().map(|o| o.id).collect();
    let mut rows = table_rows(db, "Catalog", false, |key| {
        key.parse()
            .ok()
            .filter(|id| order_ids.contains(id))
            .map(LegacyTarget::Order)
    });
    rows.extend(client_rows);
    rows.extend(table_rows(db, "Stock", false, |key| {
        key.parse()
            .ok()
            .filter(|id| stock_items.contains(id))
            .map(LegacyTarget::StockItem)
    }));
    rows.extend(table_rows(db, "StockMap", false, |key| {
        parts.get(key).copied().map(LegacyTarget::Order)
    }));
    for table in db
        .tables
        .iter()
        .filter(|t| !KNOWN_TABLES.iter().any(|k| k.eq_ignore_ascii_case(&t.name)))
    {
        w.push(
            WarningCode::UnknownTable,
            &table.name,
            "",
            "",
            &table.rows.len().to_string(),
            "Неизвестная таблица сохранена в исходном виде.",
        );
        rows.extend(table_rows(db, &table.name, true, |_| None));
    }
    for (name, seq) in &db.sequences {
        rows.push(ImportedLegacyRow {
            source: "sqlite_sequence".to_owned(),
            source_key: name.clone(),
            target: None,
            raw: json!({ "name": name, "seq": seq }),
        });
    }
    rows
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Путь несуществующего фото: только простое имя файла внутри папки фото, иначе заведомо несуществующая заглушка.
fn missing_photo_source(name: &str) -> PathBuf {
    let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(':');
    let leaf = if plain { name } else { "<missing>" };
    PathBuf::from(format!("settings/Stock/Photos/{leaf}"))
}

fn relative_to_root(folder: &LegacyFolder, found: PathBuf) -> PathBuf {
    found
        .strip_prefix(&folder.root)
        .map(PathBuf::from)
        .unwrap_or(found)
}

fn client_file_plan(
    folder: &LegacyFolder,
    order_ids: &BTreeSet<i64>,
    w: &mut Warnings,
) -> Vec<PlannedFile> {
    folder
        .client_files
        .iter()
        .map(|path| {
            let parts: Vec<&str> = path.split('/').collect();
            let order = parts.get(1).and_then(|p| p.parse::<i64>().ok());
            let order = order.filter(|id| parts.len() > 2 && order_ids.contains(id));
            let dest = match order {
                Some(id) => format!("orders/{id}/{}", parts[2..].join("/")),
                None => {
                    w.push(
                        WarningCode::ClientFilesOrphan,
                        "file",
                        path,
                        "",
                        "",
                        "Файл без заказа перенесён в attachments/legacy/ClientFiles.",
                    );
                    format!("legacy/ClientFiles/{path}")
                }
            };
            let wanted = format!("ClientFiles/{path}");
            let source = folder
                .find_file(&wanted)
                .map_or_else(|| PathBuf::from(&wanted), |f| relative_to_root(folder, f));
            PlannedFile {
                source,
                dest: PathBuf::from(dest),
                legacy_source: "ClientFiles",
                legacy_key: path.clone(),
                target: order.map(LegacyTarget::Order),
            }
        })
        .collect()
}

/// Фото склада: у перенесённой позиции (`stock_items`) — её фото.
fn stock_photo_plan(
    db: &LegacyDb,
    folder: &LegacyFolder,
    stock_items: &BTreeSet<i64>,
) -> Vec<PlannedFile> {
    let Some(table) = db.table("Stock") else {
        return Vec::new();
    };
    let photo_columns: Vec<&String> = table
        .columns
        .iter()
        .filter(|c| c.to_lowercase().starts_with("photo"))
        .collect();
    let mut files = Vec::new();
    let mut used = BTreeSet::new();
    for row in &table.rows {
        let id = table.text(row, "id");
        let target = id
            .trim()
            .parse()
            .ok()
            .filter(|id| stock_items.contains(id))
            .map(LegacyTarget::StockItem);
        for column in &photo_columns {
            let raw = table.text(row, column);
            let raw = raw.trim();
            if raw.is_empty() {
                continue;
            }
            let name = file_name(raw);
            let found = folder
                .find_file(raw)
                .or_else(|| folder.find_file(&format!("settings/Stock/Photos/{name}")));
            let source = found.map_or_else(
                || missing_photo_source(name),
                |f| relative_to_root(folder, f),
            );
            let mut dest = format!("stock/{}/{name}", id.trim());
            if !used.insert(dest.clone()) {
                dest = format!("stock/{}/{column}_{name}", id.trim());
                used.insert(dest.clone());
            }
            files.push(PlannedFile {
                source,
                dest: PathBuf::from(dest),
                legacy_source: "Stock.Photo",
                legacy_key: format!("{}/{column}", id.trim()),
                target: target.clone(),
            });
        }
    }
    files
}

/// Фото, которые остались после удаления или изменения позиции в MyWork 2.
fn keep_orphan_stock_photos(folder: &LegacyFolder, files: &mut Vec<PlannedFile>, w: &mut Warnings) {
    let used: BTreeSet<_> = files
        .iter()
        .filter(|file| file.legacy_source == "Stock.Photo")
        .map(|file| {
            mw_domain::search::file_name_key(&file.source.to_string_lossy().replace('\\', "/"))
        })
        .collect();
    for path in &folder.stock_photos {
        let source = format!("settings/Stock/Photos/{path}");
        if used.contains(&mw_domain::search::file_name_key(&source)) {
            continue;
        }
        w.push(
            WarningCode::StockPhotosOrphan,
            "file",
            path,
            "",
            "",
            "Фото без позиции перенесено в attachments/legacy/Stock/Photos.",
        );
        files.push(PlannedFile {
            source: PathBuf::from(source),
            dest: PathBuf::from("legacy/Stock/Photos").join(path),
            legacy_source: "Stock.PhotoFile",
            legacy_key: path.clone(),
            target: None,
        });
    }
}

/// Счётчик `sqlite_sequence` таблицы (нет — 0).
fn sequence_of(db: &LegacyDb, table: &str) -> i64 {
    db.sequences
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(table))
        .map_or(0, |(_, v)| *v)
}

/// Шаг склада внутри `convert_with` (обычный — `transfer_stock`).
pub(crate) type StockStep = fn(
    &LegacyDb,
    &LegacyFolder,
    &mut [ImportedOrder],
    &mut [(mw_domain::dictionary::DictionaryKind, Vec<String>)],
    &mut Warnings,
) -> stock::StockConversion;

/// Подменяемые шаги разбора: обычный импорт — `CURRENT_STEPS`; тесты переноса склада в уже
/// импортированную базу собирают импорт «как до плана 8.1» (`crate::testing`).
#[derive(Clone, Copy)]
pub(crate) struct ConvertSteps {
    /// Склад: позиции и запчасти, «расходы» заказов, значения склада в справочниках.
    pub stock: StockStep,
    /// Последняя правка предупреждений перед отчётом.
    pub warnings: fn(&mut Warnings),
}

/// Шаги обычного импорта.
pub(crate) const CURRENT_STEPS: ConvertSteps = ConvertSteps {
    stock: transfer_stock,
    warnings: keep_warnings,
};

fn keep_warnings(_: &mut Warnings) {}

/// Склад: позиции и запчасти; «расходы» заказов — без запчастей; значения склада — в конец
/// справочников (и строк отчёта о них).
pub(crate) fn transfer_stock(
    db: &LegacyDb,
    folder: &LegacyFolder,
    orders: &mut [ImportedOrder],
    dictionary: &mut [(mw_domain::dictionary::DictionaryKind, Vec<String>)],
    w: &mut Warnings,
) -> stock::StockConversion {
    let costs: BTreeMap<i64, stock::OrderCosts> = orders
        .iter()
        .map(|o| {
            let costs = stock::OrderCosts {
                current: o.extra_costs,
                imported: o.extra_costs,
            };
            (o.id, costs)
        })
        .collect();
    let lists = stock::stock_lists(folder);
    let src = stock::StockSource {
        stock: db.table("Stock"),
        stock_map: db.table("StockMap"),
        lists: &lists,
        orders: &costs,
        sequence: sequence_of(db, "Stock"),
    };
    let converted = stock::convert_stock(&src, dictionary, w);
    let changes: HashMap<i64, mw_domain::money::Money> = converted
        .cost_changes
        .iter()
        .map(|c| (c.order_id, c.to))
        .collect();
    for order in orders.iter_mut() {
        if let Some(to) = changes.get(&order.id) {
            order.extra_costs = *to;
        }
    }
    dictionaries::append_stock_values(dictionary, &converted.dictionary_additions, w);
    converted
}

/// Собирает пакет импорта из прочитанной базы и папки; `now` — время импорта для подстановок.
pub(crate) fn convert(db: &LegacyDb, folder: &LegacyFolder, now: NaiveDateTime) -> Conversion {
    convert_with(db, folder, now, CURRENT_STEPS)
}

/// Как `convert`, с шагами `steps`.
pub(crate) fn convert_with(
    db: &LegacyDb,
    folder: &LegacyFolder,
    now: NaiveDateTime,
    steps: ConvertSteps,
) -> Conversion {
    let mut w = Warnings::default();
    let hints = history::history_hints(db);
    let issued = orders::issued_ids(db);
    let catalogs = catalogs::convert_catalogs(db, folder, &|id| issued.contains(&id), &mut w);
    let mut stage = clients::convert_clients(db, now, &mut w);
    let (mut converted, rewrites) =
        orders::convert_orders(db, &catalogs, &stage.order_client, &hints, now, &mut w);
    clients::fill_created_at(&mut stage, &converted);
    catalogs::warn_junk_masters(&converted, &mut w);
    let mut dictionary = dictionaries::build_dictionaries(
        &catalogs.dictionary,
        &converted,
        &stage.clients,
        &rewrites,
        &mut w,
    );
    let stock = (steps.stock)(db, folder, &mut converted, &mut dictionary, &mut w);
    let history = history::convert_history(db, &converted, now, &mut w);
    warn_unknown_columns(db, &mut w);
    warn_text_cells(db, &mut w);
    warn_skipped_entries(folder, &mut w);

    let (settings, setting_rows) = settings::convert_settings(folder, &catalogs, &mut w);
    let (roles, users, access_rows) = access::convert_access(db, &mut w);
    let stock_items: BTreeSet<i64> = stock.stock_targets.iter().copied().collect();
    let part_targets: HashMap<&str, i64> = stock
        .part_targets
        .iter()
        .map(|(key, order)| (key.as_str(), *order))
        .collect();
    let mut rows = legacy_rows(
        db,
        &converted,
        std::mem::take(&mut stage.rows),
        &stock_items,
        &part_targets,
        &mut w,
    );
    rows.extend(setting_rows);
    rows.extend(access_rows);

    let order_ids: BTreeSet<i64> = converted.iter().map(|o| o.id).collect();
    let mut files = client_file_plan(folder, &order_ids, &mut w);
    files.extend(stock_photo_plan(db, folder, &stock_items));
    keep_orphan_stock_photos(folder, &mut files, &mut w);

    let sequence = sequence_of(db, "Catalog");
    let next_order_id = sequence.max(order_ids.last().copied().unwrap_or(0)) + 1;
    w.push(
        WarningCode::NextNumber,
        "Catalog",
        "Catalog",
        "",
        &next_order_id.to_string(),
        "Следующий заказ получит этот номер.",
    );
    (steps.warnings)(&mut w);
    let bundle = ImportBundle {
        source_path: folder.root.display().to_string(),
        include_prepayments_in_cash: None,
        statuses: catalogs.statuses,
        service_points: catalogs.service_points,
        dictionary,
        masters: catalogs.masters,
        roles,
        users,
        settings,
        clients: stage.clients,
        orders: converted,
        history,
        legacy_rows: rows,
        next_order_id,
        next_client_id: stage.next_client_id,
        stock: stock.stock,
        report: json!({}),
    };
    Conversion {
        bundle,
        warnings: w,
        files,
        schema: db.schema(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::fixture::FixtureVersion::{V25, V32};
    use crate::report::{Severity, WarningCode};
    use crate::test_support::{client, conversion_of, dt, order, rub};
    use mw_domain::barcode::order_barcode;
    use mw_domain::money::Money;
    use serde_json::json;

    #[tokio::test]
    async fn a_glued_group_with_a_taken_key_goes_to_the_note() {
        let c = crate::test_support::conversion_with_sql(V32, &[
            "UPDATE ClientsMap SET Phone = '89211234567,10009211234567' WHERE id = 1",
            "UPDATE ClientsMap SET Phone = '10009211234567,89211234567жена' WHERE id = 2",
            "UPDATE Catalog SET ClientId = '', surname = 'КЛИЕНТ', phone = '89211234567' WHERE id = 3",
            "UPDATE Catalog SET ClientId = '', surname = 'КЛИЕНТ', phone = '89211234567,10009211234567' WHERE id = 4",
        ]).await;
        for id in [1, 2] {
            let value = client(&c.bundle, id);
            assert_eq!(value.phones.len(), 1);
            assert_eq!(value.phones[0].phone, "89211234567");
            assert!(value.note.contains("Ещё телефоны: 10009211234567"));
            let warnings: Vec<_> = c
                .warnings
                .list()
                .iter()
                .filter(|w| {
                    w.source == "ClientsMap"
                        && w.key == id.to_string()
                        && w.code == WarningCode::PhoneUnusual
                })
                .collect();
            assert_eq!(warnings.len(), 1);
            assert_eq!(warnings[0].value, "10009211234567");
        }
        assert_eq!(client(&c.bundle, 2).phones[0].note, "жена");
        let (one, two) = (order(&c.bundle, 3).client_id, order(&c.bundle, 4).client_id);
        assert_ne!(one, two);
        assert!(client(&c.bundle, two).note.contains("10009211234567"));
    }

    #[tokio::test]
    async fn v32_bundle_matches_the_fixture() {
        let c = conversion_of(V32).await;
        let b = &c.bundle;
        assert_eq!(
            (
                b.orders.len(),
                b.clients.len(),
                b.next_order_id,
                b.next_client_id
            ),
            (11, 11, 16, 15)
        );
        let o2 = order(b, 2);
        assert_eq!(
            (o2.received_at, o2.prepaid_at, o2.status.as_str()),
            (
                dt("2015-03-05 14:20:00"),
                Some(dt("2015-03-05 00:00:00")),
                "Ждёт запчасть"
            )
        );
        assert_eq!(
            (
                o2.estimate_from,
                o2.estimate_to,
                o2.final_price,
                o2.prepayment
            ),
            (Some(rub(1500)), Some(rub(1500)), None, rub(500))
        );
        assert_eq!((o2.need_parts, o2.warranty.as_str()), (true, "3 мес"));
        assert_eq!(
            o2.tracking,
            [("RA123456789RU".to_owned(), "посылка".to_owned())]
        );
        assert!(o2.internal_comment.ends_with("###RA123456789RU посылка"));
        let o3 = order(b, 3);
        assert_eq!(
            (o3.status.as_str(), o3.final_price, o3.need_call),
            ("Куплен", Some(Money::ZERO), true)
        );
        let o4 = order(b, 4);
        assert_eq!(
            (o4.received_at, o4.estimate_from, o4.barcode.as_str()),
            (
                dt("2015-03-07 11:00:00"),
                None,
                order_barcode(4).unwrap().as_str()
            )
        );
        assert_eq!(order(b, 5).received_at, dt("2015-03-07 11:00:00"));
        assert_eq!(order(b, 6).issued_at, Some(dt("2015-03-13 00:00:00")));
        assert_eq!(order(b, 8).deleted_at, Some(dt("2015-03-16 12:00:00")));
        assert_eq!(order(b, 8).status, "Без статуса");
        assert_eq!(client(b, 13).address, "Мира, 1");
        assert_eq!(client(b, 13).source, "Интернет");
        assert_eq!(
            (order(b, 9).client_id, client(b, 13).full_name.as_str()),
            (13, "Клиент не указан")
        );
        assert_eq!(
            (order(b, 10).client_id, client(b, 14).full_name.as_str()),
            (14, "ПЕТРОВ")
        );
        assert_eq!(order(b, 12).service_point.as_deref(), Some("Ленина, 1"));
        assert_eq!(order(b, 6).service_point.as_deref(), Some("ВОКЗАЛЬНАЯ"));
        let ph = |id| {
            client(b, id)
                .phones
                .iter()
                .map(|p| (p.phone.clone(), p.note.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ph(1),
            [
                ("89211234567".into(), String::new()),
                ("89117654321".into(), String::new())
            ]
        );
        assert_eq!(
            ph(2),
            [
                ("89211234567".into(), String::new()),
                ("9117654321".into(), String::new())
            ]
        );
        assert_eq!(ph(3), [("89211234567".into(), "жена".to_owned())]);
        assert_eq!(
            ph(8),
            [
                ("89211234567".into(), String::new()),
                ("123456".into(), String::new())
            ]
        );
        assert_eq!(client(b, 7).note, "Заметка 7\nТелефон: нет телефона");
        assert!(client(b, 2).blacklisted && client(b, 4).blacklisted && !client(b, 5).blacklisted);
        let h2: Vec<_> = b
            .history
            .iter()
            .filter(|h| h.order_id == Some(2))
            .map(|h| (h.action.as_str(), h.summary.as_str()))
            .collect();
        assert_eq!(
            h2,
            [
                ("legacy.status", "Установлен статус «Диагностика»"),
                ("legacy.history", "СОХРАНЕНИЕ"),
                ("legacy.status", "Установлен статус «Ждет ЗИП»"),
                ("legacy.flag", "Установлена галочка «Требует заказа»")
            ]
        );
        assert!(b.history.windows(2).all(|w| w[0].at <= w[1].at));
        assert_eq!(b.history.len(), 13);
        let count = |src: &str| b.legacy_rows.iter().filter(|r| r.source == src).count();
        assert_eq!(
            (
                count("Catalog"),
                count("ClientsMap"),
                count("GroupDostup"),
                count("Stock"),
                count("StockMap")
            ),
            (11, 9, 3, 4, 6)
        );
        // Файлы клиентов, два фото позиции 1 (одного нет в папке) и три фото позиции 3, одно фото без позиции.
        assert_eq!(c.files.len(), 11);
    }

    #[tokio::test]
    async fn damaged_cell_messages_name_the_real_storage() {
        let c = crate::test_support::conversion_with_sql(
            V32,
            &[
                "UPDATE HistoryBD SET FULLWHAT = CAST(X'C0' AS TEXT) WHERE id = 1",
                "UPDATE Users SET user_pwd = CAST(X'C0' AS TEXT) WHERE id = 1",
                "UPDATE Catalog SET model = CAST(X'C0' AS TEXT) WHERE id = 1",
                "ALTER TABLE StatesMap ADD COLUMN extra",
                "UPDATE StatesMap SET extra = 'слева' || char(0) || 'справа' WHERE id = 1",
            ],
        )
        .await;
        let message = |table: &str, field: &str, code| {
            &c.warnings
                .list()
                .iter()
                .find(|w| w.source == table && w.field == field && w.code == code)
                .unwrap()
                .message
        };
        for text in [
            message("HistoryBD", "FULLWHAT", WarningCode::TextInvalidUtf8),
            message("StatesMap", "extra", WarningCode::TextInvalidUtf8),
            message("StatesMap", "extra", WarningCode::UnknownColumn),
        ] {
            assert!(
                text.contains("details.legacy") && !text.contains("legacy_rows"),
                "{text}"
            );
        }
        let password = message("Users", "user_pwd", WarningCode::TextInvalidUtf8);
        assert!(
            password.contains("не сохраняется") && !password.contains("legacy_rows"),
            "{password}"
        );
        let row = c
            .bundle
            .legacy_rows
            .iter()
            .find(|row| row.source == "Users" && row.source_key == "1")
            .unwrap();
        assert_eq!(row.raw["user_pwd"], "***");
        assert!(message("Catalog", "model", WarningCode::TextInvalidUtf8).contains("legacy_rows"));
    }

    #[tokio::test]
    async fn invalid_utf8_cell_is_reported_without_its_content_and_kept_as_hex() {
        let c = conversion_of(V32).await;
        let found: Vec<_> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code == WarningCode::TextInvalidUtf8)
            .collect();
        assert_eq!(found.len(), 1);
        let w = found[0];
        assert_eq!(
            (
                w.source.as_str(),
                w.key.as_str(),
                w.field.as_str(),
                w.value.as_str()
            ),
            ("Catalog", "7", "SerialNumber", "")
        );
        let raw = c
            .bundle
            .legacy_rows
            .iter()
            .find(|r| r.source == "Catalog" && r.source_key == "7")
            .unwrap();
        assert_eq!(raw.raw["SerialNumber"], json!({"hex": "c0"}));
        assert_eq!(order(&c.bundle, 7).serial, "\u{FFFD}");
    }

    #[tokio::test]
    async fn nul_is_stripped_and_reported_and_user_passwords_are_never_printed() {
        let c = crate::test_support::conversion_with_sql(
            V32,
            &[
                "UPDATE Catalog SET model = 'A' || char(0) || 'B' WHERE id = 2",
                "UPDATE Users SET user_pwd = CAST(X'C0FF' AS TEXT) WHERE id = 1",
            ],
        )
        .await;
        assert_eq!(order(&c.bundle, 2).model, "AB");
        let row = c
            .bundle
            .legacy_rows
            .iter()
            .find(|r| r.source == "Catalog" && r.source_key == "2")
            .unwrap();
        assert_eq!(row.raw["model"], json!({"hex": "410042"}));
        let found: Vec<_> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code == WarningCode::TextInvalidUtf8)
            .map(|w| {
                (
                    w.source.as_str(),
                    w.key.as_str(),
                    w.field.as_str(),
                    w.value.as_str(),
                )
            })
            .collect();
        assert!(found.contains(&("Catalog", "2", "model", "")));
        assert!(found.contains(&("Users", "1", "user_pwd", "")));
    }

    /// Спецификация §6: у каждой строки старой базы все текстовые поля совпадают с ячейкой после
    /// обрезки пробелов; поля-списки — пункты ячейки в виде MyWork 3 «пункт, пункт».
    #[tokio::test]
    async fn every_text_field_matches_its_source_cell_for_every_version() {
        use crate::fixture::FixtureVersion;
        use crate::parse::lists::{ListField, list_text};
        // В фикстуре нет `komplektonst.txt`: выпадающий список MyWork 2 — стартовые строки.
        let offered = super::catalogs::legacy_default_lines("komplektonst.txt");
        for version in FixtureVersion::ALL {
            let (db, _folder) = crate::test_support::prepared(version).await;
            let c = conversion_of(version).await;
            let catalog = db.table("Catalog").unwrap();
            let mut checked = 0;
            for row in &catalog.rows {
                let id: i64 = catalog.text(row, "id").parse().unwrap();
                let o = order(&c.bundle, id);
                let cell = |name: &str| catalog.text(row, name).trim().to_owned();
                let got = [
                    ("WhatRemont", &o.device_type),
                    ("brand", &o.brand),
                    ("model", &o.model),
                    ("SerialNumber", &o.serial),
                    ("DeviceColour", &o.color),
                    ("kommentarij", &o.internal_comment),
                    ("master", &o.master),
                    ("Garanty", &o.warranty),
                ];
                for (column, value) in got {
                    assert_eq!(*value, cell(column), "{version:?} order {id} {column}");
                }
                // Поля-списки — в виде MyWork 3 «пункт, пункт».
                let lists = [
                    ("komplektonst", ListField::Completeness, &o.completeness),
                    ("sostoyanie", ListField::Condition, &o.device_condition),
                    ("polomka", ListField::Malfunction, &o.malfunction),
                    ("vipolnenie_raboti", ListField::WorkDone, &o.work_done),
                ];
                for (column, field, value) in lists {
                    let expected = list_text(field, &cell(column), &offered);
                    assert_eq!(*value, expected, "{version:?} order {id} {column}");
                }
                checked += 1;
            }
            assert_eq!(checked, 11, "{version:?}");
            if version >= FixtureVersion::V30 {
                let clients = db.table("ClientsMap").unwrap();
                for row in &clients.rows {
                    let id: i64 = clients.text(row, "id").parse().unwrap();
                    let k = client(&c.bundle, id);
                    let cell = |name: &str| clients.text(row, name).trim().to_owned();
                    assert_eq!(k.address, cell("Adress"), "{version:?} client {id}");
                    assert_eq!(k.source, cell("aboutUs"), "{version:?} client {id}");
                    assert!(
                        k.note.starts_with(&cell("Primechanie")),
                        "{version:?} client {id}"
                    );
                    assert!(!cell("Primechanie").is_empty());
                }
                assert_eq!(clients.rows.len(), 9);
            }
        }
    }

    #[tokio::test]
    async fn v32_warnings_are_exactly_expected() {
        let c = conversion_of(V32).await;
        let mut got: Vec<_> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code.severity() == Severity::Warning)
            .map(|w| (w.code.as_str(), w.source.as_str(), w.key.as_str()))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("amount_suspicious", "Catalog", "6"),
                ("barcode_duplicate", "Catalog", "123456789012"),
                ("barcode_invalid", "Catalog", "5"),
                ("client_missing", "Catalog", "10"),
                ("config_section_ignored", "Config.ini", "S2Z9"),
                ("date_month_first", "Catalog", "12"),
                ("date_unparsed", "Catalog", "4"),
                ("date_unparsed", "Catalog", "5"),
                ("date_unparsed", "HistoryBD", "4"),
                ("date_unparsed", "StatesMap", "7"),
                ("extra_costs_kept", "Catalog", "4"),
                ("flag_unrecognized", "Catalog", "12"),
                ("flag_unrecognized", "ClientsMap", "5"),
                ("history_orphan", "HistoryBD", "5"),
                ("history_orphan", "StatesMap", "6"),
                ("issued_without_date", "Catalog", "7"),
                ("login_renamed", "Users", "2"),
                ("money_unparsed", "Catalog", "4"),
                ("money_unparsed", "Stock", "4"),
                ("order_without_client", "Catalog", "9"),
                ("phone_no_digits", "ClientsMap", "7"),
                ("phone_unusual", "ClientsMap", "9"),
                ("quantity_unparsed", "Stock", "2"),
                ("quantity_unparsed", "StockMap", "5"),
                ("received_at_missing", "Catalog", "4"),
                ("received_at_missing", "Catalog", "5"),
                ("status_empty", "Catalog", "8"),
                ("stock_part_orphan", "StockMap", "3"),
                ("stock_part_without_order", "StockMap", "4"),
                ("text_invalid_utf8", "Catalog", "7"),
                ("user_group_missing", "Users", "3"),
                ("user_password_invalid", "Users", "4"),
            ]
        );
        let info = |code: &str| {
            c.warnings
                .list()
                .iter()
                .filter(|w| w.code.as_str() == code)
                .count()
        };
        assert_eq!(
            (
                info("phone_split"),
                info("client_duplicates"),
                info("barcode_generated"),
                info("tracking_found"),
                info("stock_preserved"),
                info("stock_imported"),
                info("next_number")
            ),
            (6, 1, 1, 1, 0, 1, 1)
        );
    }

    #[tokio::test]
    async fn old_schema_builds_clients_from_orders() {
        let c = conversion_of(V25).await;
        let b = &c.bundle;
        assert_eq!(
            (b.clients.len(), b.next_client_id, b.history.len()),
            (7, 8, 0)
        );
        assert_eq!(order(b, 8).client_id, order(b, 1).client_id);
        assert_eq!(
            client(b, order(b, 9).client_id).full_name,
            "Клиент не указан"
        );
        assert!(b.orders.iter().all(|o| !o.need_call));
    }

    use crate::test_support::conversion_with_sql;

    fn warned(c: &super::Conversion, code: &str, source: &str, key: &str) -> Option<String> {
        c.warnings
            .list()
            .iter()
            .find(|w| w.code.as_str() == code && w.source == source && w.key == key)
            .map(|w| w.value.clone())
    }

    #[tokio::test]
    async fn junk_phone_orders_get_separate_placeholder_clients() {
        let c = conversion_with_sql(
            V32,
            &[
                "UPDATE Catalog SET ClientId = '', surname = '', phone = '-' WHERE id = 3",
                "UPDATE Catalog SET ClientId = '', surname = '', phone = 'нет телефона' WHERE id = 4",
            ],
        )
        .await;
        let b = &c.bundle;
        let (a, d) = (order(b, 3).client_id, order(b, 4).client_id);
        assert_ne!(a, d);
        assert_eq!(client(b, a).full_name, "Клиент не указан");
        assert_eq!(client(b, d).full_name, "Клиент не указан");
        assert_eq!(client(b, d).note, "Телефон: нет телефона");
        assert!(warned(&c, "order_without_client", "Catalog", "3").is_some());
        assert!(warned(&c, "order_without_client", "Catalog", "4").is_some());
    }

    #[tokio::test]
    async fn unknown_columns_are_reported_and_kept_in_the_raw_row() {
        let c = conversion_with_sql(
            V32,
            &[
                "ALTER TABLE Catalog ADD COLUMN Extra",
                "UPDATE Catalog SET Extra = 'x' WHERE id = 2",
            ],
        )
        .await;
        assert_eq!(
            warned(&c, "unknown_column", "Catalog", "Extra").as_deref(),
            Some("1")
        );
        assert_eq!(
            c.warnings
                .list()
                .iter()
                .filter(|w| w.code.as_str() == "unknown_column")
                .count(),
            1
        );
        let row = c
            .bundle
            .legacy_rows
            .iter()
            .find(|r| r.source == "Catalog" && r.source_key == "2")
            .unwrap();
        assert_eq!(row.raw["Extra"], "x");
    }

    #[tokio::test]
    async fn missing_stock_photos_never_leave_the_folder() {
        let c = conversion_with_sql(
            V32,
            &["UPDATE Stock SET Photo = '..\\..\\secret.jpg', Photo2 = 'C:\\x\\y.jpg', Photo3 = '..' WHERE id = 1"],
        )
        .await;
        let photos: Vec<_> = c
            .files
            .iter()
            .filter(|f| f.legacy_source == "Stock.Photo" && f.legacy_key.starts_with("1/"))
            .collect();
        assert_eq!(photos.len(), 3);
        for f in photos {
            let text = f.source.to_string_lossy().into_owned();
            assert!(!text.split('/').any(|s| s == ".."), "{text}");
            assert!(
                !text.starts_with('/') && !text.contains(':') && !text.contains('\\'),
                "{text}"
            );
            assert!(text.starts_with("settings/Stock/Photos/"), "{text}");
        }
    }

    #[tokio::test]
    async fn legacy_discount_is_added_back_to_the_final_price() {
        let c = conversion_with_sql(
            V32,
            &["UPDATE Catalog SET okonchatelnaya_stoimost_remonta='4500', Skidka='500' WHERE id=1"],
        )
        .await;
        let o = order(&c.bundle, 1);
        assert_eq!((o.final_price, o.discount), (Some(rub(5000)), rub(500)));
        let warning = c
            .warnings
            .list()
            .iter()
            .find(|w| w.code.as_str() == "discount_added" && w.key == "1")
            .unwrap();
        assert_eq!(
            (warning.source.as_str(), warning.field.as_str()),
            ("Catalog", "Skidka")
        );
        assert_eq!(warning.code.severity(), Severity::Info);
        assert!(warning.value.contains("4500") && warning.value.contains("500"));
        let raw = &c
            .bundle
            .legacy_rows
            .iter()
            .find(|r| r.source == "Catalog" && r.source_key == "1")
            .unwrap()
            .raw;
        assert_eq!(raw["okonchatelnaya_stoimost_remonta"], "4500");
        assert_eq!(raw["Skidka"], "500");
    }

    #[tokio::test]
    async fn legacy_discount_without_a_price() {
        for (text, price) in [
            ("0", Some(Money::ZERO)),
            ("", Some(Money::ZERO)),
            ("abc", None),
        ] {
            let c = conversion_with_sql(
                V32,
                &[&format!("UPDATE Catalog SET okonchatelnaya_stoimost_remonta='{text}', Skidka='500' WHERE id IN (1, 2)")],
            ).await;
            let issued = order(&c.bundle, 1);
            assert_eq!((issued.final_price, issued.discount), (price, Money::ZERO));
            assert!(warned(&c, "discount_dropped", "Catalog", "1").is_some());
            let open = order(&c.bundle, 2);
            assert_eq!((open.final_price, open.discount), (None, rub(500)));
            assert!(warned(&c, "discount_dropped", "Catalog", "2").is_none());
        }
    }

    #[tokio::test]
    async fn legacy_discount_respects_the_price_limit_and_overflow() {
        use mw_domain::payment::MAX_PAYMENT;
        let c = conversion_with_sql(
            V32,
            &[
                "UPDATE Catalog SET okonchatelnaya_stoimost_remonta='999999999,99', Skidka='0,01' WHERE id=1",
                "UPDATE Catalog SET okonchatelnaya_stoimost_remonta='999999999,98', Skidka='0,01' WHERE id=2",
                "UPDATE Catalog SET okonchatelnaya_stoimost_remonta='92233720368547758,07', Skidka='1' WHERE id=3",
            ],
        ).await;
        for (id, price) in [(1, MAX_PAYMENT), (3, Money::from_kopecks(i64::MAX))] {
            let o = order(&c.bundle, id);
            assert_eq!((o.final_price, o.discount), (Some(price), Money::ZERO));
            assert!(warned(&c, "discount_dropped", "Catalog", &id.to_string()).is_some());
        }
        let o = order(&c.bundle, 2);
        assert_eq!(
            (o.final_price, o.discount),
            (Some(MAX_PAYMENT), Money::from_kopecks(1))
        );
    }

    #[tokio::test]
    async fn unparseable_final_price_stays_empty_even_when_issued() {
        let c = conversion_with_sql(
            V32,
            &["UPDATE Catalog SET okonchatelnaya_stoimost_remonta = 'abc' WHERE id = 1"],
        )
        .await;
        assert_eq!(order(&c.bundle, 1).final_price, None);
        assert!(warned(&c, "money_unparsed", "Catalog", "1").is_some());
    }

    #[tokio::test]
    async fn merged_restored_client_takes_first_non_empty_address() {
        let c = conversion_with_sql(
            crate::fixture::FixtureVersion::V26,
            &["UPDATE Catalog SET Adress = 'Мира, 1' WHERE id = 8"],
        )
        .await;
        let b = &c.bundle;
        assert_eq!(order(b, 8).client_id, order(b, 1).client_id);
        assert_eq!(client(b, order(b, 1).client_id).address, "Мира, 1");
    }

    #[tokio::test]
    async fn unknown_table_rows_have_unique_keys_and_duplicates_list_client_ids() {
        let c = conversion_with_sql(
            V32,
            &[
                "CREATE TABLE Junk (id TEXT, v TEXT)",
                "INSERT INTO Junk VALUES (' 1', 'a'), ('1', 'b'), ('1', 'c')",
                "UPDATE HistoryBD SET WHAT = 'Удаление' WHERE id = 3",
            ],
        )
        .await;
        let keys: Vec<_> = c
            .bundle
            .legacy_rows
            .iter()
            .filter(|r| r.source == "Junk")
            .map(|r| r.source_key.clone())
            .collect();
        assert_eq!(keys.len(), 3);
        assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(
            order(&c.bundle, 8).deleted_at,
            Some(dt("2015-03-16 12:00:00"))
        );
        assert_eq!(
            warned(&c, "client_duplicates", "ClientsMap", "").as_deref(),
            Some("1, 5")
        );
    }

    fn dictionary(c: &super::Conversion, kind: mw_domain::dictionary::DictionaryKind) -> Vec<&str> {
        c.bundle
            .dictionary
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, values)| values.iter().map(String::as_str).collect())
            .unwrap()
    }

    fn standard(kind: mw_domain::dictionary::DictionaryKind) -> Vec<&'static str> {
        mw_domain::dictionary::DEFAULT_DICTIONARY
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, values)| values.to_vec())
            .unwrap()
    }

    /// Справочники — из значений хотя бы двух заказов (по числу заказов), затем значения файлов
    /// (или стандартные MyWork 3), которых среди них нет.
    #[tokio::test]
    async fn dictionaries_come_from_orders_then_from_files() {
        use mw_domain::dictionary::DictionaryKind::*;
        let c = conversion_of(V32).await;
        // «Nokia» только в заказах (nokia, Nokia, Nokia) — одно значение, частое написание, первым;
        // «SAMSUNG» в заказах — «Samsung» из файла; «LG»/«Lg» поровну — первое, заглавные не
        // мешают; «Бренд 9», «Бренд 10» — по одному заказу, не в справочнике; «apple» — тоже один
        // заказ, но «Apple» есть в файле — в конце; удалённый заказ №8 не считается.
        assert_eq!(dictionary(&c, Brand), ["Nokia", "Samsung", "LG", "Apple"]);
        // Пункт списка — хотя бы из двух заказов: «Нет изображения/ » (№1) и «нет изображения/ »
        // (№3) — одно значение с написанием `neispravnost.txt`; «Шумит/ » (№1) и «Шумит.» (№2) — одно;
        // «Течёт» (дважды в одном заказе) — нет; «Не включается/ » (№5) — то же значение, что в файле,
        // без повтора.
        assert_eq!(
            dictionary(&c, Malfunction),
            ["Нет изображения", "Шумит", "Не включается"]
        );
        // Выполненные работы — по строкам; состояние — через запятую.
        let mut work = vec!["Чистка"];
        work.extend(standard(WorkDone).into_iter().filter(|v| *v != "Чистка"));
        assert_eq!(dictionary(&c, WorkDone), work);
        let mut condition = vec!["Царапины"];
        condition.extend(standard(Condition).into_iter().filter(|v| *v != "Царапины"));
        assert_eq!(dictionary(&c, Condition), condition);
        // Комплектность, склеенная из строк списка MyWork 2: «Аппарат» — в трёх заказах.
        let mut completeness = vec!["Аппарат"];
        completeness.extend(standard(Completeness));
        assert_eq!(dictionary(&c, Completeness), completeness);
        // Гарантия: «90» и «90 дней» — один срок в двух заказах, написание с единицей, первым;
        // «30 дней» и «3 мес» — по одному заказу (значения файла остаются); «0» — не значение.
        assert_eq!(
            dictionary(&c, Warranty),
            ["90 дней", "30 дней", "3 месяца", "Без гарантии"]
        );
        // «Откуда узнали» — из клиентов: «Интернет»/«интернет» — одно значение со стандартным
        // написанием; «Источник N» — у одного клиента, нет.
        let mut sources = vec!["Интернет"];
        sources.extend(
            standard(ClientSource)
                .into_iter()
                .filter(|v| *v != "Интернет"),
        );
        assert_eq!(dictionary(&c, ClientSource), sources);
        // «Устройство N», «ЦВЕТ N» — у каждого заказа своё: стандартные значения, затем значения
        // списков склада, которых среди них нет («ПЛАНШЕТ», «ЗОЛОТОЙ» — уже есть).
        let mut devices = standard(DeviceType);
        devices.push("ЭЛЕКТРОСАМОКАТ");
        assert_eq!(dictionary(&c, DeviceType), devices);
        let mut colors = standard(Color);
        colors.push("БРОНЗОВЫЙ");
        assert_eq!(dictionary(&c, Color), colors);
        // Типы запчастей — список склада `Stock/TypeOvZIP.txt`, затем типы позиций склада.
        assert_eq!(
            dictionary(&c, PartType),
            ["АККУМУЛЯТОР", "ДИСПЛЕЙ", "Дисплеи"]
        );
        assert!(dictionary(&c, Master).is_empty());
        assert_eq!(dictionary(&c, ClientPart), standard(ClientPart));
        assert_eq!(dictionary(&c, CashIncome), standard(CashIncome));
        assert_eq!(dictionary(&c, CashExpense), standard(CashExpense));

        // «Значений из одного заказа» — только не попавшие в справочник: «apple» (бренд), «Не
        // включается» (неисправность), «Замена дисплея» (стандартная работа), «30 дней» и «3 мес»
        // (гарантии файла) — из одного заказа, но в справочнике есть и не считаются.
        let info: Vec<(&str, &str)> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code.as_str() == "dictionary_from_orders")
            .map(|w| (w.key.as_str(), w.value.as_str()))
            .collect();
        assert_eq!(
            info,
            [
                (
                    "Типы устройств",
                    "из заказов — 0, стандартных — 8, значений из одного заказа — 10, \
                     со склада — 1"
                ),
                (
                    "Бренды",
                    "из заказов — 3, из файла — 1, значений из одного заказа — 2"
                ),
                (
                    "Цвета",
                    "из заказов — 0, стандартных — 8, значений из одного заказа — 10, \
                     со склада — 1"
                ),
                ("Типы запчастей", "из файла — 2, со склада — 1"),
                (
                    "Комплектность",
                    "из заказов — 1, стандартных — 7, пунктов из одного заказа — 9, \
                     заказов с переписанным полем — 2"
                ),
                (
                    "Состояние",
                    "из заказов — 1, стандартных — 4, пунктов из одного заказа — 9, \
                     заказов с переписанным полем — 1"
                ),
                (
                    "Неисправности",
                    "из заказов — 2, из файла — 1, пунктов из одного заказа — 6, \
                     заказов с переписанным полем — 4"
                ),
                (
                    "Выполненные работы",
                    "из заказов — 1, стандартных — 5, пунктов из одного заказа — 8, \
                     заказов с переписанным полем — 1"
                ),
                (
                    "Откуда узнали",
                    "из клиентов — 1, стандартных — 4, значений у одного клиента — 7"
                ),
                (
                    "Гарантия",
                    "из заказов — 1, из файла — 3, значений из одного заказа — 0"
                ),
            ]
        );
    }

    #[tokio::test]
    async fn decimal_commas_do_not_tear_dictionary_values() {
        use mw_domain::dictionary::DictionaryKind::WorkDone;
        let c = crate::test_support::conversion_with_sql(V32, &[
            "UPDATE Catalog SET vipolnenie_raboti = 'Замена АКБ 3,7 В, Чистка' WHERE id IN (1, 2)",
        ]).await;
        let work = dictionary(&c, WorkDone);
        assert!(
            work.contains(&"Замена АКБ 3.7 В") && work.contains(&"Чистка"),
            "{work:?}"
        );
        assert!(!work.contains(&"Замена АКБ 3") && !work.contains(&"7 В"));
        assert_eq!(order(&c.bundle, 1).work_done, "Замена АКБ 3,7 В, Чистка");
    }

    #[tokio::test]
    async fn list_file_lines_with_commas_become_separate_items() {
        use crate::test_support::{conversion_with_files, cp1251};
        use mw_domain::dictionary::DictionaryKind::{
            Completeness, Condition, Malfunction, WorkDone,
        };
        let c = conversion_with_files(
            V32,
            &[
                (
                    "settings/sostoyaniePriema.txt",
                    &cp1251("Не бит, не крашен\r\nСколы\r\n"),
                ),
                (
                    "settings/komplektonst.txt",
                    &cp1251("Чехол, 2\r\nПлёнка 5,5\r\n"),
                ),
            ],
        )
        .await;
        assert_eq!(
            dictionary(&c, Condition),
            ["Царапины", "Не бит", "не крашен", "Сколы"]
        );
        assert_eq!(
            dictionary(&c, Completeness),
            ["Аппарат", "Чехол", "Плёнка 5.5"]
        );
        for kind in [Condition, Completeness, Malfunction, WorkDone] {
            assert!(dictionary(&c, kind).iter().all(|v| !v.contains(',')));
        }
    }

    /// Поля-списки MyWork 2 («пункт/ », строки, «пункт, », пункты подряд) — в виде MyWork 3
    /// «пункт, пункт»; точка в конце текста остаётся; исходный текст — в исходной строке заказа.
    #[tokio::test]
    async fn list_fields_take_the_form_of_mywork3() {
        let c = conversion_of(V32).await;
        let b = &c.bundle;
        let lists = |id| {
            let o = order(b, id);
            (
                o.malfunction.as_str(),
                o.work_done.as_str(),
                o.device_condition.as_str(),
                o.completeness.as_str(),
            )
        };
        assert_eq!(
            lists(1),
            (
                "Нет изображения, Шумит",
                "Замена дисплея, Чистка",
                "Состояние 1",
                "Аппарат, АКБ"
            )
        );
        assert_eq!(
            lists(2),
            ("Шумит.", "Чистка", "Царапины, Потёртости", "Аппарат")
        );
        assert_eq!(
            lists(3),
            (
                "нет изображения",
                "Работа 3",
                "царапины",
                "Аппарат, Зарядное устройство"
            )
        );
        assert_eq!(order(b, 4).malfunction, "Течёт, течёт");
        assert_eq!(order(b, 6).work_done, "Замена АКБ 3,7 В");
        let raw = b
            .legacy_rows
            .iter()
            .find(|r| r.source == "Catalog" && r.source_key == "1")
            .unwrap();
        assert_eq!(raw.raw["polomka"], "Нет изображения/ Шумит/ ");
        assert_eq!(raw.raw["vipolnenie_raboti"], "Замена дисплея\r\nЧистка\r\n");
        assert_eq!(raw.raw["komplektonst"], "АппаратАКБ");
    }

    /// Свой `komplektonst.txt` без «Аппарат» и «АКБ»: склейка из стартовых строк MyWork 2 (до правки
    /// файла) всё равно делится.
    #[tokio::test]
    async fn completeness_glued_from_the_starter_lines_splits_after_the_file_was_edited() {
        use mw_domain::dictionary::DictionaryKind::Completeness;
        let c = crate::test_support::conversion_with_files(
            V32,
            &[(
                "settings/komplektonst.txt",
                crate::test_support::cp1251("Чехол\r\nПлёнка\r\n").as_slice(),
            )],
        )
        .await;
        assert_eq!(order(&c.bundle, 1).completeness, "Аппарат, АКБ");
        assert_eq!(dictionary(&c, Completeness), ["Аппарат", "Чехол", "Плёнка"]);
    }

    /// Мастер по умолчанию без букв (`MasterDefault=?`) — не мастер, строка в отчёте.
    #[tokio::test]
    async fn a_default_master_without_letters_is_reported() {
        let c = crate::test_support::conversion_with_text(V32, "Config.ini", &|text| {
            text.replace("MasterDefault=ПЕТРОВ", "MasterDefault=?")
        })
        .await;
        assert_eq!(c.bundle.settings.default_master, None);
        let junk: Vec<_> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code.as_str() == "master_name_junk")
            .map(|w| {
                (
                    w.source.as_str(),
                    w.key.as_str(),
                    w.field.as_str(),
                    w.value.as_str(),
                )
            })
            .collect();
        assert!(
            junk.contains(&(
                "Config.ini",
                "[WD-WCC123] MasterDefault",
                "MasterDefault",
                "?"
            )),
            "{junk:?}"
        );
    }

    /// Имя мастера без букв — не мастер: в отчёте одной строкой на написание (с числом заказов),
    /// строка файла мастеров без букв — тоже.
    #[tokio::test]
    async fn master_names_without_letters_are_reported_not_listed() {
        let c = conversion_of(V32).await;
        assert_eq!(c.bundle.masters, ["ПЕТРОВ", "СИДОРОВ"]);
        assert_eq!(order(&c.bundle, 9).master, "-");
        let junk: Vec<(&str, &str, &str, &str, &str)> = c
            .warnings
            .list()
            .iter()
            .filter(|w| w.code.as_str() == "master_name_junk")
            .map(|w| {
                (
                    w.source.as_str(),
                    w.key.as_str(),
                    w.field.as_str(),
                    w.value.as_str(),
                    w.message.as_str(),
                )
            })
            .collect();
        assert_eq!(
            junk,
            [
                (
                    "file",
                    "settings/masters.txt",
                    "",
                    "--",
                    "Строка без букв — не мастер."
                ),
                (
                    "Catalog",
                    "",
                    "master",
                    "-",
                    "Заказов: 2. В имени нет букв: мастер не назначен, текст в заказах остался."
                ),
            ]
        );
    }
}
