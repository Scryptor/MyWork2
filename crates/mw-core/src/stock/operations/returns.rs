//! У отмены одна исходная операция. После отмены решения партия вновь становится открытой.
use super::{Change, Kind, StockLot, StockOpenReturn, issue};
use crate::{Actor, Core, CoreError};
use mw_db::entity::stock_item;
use mw_db::entity::stock_operation::{self as op, Column as C};
use mw_domain::{money::Money, permission::Permission};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait,
    Select,
};

fn active() -> Select<op::Entity> {
    let cancelled = op::Entity::find()
        .select_only()
        .column(C::ReversesId)
        .filter(C::ReversesId.is_not_null())
        .into_query();
    op::Entity::find()
        .filter(C::ReversesId.is_null())
        .filter(C::Id.not_in_subquery(cancelled))
}

/// Одна и та же проверка нужна и для отчёта, и для самой записи под блокировкой.
pub(crate) fn reversible() -> Select<op::Entity> {
    let closed = active()
        .select_only()
        .column(C::SettlesId)
        .filter(C::SettlesId.is_not_null())
        .into_query();
    active().filter(C::Id.not_in_subquery(closed))
}

fn pending() -> Select<op::Entity> {
    reversible().filter(C::Kind.eq(Kind::SupplierReturn.as_str()))
}

pub(crate) async fn open_returns(
    conn: &impl ConnectionTrait,
    item: Option<i64>,
    point: Option<i64>,
) -> Result<Vec<StockOpenReturn>, CoreError> {
    let mut query = pending();
    if let Some(item) = item {
        query = query.filter(C::StockItemId.eq(item));
    }
    if let Some(point) = point {
        query = query.filter(C::PointId.eq(point));
    }
    Ok(query
        .order_by_asc(C::CreatedAt)
        .order_by_asc(C::Id)
        .all(conn)
        .await?
        .into_iter()
        .map(|row| StockOpenReturn {
            id: row.id,
            stock_item_id: row.stock_item_id,
            item_name: row.item_name,
            created_at: row.created_at,
            point_id: row.point_id,
            point: row.point,
            quantity: row.quantity,
            unit_price: Money::from_kopecks(row.unit_price),
            note: row.note,
        })
        .collect())
}

pub(in crate::stock) async fn check_no_open_returns(
    conn: &impl ConnectionTrait,
    id: i64,
) -> Result<(), CoreError> {
    if pending()
        .filter(C::StockItemId.eq(id))
        .one(conn)
        .await?
        .is_some()
    {
        return Err(issue(
            "id",
            "Сначала закройте возврат поставщику в карточке запчасти",
        ));
    }
    Ok(())
}

impl Core {
    pub async fn stock_returns(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<Vec<StockOpenReturn>, CoreError> {
        actor.require(Permission::StockView)?;
        stock_item::Entity::find_by_id(id)
            .filter(stock_item::Column::DeletedAt.is_null())
            .one(&self.db)
            .await?
            .ok_or(CoreError::NotFound {
                entity: super::super::ENTITY,
                id,
            })?;
        open_returns(&self.db, Some(id), None).await
    }
}

fn lot(row: &op::Model) -> StockLot {
    StockLot {
        point_id: row.point_id,
        quantity: row.quantity,
        unit_price: Money::from_kopecks(row.unit_price),
    }
}

pub(super) async fn original_lot(
    conn: &impl ConnectionTrait,
    item: i64,
    id: i64,
) -> Result<StockLot, CoreError> {
    let row = pending()
        .filter(C::StockItemId.eq(item))
        .filter(C::Id.eq(id))
        .one(conn)
        .await?
        .ok_or_else(|| issue("return_id", "Этот возврат уже закрыт или недоступен"))?;
    Ok(lot(&row))
}

pub(super) fn authorize_cash_reversal(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::CashView)?;
    actor.require(Permission::CashManage)
}

pub(super) async fn reverse(
    conn: &impl ConnectionTrait,
    actor: &Actor,
    item: i64,
    id: i64,
) -> Result<Change, CoreError> {
    let row = reversible()
        .filter(C::StockItemId.eq(item))
        .filter(C::Id.eq(id))
        .one(conn)
        .await?
        .ok_or_else(|| {
            issue(
                "operation_id",
                "Операция уже отменена или по возврату есть решение",
            )
        })?;
    if row.cash_entry_id.is_some() {
        authorize_cash_reversal(actor)?;
    }
    Ok(Change {
        kind: row
            .kind
            .parse()
            .map_err(|_| CoreError::Internal("Неизвестная операция склада".into()))?,
        lot: lot(&row),
        delta: -row.delta,
        cash: Money::from_kopecks(-row.cash),
        loss: Money::from_kopecks(-row.loss),
        method: None,
        settles_id: None,
        reverses_id: Some(id),
        reverse_cash: row.cash_entry_id,
    })
}
