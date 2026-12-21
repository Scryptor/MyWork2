//! Excel-файл со списком заказов: те же строки и порядок, что у `Core::list_orders`.

use std::collections::HashMap;

use mw_db::entity::{service_point, status};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::settlement::SettlementKind;
use sea_orm::EntityTrait;

use super::xlsx::{Cell, Column, Sheet, workbook};
use super::{EXPORT_ROWS_MAX, ExportFile, XLSX_CONTENT_TYPE, dmy, ensure_rows};
use crate::{Actor, Core, CoreError, OrderFilter, OrderListItem, OrderSettlement, OrderSort};

const ASCII_NAME: &str = "orders.xlsx";

const COLUMNS: [&str; 34] = [
    "№ заказа",
    "Принят",
    "Статус",
    "Выдан",
    "Точка",
    "Клиент",
    "Телефон",
    "Тип устройства",
    "Бренд",
    "Модель",
    "Серийный номер",
    "Неисправность",
    "Выполненные работы",
    "Мастер",
    "Оценка от",
    "Оценка до",
    "Итог",
    "Скидка",
    "За срочность",
    "Предоплата",
    "Расходы",
    "Запчасти",
    "К оплате",
    "Оплачено",
    "Остаток",
    "Гарантия",
    "Штрихкод",
    "Уступка",
    "Согласовано к выплате за выкуп",
    "Стоимость услуг",
    "Приёмщик",
    "Выдал",
    "Отметки",
    "Себестоимость",
];

fn overflow() -> CoreError {
    CoreError::Internal("сумма заказа не помещается в число".to_owned())
}

fn optional(money: Option<Money>) -> Cell {
    money.map_or(Cell::Empty, Cell::Money)
}

impl Core {
    /// Заказы файлом Excel: условия и порядок как у списка, без страниц; нужно право
    /// «Выгрузка». Больше `EXPORT_ROWS_MAX` строк — ошибка `rows`/`too_many_rows`.
    pub async fn export_orders_xlsx(
        &self,
        actor: &Actor,
        filter: &OrderFilter,
        sort: OrderSort,
    ) -> Result<ExportFile, CoreError> {
        actor.require(Permission::DataExport)?;
        let max = u64::try_from(EXPORT_ROWS_MAX).unwrap_or(u64::MAX);
        let items = self
            .list_orders_capped(actor, filter, sort, max.saturating_add(1))
            .await?;
        ensure_rows(items.len(), EXPORT_ROWS_MAX)?;
        let statuses: HashMap<i64, String> = status::Entity::find()
            .all(&self.db)
            .await?
            .into_iter()
            .map(|s| (s.id, s.name))
            .collect();
        let points: HashMap<i64, String> = service_point::Entity::find()
            .all(&self.db)
            .await?
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect();

        let mut rows = Vec::with_capacity(items.len());
        for item in &items {
            rows.push(order_row(item, &statuses, &points)?);
        }
        let sheet = Sheet {
            name: "Заказы".into(),
            columns: COLUMNS.map(Column::new).into(),
            rows,
            total: None,
        };
        let currency = self.settings().currency_symbol.clone();
        let sheets = [sheet];
        let bytes = self
            .export_gate
            .run(move || workbook(&sheets, &currency))
            .await??;
        Ok(ExportFile {
            name: format!("Заказы {}.xlsx", dmy(self.now().date())),
            ascii_name: ASCII_NAME,
            content_type: XLSX_CONTENT_TYPE,
            bytes,
        })
    }
}

fn order_row(
    item: &OrderListItem,
    statuses: &HashMap<i64, String>,
    points: &HashMap<i64, String>,
) -> Result<Vec<Cell>, CoreError> {
    let text = |s: &str| Cell::Text(s.to_owned());
    let m = &item.details;
    let flags = match (item.need_call, item.need_parts) {
        (true, true) => "Позвонить, Заказать запчасть",
        (true, false) => "Позвонить",
        (false, true) => "Заказать запчасть",
        (false, false) => "",
    };
    let open = OrderSettlement::default();
    let settlement = item.settlement.as_ref().unwrap_or(&open);
    let totals = settlement.totals(item.final_price, item.urgency_fee, item.discount, item.paid)?;
    let to_pay = optional(totals.due(item.prepayment).map_err(|_| overflow())?);
    let remaining = if settlement.kind == SettlementKind::Historical {
        text("—")
    } else {
        optional(totals.balance)
    };
    Ok(vec![
        Cell::Int(item.id),
        Cell::Time(item.received_at),
        text(statuses.get(&item.status_id).map_or("", String::as_str)),
        item.issued_at.map_or(Cell::Empty, Cell::Time),
        text(
            item.service_point_id
                .and_then(|id| points.get(&id))
                .map_or("", String::as_str),
        ),
        text(&item.client_name),
        text(&mw_domain::phone::display(
            &item.client_phone,
            item.client_phone_country.as_deref(),
        )),
        text(&item.device_type),
        text(&item.brand),
        text(&item.model),
        text(&item.serial),
        text(&item.malfunction),
        text(&m.work_done),
        text(&item.master),
        optional(item.estimate_from),
        optional(item.estimate_to),
        optional(item.final_price),
        Cell::Money(totals.discount),
        Cell::Money(item.urgency_fee),
        Cell::Money(item.prepayment),
        Cell::Money(m.extra_costs),
        Cell::Money(m.parts_cost),
        to_pay,
        Cell::Money(item.paid),
        remaining,
        text(&m.warranty),
        text(&item.barcode),
        Cell::Money(settlement.waiver),
        Cell::Money(settlement.buyout),
        optional(totals.service_revenue),
        text(item.received_by.as_ref().map_or("", |s| &s.name)),
        text(item.issued_by.as_ref().map_or("", |s| &s.name)),
        text(flags),
        Cell::Money(m.costs),
    ])
}
