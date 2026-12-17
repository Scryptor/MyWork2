//! Касса за период. Денежные ячейки остаются числами. Одна строка на перевод,
//! для сети его сумма видна отдельно, а изменение общего остатка равно нулю.
use super::xlsx::{Cell, Column, Sheet, workbook};
use super::{ExportFile, XLSX_CONTENT_TYPE, dmy};
use crate::{Actor, CashBook, CashFilter, CashGroup, CashLine, CashTotals, Core, CoreError};
use mw_domain::{cash::CashKind, money::Money, payment::PaymentMethod, permission::Permission};

fn text(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

fn period(filter: &CashFilter) -> String {
    match (filter.from, filter.to) {
        (Some(a), Some(b)) if a == b => dmy(a),
        (Some(a), Some(b)) => format!("{}–{}", dmy(a), dmy(b)),
        (Some(a), None) => format!("с {}", dmy(a)),
        (None, Some(b)) => format!("по {}", dmy(b)),
        _ => "за всё время".into(),
    }
}

fn method(value: Option<PaymentMethod>) -> &'static str {
    match value {
        Some(PaymentMethod::Cash) => "Наличные",
        Some(PaymentMethod::Card) => "Карта",
        Some(PaymentMethod::Transfer) => "Перевод",
        None => "Не указан",
    }
}

fn summary(filter: &CashFilter, book: &CashBook) -> Sheet {
    let point = match filter.point_id {
        None => "Все точки".to_owned(),
        Some(0) => "Без точки".to_owned(),
        Some(id) => book
            .by_point
            .first()
            .map(|p| p.label.clone())
            .unwrap_or_else(|| format!("Точка №{id}")),
    };
    let mut rows = vec![
        vec![text("Период"), text(&period(filter))],
        vec![text("Точка"), Cell::Text(point)],
    ];
    let all = &book.totals;
    let selected = &book.selected;
    for (name, value) in [
        ("Остаток на начало", all.opening),
        ("Приход", all.income),
        ("Расход", all.expense),
        ("Перемещения", all.transfer),
        ("Корректировки", all.adjustment),
        ("Остаток на конец", all.closing),
    ] {
        rows.push(vec![text(name), Cell::Money(value)]);
    }
    if book.estimated {
        rows.push(vec![
            text("История"),
            text("Часть точек определена по заказам при переносе"),
        ]);
    }
    for (label, value) in [
        ("Статья", filter.category.as_deref()),
        ("Сотрудник", filter.employee.as_deref()),
        ("Вид", filter.kind.map(CashKind::label_ru)),
        (
            "Способ",
            filter.method.as_ref().map(|v| method(v.parse().ok())),
        ),
        ("Поиск", filter.search.as_deref()),
    ] {
        if let Some(value) = value {
            rows.push(vec![
                text(label),
                text(if value.is_empty() {
                    "Не указано"
                } else {
                    value
                }),
            ]);
        }
    }
    rows.push(vec![
        text("Отобрано операций"),
        Cell::Int(i64::try_from(book.total).unwrap_or(i64::MAX)),
    ]);
    for (name, value) in [
        ("Приход в выборке", selected.income),
        ("Расход в выборке", selected.expense),
        ("Изменение по выбранным строкам", selected.closing),
    ] {
        rows.push(vec![text(name), Cell::Money(value)]);
    }
    Sheet {
        name: "Итоги".into(),
        columns: vec![Column::new("Показатель"), Column::new("Значение")],
        rows,
        total: None,
    }
}

fn breakdown(title: &str, label: &str, items: &[CashGroup], with_opening: bool) -> Sheet {
    let mut titles = vec![label];
    if with_opening {
        titles.push("На начало");
    }
    titles.extend([
        "Приход",
        "Расход",
        "Перемещения",
        "Корректировки",
        if with_opening {
            "На конец"
        } else {
            "Изменение"
        },
    ]);
    let rows = items
        .iter()
        .map(|group| {
            let CashTotals {
                opening,
                income,
                expense,
                transfer,
                adjustment,
                closing,
            } = group.totals;
            let mut values = vec![text(&group.label)];
            if with_opening {
                values.push(Cell::Money(opening));
            }
            values.extend([income, expense, transfer, adjustment, closing].map(Cell::Money));
            values
        })
        .collect();
    Sheet {
        name: title.into(),
        columns: titles.into_iter().map(Column::new).collect(),
        rows,
        total: None,
    }
}

fn line(row: CashLine, network: bool) -> Vec<Cell> {
    let transfer = row.target_point_id.is_some();
    let delta = if transfer && network {
        Money::ZERO
    } else {
        row.amount
    };
    let label = if row.kind == CashKind::Reverse && row.order_id.is_some() {
        "Отмена возврата"
    } else {
        row.kind.label_ru()
    };
    vec![
        Cell::Int(row.id),
        row.payment_time
            .map_or(Cell::Day(row.day), |t| Cell::Time(row.day.and_time(t))),
        Cell::Text(row.point),
        row.target_point.map_or(Cell::Empty, Cell::Text),
        text(label),
        Cell::Text(row.category),
        Cell::Text(row.contact),
        row.order_id.map_or(Cell::Empty, Cell::Int),
        text(method(row.method)),
        Cell::Money(delta),
        if transfer {
            Cell::Money(row.amount)
        } else {
            Cell::Empty
        },
        Cell::Text(row.employee),
        Cell::Text(row.received_by),
        Cell::Text(row.note),
        row.related_id.map_or(Cell::Empty, Cell::Int),
        row.expected.map_or(Cell::Empty, Cell::Money),
        row.counted.map_or(Cell::Empty, Cell::Money),
        Cell::TimeWithSeconds(row.created_at),
        if row.estimated {
            text("Да")
        } else {
            Cell::Empty
        },
    ]
}

fn sheets(filter: &CashFilter, book: CashBook) -> Vec<Sheet> {
    vec![
        summary(filter, &book),
        Sheet {
            name: "Операции".into(),
            columns: [
                "№",
                "Дата",
                "Точка",
                "В точку",
                "Операция",
                "Статья",
                "Клиент или контрагент",
                "№ заказа",
                "Способ",
                "Изменение остатка",
                "Перемещение со знаком",
                "Сотрудник",
                "Кто принял",
                "Примечание",
                "Связанная операция",
                "Ожидалось",
                "Пересчитано",
                "Внесено",
                "Точка по заказу",
            ]
            .into_iter()
            .map(Column::new)
            .collect(),
            rows: book
                .items
                .into_iter()
                .map(|r| line(r, filter.point_id.is_none()))
                .collect(),
            total: None,
        },
        breakdown("По способам", "Способ", &book.by_method, true),
        breakdown("По точкам", "Точка", &book.by_point, true),
        breakdown("По статьям", "Статья", &book.by_category, false),
        breakdown("По сотрудникам", "Сотрудник", &book.by_employee, false),
    ]
}

impl Core {
    pub async fn cash_book_xlsx(
        &self,
        actor: &Actor,
        filter: &CashFilter,
    ) -> Result<ExportFile, CoreError> {
        actor.require(Permission::CashView)?;
        actor.require(Permission::DataExport)?;
        let book = self.cash_snapshot(actor, filter, true).await?;
        let name = format!("Касса {}.xlsx", period(filter));
        let filter = filter.clone();
        let currency = self.settings().currency_symbol.clone();
        let bytes = self
            .export_gate
            .run(move || workbook(&sheets(&filter, book), &currency))
            .await??;
        Ok(ExportFile {
            name,
            ascii_name: "cash.xlsx",
            content_type: XLSX_CONTENT_TYPE,
            bytes,
        })
    }
}
