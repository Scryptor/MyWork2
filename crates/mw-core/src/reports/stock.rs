//! Операции вне заказов. Деньги и потери учитываются в день события, включая позднюю отмену.
use super::{check_period, period_bounds};
use crate::{Actor, Core, CoreError, StockOpenReturn, stock::operations};
use chrono::{NaiveDate, NaiveDateTime};
use mw_db::entity::{
    service_point, stock_item,
    stock_operation::{self as op, Column as C},
};
use mw_domain::{money::Money, permission::Permission, stock::StockOperationKind as Kind};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Select,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use ts_rs::TS;
use utoipa::ToSchema;

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema, utoipa::IntoParams,
)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct StockReportFilter {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Отсутствие — все точки, ноль — без точки.
    pub point_id: Option<i64>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// null только у суммы, которую интерфейс не может показать точно до копейки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockReportTotals {
    pub received: i64,
    pub removed: i64,
    #[schema(required = true)]
    pub purchases: Option<Money>,
    #[schema(required = true)]
    pub refunds: Option<Money>,
    #[schema(required = true)]
    pub losses: Option<Money>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockReportRow {
    pub id: i64,
    pub created_at: NaiveDateTime,
    pub stock_item_id: i64,
    pub item_name: String,
    pub point_id: i64,
    pub point: String,
    pub kind: Kind,
    pub quantity: i64,
    pub unit_price: Money,
    pub delta: i64,
    pub cash: Money,
    pub loss: Money,
    pub employee: String,
    pub note: String,
    #[schema(required = true)]
    pub settles_id: Option<i64>,
    #[schema(required = true)]
    pub reverses_id: Option<i64>,
    /// Версия позиции на момент чтения для подтверждения отмены.
    pub version: i64,
    pub deleted: bool,
    pub can_reverse: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockReport {
    pub items: Vec<StockReportRow>,
    pub total: u64,
    pub totals: StockReportTotals,
    /// Все открытые возвраты в выбранной точке независимо от периода.
    pub open_returns: Vec<StockOpenReturn>,
}

fn kind(code: &str) -> Result<Kind, CoreError> {
    code.parse()
        .map_err(|_| CoreError::Internal("Неизвестный вид операции склада".into()))
}

// Переполнение одного итога не должно скрыть операции и заблокировать отмену ошибки.
fn accumulate(total: &mut Option<Money>, amount: Money) {
    *total = total
        .and_then(|sum| sum.kopecks().checked_add(amount.kopecks()))
        .map(Money::from_kopecks);
}

/// Читаем суммы порциями в целых копейках. Отмена вычитает из той же статьи и количества.
async fn totals(
    tx: &DatabaseTransaction,
    query: Select<op::Entity>,
) -> Result<(StockReportTotals, u64), CoreError> {
    const CHUNK: u64 = 10_000;
    let mut out = StockReportTotals {
        received: 0,
        removed: 0,
        purchases: Some(Money::ZERO),
        refunds: Some(Money::ZERO),
        losses: Some(Money::ZERO),
    };
    let mut count = 0;
    let mut cursor = None;
    let query = query
        .select_only()
        .columns([C::Id, C::Kind, C::Delta, C::Cash, C::Loss, C::ReversesId])
        .order_by_asc(C::Id);
    loop {
        let mut part = query.clone();
        if let Some(id) = cursor {
            part = part.filter(C::Id.gt(id));
        }
        let rows = part
            .limit(CHUNK)
            .into_tuple::<(i64, String, i64, i64, i64, Option<i64>)>()
            .all(tx)
            .await?;
        let done = rows.len() < CHUNK as usize;
        for (id, code, delta, cash, loss, reversed) in rows {
            cursor = Some(id);
            count += 1;
            match kind(&code)? {
                Kind::Purchase => accumulate(&mut out.purchases, Money::from_kopecks(-cash)),
                Kind::SupplierRefund | Kind::Refund => {
                    accumulate(&mut out.refunds, Money::from_kopecks(cash))
                }
                _ => {}
            }
            accumulate(&mut out.losses, Money::from_kopecks(loss));
            if (delta > 0) != reversed.is_some() {
                out.received += delta;
            } else {
                out.removed -= delta;
            }
        }
        if done {
            break;
        }
    }
    // Отмена в конце периода может вернуть сумму в точный диапазон JavaScript.
    for amount in [&mut out.purchases, &mut out.refunds, &mut out.losses] {
        *amount = amount.filter(|m| m.kopecks().unsigned_abs() <= 9_007_199_254_740_991);
    }
    Ok((out, count))
}

async fn page(
    tx: &DatabaseTransaction,
    actor: &Actor,
    rows: Vec<op::Model>,
) -> Result<Vec<StockReportRow>, CoreError> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let items: HashMap<_, _> = stock_item::Entity::find()
        .select_only()
        .columns([
            stock_item::Column::Id,
            stock_item::Column::Version,
            stock_item::Column::DeletedAt,
        ])
        .filter(stock_item::Column::Id.is_in(rows.iter().map(|r| r.stock_item_id)))
        .into_tuple::<(i64, i64, Option<NaiveDateTime>)>()
        .all(tx)
        .await?
        .into_iter()
        .map(|(id, v, deleted)| (id, (v, deleted.is_some())))
        .collect();
    let active: HashSet<_> = service_point::Entity::find()
        .select_only()
        .column(service_point::Column::Id)
        .filter(service_point::Column::Archived.eq(false))
        .into_tuple::<i64>()
        .all(tx)
        .await?
        .into_iter()
        .collect();
    let can = |p| actor.permissions().contains(p);
    let reversible: HashSet<_> = operations::reversible()
        .select_only()
        .column(C::Id)
        .filter(C::Id.is_in(rows.iter().map(|r| r.id)))
        .into_tuple::<i64>()
        .all(tx)
        .await?
        .into_iter()
        .collect();
    rows.into_iter()
        .map(|r| {
            let &(version, deleted) = items.get(&r.stock_item_id).ok_or_else(|| {
                CoreError::Internal("Не найдена позиция складской операции".into())
            })?;
            let can_reverse = !deleted
                && can(Permission::StockEdit)
                && (r.cash_entry_id.is_none()
                    || (can(Permission::CashView) && can(Permission::CashManage)))
                && (r.point_id == 0 || active.contains(&r.point_id))
                && reversible.contains(&r.id);
            Ok(StockReportRow {
                id: r.id,
                created_at: r.created_at,
                stock_item_id: r.stock_item_id,
                item_name: r.item_name,
                point_id: r.point_id,
                point: r.point,
                kind: kind(&r.kind)?,
                quantity: r.quantity,
                unit_price: Money::from_kopecks(r.unit_price),
                delta: r.delta,
                cash: Money::from_kopecks(r.cash),
                loss: Money::from_kopecks(r.loss),
                employee: r.employee,
                note: r.note,
                settles_id: r.settles_id,
                reverses_id: r.reverses_id,
                version,
                deleted,
                can_reverse,
            })
        })
        .collect()
}

impl Core {
    pub async fn stock_report(
        &self,
        actor: &Actor,
        f: &StockReportFilter,
    ) -> Result<StockReport, CoreError> {
        actor.require(Permission::ReportsView)?;
        actor.require(Permission::StockView)?;
        check_period(f.from, f.to)?;
        let (limit, offset) = (f.limit.unwrap_or(50), f.offset.unwrap_or(0));
        crate::page::validate_page(limit, offset)?;
        let mut query = op::Entity::find();
        if let Some(id) = f.point_id {
            if id < 0 {
                return Err(CoreError::Validation(vec![
                    mw_domain::validation::FieldError::new("point_id", "invalid"),
                ]));
            }
            query = query.filter(C::PointId.eq(id));
        }
        let (from, before) = period_bounds(f.from, f.to);
        if let Some(from) = from {
            query = query.filter(C::CreatedAt.gte(from));
        }
        if let Some(before) = before {
            query = query.filter(C::CreatedAt.lt(before));
        }
        let tx = crate::core::read_snapshot(&self.db).await?;
        let (totals, total) = totals(&tx, query.clone()).await?;
        let rows = query
            .order_by_desc(C::CreatedAt)
            .order_by_desc(C::Id)
            .limit(limit)
            .offset(offset)
            .all(&tx)
            .await?;
        let items = page(&tx, actor, rows).await?;
        let open_returns = operations::open_returns(&tx, None, f.point_id).await?;
        tx.commit().await?;
        Ok(StockReport {
            items,
            total,
            totals,
            open_returns,
        })
    }
}
