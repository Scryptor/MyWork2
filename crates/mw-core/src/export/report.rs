//! Excel-файл отчёта по заказам: листы «Итоги», разрез и «Заказы».

use mw_domain::money::Money;
use mw_domain::permission::Permission;

use super::xlsx::{Cell, Column, Sheet, workbook};
use super::{EXPORT_ROWS_MAX, ExportFile, XLSX_CONTENT_TYPE, ensure_rows, period_label};
use crate::reports::orders::{ReportOrderRow, ReportRows, groups};
use crate::reports::point_title;
use crate::{Actor, Core, CoreError, OrderReport, ReportFilter, ReportGroupBy, ReportTotals};

const ASCII_NAME: &str = "report.xlsx";

/// Подписи заданных фильтров для листа «Итоги»; пустой фильтр не попадает.
#[derive(Default)]
struct FilterLabels {
    service_point: Option<String>,
    master: Option<String>,
    device_type: Option<String>,
    brand: Option<String>,
    source: Option<String>,
}

fn file_name(filter: &ReportFilter) -> String {
    let period = period_label(filter.from, filter.to).unwrap_or_else(|| "за всё время".to_owned());
    format!("Отчёт по заказам {period}.xlsx")
}

/// Значение текстового фильтра без пробелов по краям; пустое — «нет фильтра».
fn given(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

fn count(n: u64) -> Cell {
    Cell::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn totals_cells(t: &ReportTotals) -> Vec<Cell> {
    vec![
        count(t.orders),
        count(t.without_repair),
        Cell::Money(t.revenue),
        Cell::Money(t.costs),
        Cell::Money(t.profit),
        Cell::Money(t.master_pay),
        Cell::Money(t.waiver),
        Cell::Money(t.buyout),
        Cell::Money(t.workshop),
    ]
}

fn format_share(bps: u16) -> String {
    let fraction = format!("{:02}", bps % 100);
    let decimal = fraction.trim_end_matches('0');
    let percent = bps / 100;
    if decimal.is_empty() {
        format!("{percent} %")
    } else {
        format!("{percent},{decimal} %")
    }
}

fn finance_rows(
    rows: &mut Vec<Vec<Cell>>,
    finance: &crate::OrderFinance,
    all_points: bool,
    data: &ReportRows,
) {
    let money =
        |label: &str, amount: Money| vec![Cell::Text(label.to_owned()), Cell::Money(amount)];
    let text = |label: &str, value: String| vec![Cell::Text(label.to_owned()), Cell::Text(value)];
    for p in &finance.periods {
        let dates = period_label(p.from, p.to).unwrap_or_else(|| "За всё время".into());
        let mode = match p.mode {
            crate::FinanceMode::Orders => "По заказам",
            crate::FinanceMode::Shares => "По долям",
        };
        rows.push(text(&format!("Расчёт · {dates}"), mode.into()));
        rows.push(money("Прибыль по заказам", p.profit));
        for expense in p.costs.iter().filter(|c| c.included) {
            rows.push(money(
                &format!("Расход · {}", expense.category),
                expense.amount,
            ));
        }
        for r in &p.reserves {
            let mut label = format!("Резерв · {} · {}", super::dmy(r.day), r.name);
            if all_points {
                let point = match r.point_id {
                    0 => "Общая касса".to_owned(),
                    id => data
                        .point_label(id)
                        .unwrap_or_else(|| format!("Точка № {id}")),
                };
                label.push_str(" · ");
                label.push_str(&point);
            }
            rows.push(money(&label, r.amount));
        }
        if p.mode == crate::FinanceMode::Shares {
            rows.push(money("К распределению", p.after_expenses.max(Money::ZERO)));
        }
        for payout in &p.payouts {
            let name = match payout.bps {
                Some(bps) => format!("{} · {}", payout.name, format_share(bps)),
                None => format!("{} · разные ставки", payout.name),
            };
            rows.push(money(&name, payout.amount));
        }
        if finance.periods.len() > 1 {
            rows.push(money("Начислено за часть периода", p.paid));
            rows.push(money("Остаток за часть периода", p.workshop));
        }
    }
    rows.push(money("Общие расходы и резервы", finance.expenses));
    rows.push(money("Начислено по расчёту", finance.paid));
    rows.push(money("Остаётся мастерской", finance.workshop));
}

fn has_shares(report: &OrderReport) -> bool {
    report.finance.as_ref().is_some_and(|f| {
        f.periods
            .iter()
            .any(|p| p.mode == crate::FinanceMode::Shares)
    })
}

fn master_heading(shares: bool) -> &'static str {
    if shares {
        "Справочно · оплата по заказам"
    } else {
        "Оплата мастеру"
    }
}

fn workshop_heading(shares: bool) -> &'static str {
    if shares {
        "Справочно · мастерской по заказам до общих расходов"
    } else {
        "Мастерской до общих расходов"
    }
}

fn summary_sheet(filter: &ReportFilter, report: &OrderReport, data: &ReportRows) -> Sheet {
    let labels = data.filter_labels(filter);
    let text = |s: &str| Cell::Text(s.to_owned());
    let t = &report.totals;
    let mut rows = vec![vec![
        text("Период"),
        text(&period_label(filter.from, filter.to).unwrap_or_else(|| "За всё время".to_owned())),
    ]];
    for (title, label) in [
        ("Точка", &labels.service_point),
        ("Мастер", &labels.master),
        ("Тип устройства", &labels.device_type),
        ("Бренд", &labels.brand),
        ("Источник", &labels.source),
    ] {
        if let Some(label) = label {
            rows.push(vec![text(title), text(label)]);
        }
    }
    let money = |title: &str, m: Money| vec![text(title), Cell::Money(m)];
    rows.extend([
        vec![text("Заказов"), count(t.orders)],
        vec![text("Из них без ремонта"), count(t.without_repair)],
        money("Выручка", t.revenue),
        money("Скидки", t.discounts),
        money("Уступки", t.waiver),
        money("Согласовано к выплате за выкуп", t.buyout),
        money("Затраты", t.costs),
        money("Прибыль", t.profit),
        money(
            if has_shares(report) {
                "Справочно · оплата по заказам"
            } else {
                "Оплата мастерам"
            },
            t.master_pay,
        ),
        money(workshop_heading(has_shares(report)), t.workshop),
        vec![
            text("Повтор неисправности без проверки гарантии"),
            count(t.repeat_defects),
        ],
        vec![text("Проверки гарантии"), count(t.warranty_cases)],
        vec![text("Гарантия подтверждена"), count(t.warranty_covered)],
        vec![text("Негарантийные случаи"), count(t.warranty_rejected)],
        vec![
            text("Неисправность не обнаружена"),
            count(t.warranty_no_fault),
        ],
        money("Затраты по гарантии", t.warranty_costs),
        money(
            "Выручка за дополнительные работы по гарантии",
            t.warranty_extras,
        ),
        vec![
            text("Процент мастера"),
            match report.master_percents.as_slice() {
                [] => text("—"),
                [percent] => Cell::Text(format!("{percent} %")),
                _ => text("Разные ставки"),
            },
        ],
    ]);
    if let Some(finance) = &report.finance {
        finance_rows(&mut rows, finance, filter.service_point_id.is_none(), data);
    }
    Sheet {
        name: "Итоги".into(),
        columns: vec![Column::new("Показатель"), Column::new("Значение")],
        rows,
        total: None,
    }
}

fn group_sheet(by: ReportGroupBy, report: &OrderReport) -> Sheet {
    let (name, first) = match by {
        ReportGroupBy::Master => ("По мастерам", "Мастер"),
        ReportGroupBy::ServicePoint => ("По точкам", "Точка"),
        ReportGroupBy::DeviceType => ("По типам", "Тип устройства"),
        ReportGroupBy::Brand => ("По брендам", "Бренд"),
        ReportGroupBy::Source => ("По источникам", "Источник"),
    };
    let row = |label: &str, t: &ReportTotals| {
        let mut cells = vec![Cell::Text(label.to_owned())];
        cells.extend(totals_cells(t));
        cells
    };
    Sheet {
        name: name.into(),
        columns: [
            first,
            "Заказов",
            "Без ремонта",
            "Выручка",
            "Затраты",
            "Прибыль",
            master_heading(has_shares(report)),
            "Уступки",
            "Согласовано к выплате за выкуп",
            workshop_heading(has_shares(report)),
        ]
        .map(Column::new)
        .into(),
        rows: report
            .groups
            .iter()
            .map(|g| row(&g.label, &g.totals))
            .collect(),
        total: Some(row("Итого", &report.totals)),
    }
}

fn orders_sheet(rows: &[ReportOrderRow], shares: bool) -> Sheet {
    let text = |s: &str| Cell::Text(s.to_owned());
    Sheet {
        name: "Заказы".into(),
        columns: [
            "№ заказа",
            "Принят",
            "Выдан",
            "Дней в сервисе",
            "Клиент",
            "Телефон",
            "Тип устройства",
            "Бренд",
            "Модель",
            "Неисправность",
            "Выполненные работы",
            "Мастер",
            "Точка",
            "Источник",
            "Итог",
            "Скидка",
            "За срочность",
            "Затраты",
            "Прибыль",
            master_heading(shares),
            "Без ремонта",
            "Уступка",
            "Согласовано к выплате за выкуп",
            "Выручка",
            "Исходный заказ",
            "Обращение",
            "Процент мастера",
            workshop_heading(shares),
        ]
        .map(Column::new)
        .into(),
        rows: rows
            .iter()
            .map(|r| {
                vec![
                    Cell::Int(r.id),
                    Cell::Time(r.received_at),
                    r.issued_at.map_or(Cell::Empty, Cell::TimeWithSeconds),
                    r.issued_at.map_or(Cell::Empty, |at| {
                        Cell::Int((at.date() - r.received_at.date()).num_days())
                    }),
                    text(&r.client_name),
                    text(&r.phone),
                    text(&r.device_type),
                    text(&r.brand),
                    text(&r.model),
                    text(&r.malfunction),
                    text(&r.work_done),
                    text(&r.master),
                    Cell::Text(point_title(&r.service_point, r.service_point_archived)),
                    text(&r.source),
                    Cell::Money(r.price),
                    Cell::Money(r.discount),
                    Cell::Money(r.urgency_fee),
                    Cell::Money(r.costs),
                    Cell::Money(r.profit),
                    Cell::Money(r.master_pay),
                    if r.without_repair {
                        text("да")
                    } else {
                        Cell::Empty
                    },
                    Cell::Money(r.waiver),
                    Cell::Money(r.buyout),
                    Cell::Money(r.revenue),
                    r.related_order_id.map_or(Cell::Empty, Cell::Int),
                    if let Some(state) = r.warranty_state {
                        text(state.label())
                    } else if r.related_order_id.is_some() {
                        text("Повтор неисправности")
                    } else {
                        Cell::Empty
                    },
                    r.master_percent
                        .map_or(Cell::Empty, |p| Cell::Text(format!("{p} %"))),
                    Cell::Money(r.workshop),
                ]
            })
            .collect(),
        total: None,
    }
}

impl ReportRows {
    /// Подписи фильтров: как у групп (самое частое написание, «(в архиве)»); если заказов нет —
    /// название из справочника или то, что передано.
    fn filter_labels(&self, filter: &ReportFilter) -> FilterLabels {
        // Фильтр оставил в отчёте одну группу этого разреза.
        let from_rows = |by: ReportGroupBy| {
            groups(by, &self.rows)
                .ok()
                .and_then(|g| g.into_iter().next())
                .map(|g| g.label)
        };
        let mut labels = FilterLabels::default();
        if let Some(id) = filter.service_point_id {
            labels.service_point = Some(
                from_rows(ReportGroupBy::ServicePoint)
                    .or_else(|| self.point_label(id))
                    .unwrap_or_else(|| id.to_string()),
            );
        }
        if let Some(id) = filter.master_user_id {
            labels.master = Some(
                from_rows(ReportGroupBy::Master)
                    .or_else(|| self.filter_master.clone())
                    .unwrap_or_else(|| id.to_string()),
            );
        }
        for (value, by, slot) in [
            (
                &filter.device_type,
                ReportGroupBy::DeviceType,
                &mut labels.device_type,
            ),
            (&filter.brand, ReportGroupBy::Brand, &mut labels.brand),
            (&filter.source, ReportGroupBy::Source, &mut labels.source),
        ] {
            if let Some(raw) = given(value) {
                *slot = Some(from_rows(by).unwrap_or_else(|| raw.to_owned()));
            }
        }
        labels
    }
}

impl Core {
    /// Отчёт по заказам файлом Excel; нужны права «Отчёты» и «Выгрузка» (лист «Заказы» несёт
    /// клиентов и телефоны). Листы: «Итоги», разрез и «Заказы».
    pub async fn order_report_xlsx(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
    ) -> Result<ExportFile, CoreError> {
        actor.require(Permission::ReportsView)?;
        actor.require(Permission::DataExport)?;
        let (report, data) = self.report_with_rows(actor, filter, true).await?;
        ensure_rows(data.rows.len(), EXPORT_ROWS_MAX)?;
        let summary = summary_sheet(filter, &report, &data);
        ensure_rows(summary.rows.len(), EXPORT_ROWS_MAX)?;
        let sheets = [
            summary,
            group_sheet(filter.group_by, &report),
            orders_sheet(&data.rows, has_shares(&report)),
        ];
        let currency = self.settings().currency_symbol.clone();
        let bytes = self
            .export_gate
            .run(move || workbook(&sheets, &currency))
            .await??;
        Ok(ExportFile {
            name: file_name(filter),
            ascii_name: ASCII_NAME,
            content_type: XLSX_CONTENT_TYPE,
            bytes,
        })
    }
}
