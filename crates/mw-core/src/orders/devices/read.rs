//! Сначала выбираем страницу идентификаторов, затем её историю несколькими общими запросами.
//! Данные о заказчике не входят в поиск аппаратов.
mod matches;
use super::{invalid, state};
use crate::orders::{
    list::{contains, o, st},
    update,
};
use crate::{Actor, Core, CoreError, OrderSettlement, Page, PageRequest};
use chrono::{Days, Months, NaiveDate, NaiveDateTime};
pub use matches::DeviceSerialMatch;
use mw_db::entity::{device, device_serial as serial, order, order_device as link, status};
use mw_domain::{
    money::Money,
    search::{like_contains, normalize_search},
    settlement::SettlementKind,
    status::StatusKind,
    warranty::WarrantyState,
};
use sea_orm::sea_query::{Condition, Expr, ExprTrait, Order as Sort, Query, SelectStatement};
use sea_orm::{ConnectionTrait, EntityTrait, FromQueryResult};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Default, Debug, Clone)]
pub struct DeviceFilter {
    pub query: String,
    pub client_id: Option<i64>,
    pub serial_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceWarranty {
    pub order_id: i64,
    pub until: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceSummary {
    pub id: String,
    pub version: i64,
    /// Заказ, из которого можно открыть историю в контексте выбранного клиента.
    pub anchor_id: i64,
    pub visit_count: u64,
    pub received_at: NaiveDateTime,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub color: String,
    pub serial: String,
    #[serde(default)]
    #[schema(required = true)]
    pub serial_kind: Option<crate::SerialKind>,
    pub previous_serials: Vec<String>,
    #[schema(required = true)]
    pub open_order_id: Option<i64>,
    pub active_warranties: Vec<DeviceWarranty>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceVisitDetails {
    pub malfunction: String,
    pub work_done: String,
    pub warranty: String,
    pub conclusion: String,
    #[schema(required = true)]
    pub price: Option<Money>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceVisit {
    pub order_id: i64,
    pub version: i64,
    pub received_at: NaiveDateTime,
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    pub status: String,
    pub other_client: bool,
    pub can_reference: bool,
    #[schema(required = true)]
    pub warranty_until: Option<NaiveDate>,
    #[schema(required = true)]
    pub related_order_id: Option<i64>,
    #[schema(required = true)]
    pub warranty_state: Option<WarrantyState>,
    /// Свободный текст и стоимость только в истории этого заказчика.
    #[schema(required = true)]
    pub details: Option<DeviceVisitDetails>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceHistory {
    pub device: DeviceSummary,
    pub note: String,
    pub visits: Vec<DeviceVisit>,
    // Другие заказы того же клиента. Совпадение само по себе не подтверждает привязку.
    #[serde(default)]
    #[schema(required = true)]
    pub serial_matches: Vec<DeviceSerialMatch>,
}

fn base() -> SelectStatement {
    let mut q = Query::select();
    q.from(link::Entity)
        .inner_join(
            order::Entity,
            o(order::Column::Id).equals((link::Entity, link::Column::OrderId)),
        )
        .and_where(o(order::Column::DeletedAt).is_null());
    q
}

fn device_id() -> Expr {
    Expr::col((link::Entity, link::Column::DeviceId))
}
fn serial_key() -> Expr {
    Expr::col((serial::Entity, serial::Column::SerialKey))
}

fn candidates(filter: &DeviceFilter, term: &str) -> SelectStatement {
    let mut q = base();
    if let Some(client) = filter.client_id {
        q.and_where(o(order::Column::ClientId).eq(client));
    }
    if !term.is_empty() {
        q.left_join(
            serial::Entity,
            o(order::Column::Id).equals((serial::Entity, serial::Column::OrderId)),
        );
        let mut matches = Condition::any().add(contains(serial_key(), &like_contains(term)));
        if !filter.serial_only {
            if let Ok(id) = term.trim_start_matches('№').trim().parse::<i64>() {
                matches = matches.add(o(order::Column::Id).eq(id));
            }
            let mut fields = Condition::all();
            for word in term.split_whitespace().take(16) {
                let pattern = like_contains(word);
                let mut part = Condition::any().add(contains(serial_key(), &pattern));
                for col in [
                    order::Column::DeviceTypeKey,
                    order::Column::BrandKey,
                    order::Column::ModelKey,
                ] {
                    part = part.add(contains(o(col), &pattern));
                }
                fields = fields.add(part);
            }
            matches = matches.add(fields);
        }
        q.cond_where(matches);
    }
    q
}

#[derive(FromQueryResult)]
struct Row {
    device_id: String,
    version: i64,
    order_version: i64,
    order_id: i64,
    client_id: i64,
    received_at: NaiveDateTime,
    issued_at: Option<NaiveDateTime>,
    device_type: String,
    brand: String,
    model: String,
    color: String,
    serial: String,
    serial_kind: Option<String>,
    kind: String,
    name: String,
    settlement_kind: String,
    warranty_days: Option<i32>,
    warranty_months: Option<i32>,
    related_order_id: Option<i64>,
    warranty_state: String,
}

impl Row {
    fn issued(&self) -> bool {
        self.kind == StatusKind::Issued.as_str()
    }
    fn can_reference(&self) -> bool {
        self.issued() && self.settlement_kind != SettlementKind::Buyout.as_str()
    }
    fn until(&self) -> Option<NaiveDate> {
        if !self.can_reference() {
            return None;
        }
        let date = self.issued_at?.date();
        match (self.warranty_days, self.warranty_months) {
            (Some(d), _) if d > 0 => date.checked_add_days(Days::new(d as u64)),
            (_, Some(m)) if m > 0 => date.checked_add_months(Months::new(m as u32)),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Visits {
    rows: Vec<Row>,
    serials: Vec<String>,
}

impl Visits {
    fn summary(&self, today: NaiveDate, client: Option<i64>) -> Result<DeviceSummary, CoreError> {
        let last = self
            .rows
            .first()
            .ok_or_else(|| invalid("У устройства нет доступных заказов"))?;
        let anchor = self
            .rows
            .iter()
            .find(|r| Some(r.client_id) == client)
            .unwrap_or(last);
        let mut seen = HashSet::from([mw_db::backfill::device_serial_key(&last.serial)]);
        let previous_serials = self
            .serials
            .iter()
            .filter(|s| seen.insert(mw_db::backfill::device_serial_key(s)))
            .cloned()
            .collect();
        Ok(DeviceSummary {
            id: last.device_id.clone(),
            version: last.version,
            anchor_id: anchor.order_id,
            visit_count: self.rows.len() as u64,
            received_at: anchor.received_at,
            device_type: last.device_type.clone(),
            brand: last.brand.clone(),
            model: last.model.clone(),
            color: last.color.clone(),
            serial: last.serial.clone(),
            serial_kind: crate::orders::types::serial_kind(last.serial_kind.as_deref()),
            previous_serials,
            open_order_id: self.rows.iter().find(|r| !r.issued()).map(|r| r.order_id),
            active_warranties: self
                .rows
                .iter()
                .filter_map(|r| {
                    Some(DeviceWarranty {
                        order_id: r.order_id,
                        until: r.until().filter(|d| *d >= today)?,
                    })
                })
                .collect(),
        })
    }
}

/// Без чек-листов, паролей, комментариев и контактов.
async fn load_rows(
    db: &impl ConnectionTrait,
    ids: &[String],
) -> Result<HashMap<String, Visits>, CoreError> {
    use order::Column as O;
    let mut out = HashMap::<String, Visits>::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut q = base();
    q.inner_join(
        device::Entity,
        device_id().equals((device::Entity, device::Column::Id)),
    )
    .inner_join(
        status::Entity,
        o(O::StatusId).equals((status::Entity, status::Column::Id)),
    )
    .and_where(device_id().is_in(ids.iter().cloned()))
    .expr(device_id())
    .column((device::Entity, device::Column::Version))
    .expr_as(o(O::Version), "order_version")
    .column((link::Entity, link::Column::OrderId))
    .column((link::Entity, link::Column::RelatedOrderId))
    .column((link::Entity, link::Column::WarrantyState))
    .expr(st(status::Column::Name))
    .expr(st(status::Column::Kind))
    .order_by_expr(o(O::ReceivedAt), Sort::Desc)
    .order_by_expr(o(O::Id), Sort::Desc);
    for col in [
        O::ClientId,
        O::ReceivedAt,
        O::IssuedAt,
        O::DeviceType,
        O::Brand,
        O::Model,
        O::Color,
        O::Serial,
        O::SerialKind,
        O::SettlementKind,
        O::WarrantyDays,
        O::WarrantyMonths,
    ] {
        q.expr(o(col));
    }
    for result in db.query_all(&q).await? {
        let row = Row::from_query_result(&result, "")?;
        out.entry(row.device_id.clone()).or_default().rows.push(row);
    }
    let mut q = base();
    q.inner_join(
        serial::Entity,
        o(O::Id).equals((serial::Entity, serial::Column::OrderId)),
    )
    .and_where(device_id().is_in(ids.iter().cloned()))
    .expr(device_id())
    .column((serial::Entity, serial::Column::Serial))
    .order_by_expr(o(O::Id), Sort::Desc)
    .order_by_expr(
        // Порядок прежних номеров должен сохраняться и после переноса с SQLite.
        crate::sql::text_sort(db.get_database_backend(), serial_key()),
        Sort::Asc,
    );
    for result in db.query_all(&q).await? {
        if let Some(group) = out.get_mut(&result.try_get_by_index::<String>(0)?) {
            group.serials.push(result.try_get_by_index(1)?);
        }
    }
    Ok(out)
}

impl Core {
    pub async fn list_devices(
        &self,
        _actor: &Actor,
        filter: &DeviceFilter,
        page: PageRequest,
    ) -> Result<Page<DeviceSummary>, CoreError> {
        crate::page::validate_page(page.limit, page.offset)?;
        let term = normalize_search(&filter.query);
        if filter.serial_only && term.chars().count() < 5 {
            return Ok(Page {
                items: Vec::new(),
                total: 0,
            });
        }
        let tx = crate::core::read_snapshot(&self.db).await?;
        let mut q = candidates(filter, &term);
        let mut count = q.clone();
        count.expr(device_id().count_distinct());
        let total = tx
            .query_one(&count)
            .await?
            .ok_or_else(|| CoreError::Internal("Пустой результат подсчёта устройств".into()))?
            .try_get_by_index::<i64>(0)?;
        q.expr(device_id())
            .group_by_col((link::Entity, link::Column::DeviceId));
        if !term.is_empty() {
            q.order_by_expr(
                Expr::max(Expr::case(serial_key().eq(term), 1).finally(0).into()),
                Sort::Desc,
            );
        }
        q.order_by_expr(o(order::Column::ReceivedAt).max(), Sort::Desc)
            .order_by_expr(o(order::Column::Id).max(), Sort::Desc)
            .limit(page.limit)
            .offset(page.offset);
        let ids = tx
            .query_all(&q)
            .await?
            .into_iter()
            .map(|r| r.try_get_by_index::<String>(0))
            .collect::<Result<Vec<_>, _>>()?;
        let rows = load_rows(&tx, &ids).await?;
        tx.rollback().await?;
        let today = self.now().date();
        let items = ids
            .iter()
            .filter_map(|id| rows.get(id))
            .map(|r| r.summary(today, filter.client_id))
            .collect::<Result<_, _>>()?;
        Ok(Page {
            items,
            total: total as u64,
        })
    }

    pub async fn device_history(
        &self,
        actor: &Actor,
        order_id: i64,
    ) -> Result<DeviceHistory, CoreError> {
        self.device_history_for(actor, order_id, None).await
    }

    /// При приёме нового клиента (0) и при просмотре чужой карточки доступны только технические данные.
    pub async fn device_history_for(
        &self,
        _actor: &Actor,
        order_id: i64,
        client_id: Option<i64>,
    ) -> Result<DeviceHistory, CoreError> {
        let tx = crate::core::read_snapshot(&self.db).await?;
        let anchor = update::load(&tx, order_id).await?;
        if anchor.deleted_at.is_some() {
            return Err(update::deleted_error());
        }
        let link = link::Entity::find_by_id(order_id)
            .one(&tx)
            .await?
            .ok_or_else(|| invalid("Устройство не найдено"))?;
        let card = super::get(&tx, &link.device_id).await?;
        let rows = load_rows(&tx, std::slice::from_ref(&card.id))
            .await?
            .remove(&card.id)
            .unwrap_or_default();
        let client = client_id.unwrap_or(anchor.client_id);
        let device = rows.summary(self.now().date(), Some(client))?;
        let mut details = HashMap::new();
        // Фильтруем владельца в запросе, до чтения текста и цен.
        let mut q = base();
        q.and_where(device_id().eq(&card.id))
            .and_where(o(order::Column::ClientId).eq(client))
            .column((order::Entity, sea_orm::sea_query::Asterisk))
            .column((link::Entity, link::Column::Conclusion));
        for raw in tx.query_all(&q).await? {
            let m = order::Model::from_query_result(&raw, "")?;
            let price = OrderSettlement::read(&m)
                .for_order(&m, Money::ZERO)?
                .service_revenue;
            details.insert(
                m.id,
                DeviceVisitDetails {
                    malfunction: m.malfunction,
                    work_done: m.work_done,
                    warranty: m.warranty_text,
                    conclusion: raw.try_get("", "conclusion")?,
                    price,
                },
            );
        }
        let serial_matches = if client > 0 && client == anchor.client_id {
            matches::find(&tx, &anchor, &card.id).await?
        } else {
            Vec::new()
        };
        tx.rollback().await?;
        let mut visits = Vec::with_capacity(rows.rows.len());
        for r in rows.rows {
            visits.push(DeviceVisit {
                order_id: r.order_id,
                version: r.order_version,
                received_at: r.received_at,
                issued_at: r.issued_at,
                other_client: r.client_id != client,
                can_reference: r.can_reference(),
                warranty_until: r.until(),
                status: r.name,
                related_order_id: r.related_order_id,
                warranty_state: state(&r.warranty_state)?,
                details: details.remove(&r.order_id),
            });
        }
        Ok(DeviceHistory {
            device,
            note: card.note,
            visits,
            serial_matches,
        })
    }
}
