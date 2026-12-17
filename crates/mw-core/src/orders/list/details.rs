//! Данные колонок, которые также нужны для расчёта порядка до разбиения на страницы.

use chrono::{NaiveDate, NaiveDateTime};
use mw_db::entity::{order, order_device, order_part, order_rate_source, status, stock_rack};
use mw_domain::money::Money;
use mw_domain::payment::PaymentMethod;
use mw_domain::permission::Permission;
use mw_domain::settlement::{SettlementInput, SettlementKind, calculate_settlement};
use mw_domain::status::StatusKind;
use mw_domain::stock_place::{Grid, cell_code};
use mw_domain::warranty::WarrantyState;
use sea_orm::sea_query::{Expr, SelectStatement};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, FromQueryResult, QueryFilter, QuerySelect,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::{PaymentSums, Row, o, st};
use crate::master_rates::ReportRates;
use crate::reports::orders::{IssuedAmounts, issued_amounts};
use crate::sql::ID_CHUNK;
use crate::{Actor, ClientPartInfo, CoreError};

/// Дополнительные колонки списка заказов. Суммы в копейках, даты местные.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderListDetails {
    pub color: String,
    pub device_condition: String,
    pub completeness: String,
    pub work_done: String,
    pub internal_comment: String,
    pub warranty: String,
    /// Доступен с правом просмотра клиентов или приёма заказов.
    #[schema(required = true)]
    pub client_address: Option<String>,
    #[schema(required = true)]
    pub client_source: Option<String>,
    /// Код ячейки виден при наличии права на просмотр склада.
    #[schema(required = true)]
    pub storage: Option<String>,
    /// При отсутствии отдельного назначения — точка приёма.
    #[schema(required = true)]
    pub pickup_point_id: Option<i64>,
    #[schema(required = true)]
    pub client_part: Option<ClientPartInfo>,
    #[schema(required = true)]
    pub warranty_state: Option<WarrantyState>,
    pub updated_at: NaiveDateTime,
    #[schema(required = true)]
    pub repair_days: Option<i64>,
    pub status_days: i64,
    /// Последняя предоплата.
    #[schema(required = true)]
    pub prepaid_on: Option<NaiveDate>,
    #[schema(required = true)]
    pub last_payment_on: Option<NaiveDate>,
    /// Способ именно последнего платежа.
    #[schema(required = true)]
    pub payment_method: Option<PaymentMethod>,
    /// Ручные расходы, не включая склад.
    pub extra_costs: Money,
    pub parts_cost: Money,
    /// Себестоимость с учётом списанных деталей.
    pub costs: Money,
    /// Прибыль до оплаты мастеру. Только выданные заказы с правом «Отчёты».
    #[schema(required = true)]
    pub profit: Option<Money>,
    #[schema(required = true)]
    pub master_pay: Option<Money>,
}

/// Проекция для вычисляемых ключей. Не включает длинные тексты карточек и контакты.
#[derive(FromQueryResult)]
pub(super) struct Calculation {
    received_at: NaiveDateTime,
    issued_at: Option<NaiveDateTime>,
    status_changed_at: Option<NaiveDateTime>,
    settlement_history: bool,
    deleted_at: Option<NaiveDateTime>,
    status_kind: String,
    master_user_id: Option<i64>,
    has_master: bool,
    final_price: Option<i64>,
    discount: i64,
    urgency_fee: i64,
    extra_costs: i64,
    settlement_waiver: i64,
    settlement_kind: String,
    settlement_debt: i64,
    settlement_paid: i64,
    settlement_buyout: i64,
    warranty_state: Option<String>,
    rate_key: Option<String>,
    rack_code: Option<String>,
    shelves: Option<i32>,
    cells_per_shelf: Option<i32>,
    storage_shelf: Option<i32>,
    storage_cell: Option<i32>,
}

impl Calculation {
    pub(super) fn select(q: &mut SelectStatement, actor: &Actor) {
        use order::Column as C;
        use sea_orm::sea_query::ExprTrait;
        q.columns(
            [
                C::Id,
                C::ReceivedAt,
                C::IssuedAt,
                C::StatusChangedAt,
                C::SettlementHistory,
                C::DeletedAt,
                C::MasterUserId,
                C::FinalPrice,
                C::Discount,
                C::UrgencyFee,
                C::ExtraCosts,
                C::SettlementWaiver,
                C::SettlementKind,
                C::SettlementDebt,
                C::SettlementPaid,
                C::SettlementBuyout,
                C::StorageShelf,
                C::StorageCell,
            ]
            .map(|c| (order::Entity, c)),
        )
        .expr_as(st(status::Column::Kind), "status_kind")
        .expr_as(
            o(C::MasterUserId).is_not_null().or(o(C::MasterKey).ne("")),
            "has_master",
        )
        .left_join(
            order_device::Entity,
            o(C::Id).equals((order_device::Entity, order_device::Column::OrderId)),
        )
        .column((order_device::Entity, order_device::Column::WarrantyState));
        if actor.permissions().contains(Permission::ReportsView) {
            q.left_join(
                order_rate_source::Entity,
                o(C::Id).equals((
                    order_rate_source::Entity,
                    order_rate_source::Column::OrderId,
                )),
            )
            .column((
                order_rate_source::Entity,
                order_rate_source::Column::RateKey,
            ));
        } else {
            q.expr_as(Expr::val(Option::<String>::None), "rate_key");
        }
        if actor.permissions().contains(Permission::StockView) {
            q.left_join(
                stock_rack::Entity,
                o(C::StorageRackId).equals((stock_rack::Entity, stock_rack::Column::Id)),
            )
            .expr_as(
                Expr::col((stock_rack::Entity, stock_rack::Column::Code)),
                "rack_code",
            )
            .column((stock_rack::Entity, stock_rack::Column::Shelves))
            .column((stock_rack::Entity, stock_rack::Column::CellsPerShelf));
        } else {
            q.expr_as(Expr::val(Option::<String>::None), "rack_code")
                .expr_as(Expr::val(Option::<i32>::None), "shelves")
                .expr_as(Expr::val(Option::<i32>::None), "cells_per_shelf");
        }
    }

    pub(super) fn storage(&self) -> Option<String> {
        let grid = Grid {
            shelves: self.shelves?,
            cells_per_shelf: self.cells_per_shelf?,
        };
        let (code, shelf, cell) = (
            self.rack_code.as_deref()?,
            self.storage_shelf?,
            self.storage_cell?,
        );
        grid.contains(shelf, cell)
            .then(|| cell_code(code, grid, shelf, cell))
    }

    pub(super) fn repair_days(&self, today: NaiveDate) -> Option<i64> {
        let end = if self.status_kind == StatusKind::Issued.as_str() {
            self.issued_at?.date()
        } else {
            today
        };
        Some((end - self.received_at.date()).num_days().max(0))
    }

    pub(super) fn status_days(&self, today: NaiveDate) -> i64 {
        // В журнале MyWork 2 переход к выдаче мог отсутствовать. При сверке
        // старого расчёта дата самой выдачи по-прежнему актуальна.
        let changed = if self.settlement_history && self.status_kind == StatusKind::Issued.as_str()
        {
            self.status_changed_at.max(self.issued_at)
        } else {
            self.status_changed_at
        };
        (today - changed.unwrap_or(self.received_at).date())
            .num_days()
            .max(0)
    }

    fn price(&self) -> SettlementInput {
        SettlementInput {
            price: self.final_price.map(Money::from_kopecks),
            discount: Money::from_kopecks(self.discount),
            urgency_fee: Money::from_kopecks(self.urgency_fee),
            waiver: Money::from_kopecks(self.settlement_waiver),
            ..Default::default()
        }
    }

    pub(super) fn remaining(&self, paid: Money) -> Result<Option<Money>, CoreError> {
        calculate_settlement(SettlementInput {
            kind: self
                .settlement_kind
                .parse()
                .unwrap_or(SettlementKind::Review),
            paid,
            verified_debt: Money::from_kopecks(self.settlement_debt),
            verified_paid: Money::from_kopecks(self.settlement_paid),
            ..self.price()
        })
        .map(|totals| totals.balance)
        .map_err(|e| CoreError::Internal(e.to_string()))
    }

    pub(super) fn costs(&self, parts: Money) -> Result<Money, CoreError> {
        self.extra_costs
            .checked_add(parts.kopecks())
            .map(Money::from_kopecks)
            .ok_or_else(overflow)
    }

    pub(super) fn issued(
        &self,
        costs: Money,
        rates: Option<&ReportRates>,
    ) -> Result<Option<IssuedAmounts>, CoreError> {
        let Some(rates) = rates.filter(|_| {
            self.deleted_at.is_none() && self.status_kind == StatusKind::Issued.as_str()
        }) else {
            return Ok(None);
        };
        let rate = self.has_master.then(|| {
            rates.percent(
                self.master_user_id,
                self.issued_at,
                self.rate_key.as_deref(),
            )
        });
        issued_amounts(
            self.price(),
            costs,
            Money::from_kopecks(self.settlement_buyout),
            self.warranty_state()?,
            rate,
        )
        .map(Some)
    }

    fn warranty_state(&self) -> Result<Option<WarrantyState>, CoreError> {
        crate::orders::devices::state(self.warranty_state.as_deref().unwrap_or_default())
    }

    pub(super) fn details(
        &self,
        r: &mut Row,
        sums: &PaymentSums,
        parts_cost: Money,
        rates: Option<&ReportRates>,
        today: NaiveDate,
    ) -> Result<OrderListDetails, CoreError> {
        let costs = self.costs(parts_cost)?;
        let issued = self.issued(costs, rates)?;
        Ok(OrderListDetails {
            color: std::mem::take(&mut r.color),
            device_condition: std::mem::take(&mut r.device_condition),
            completeness: std::mem::take(&mut r.completeness),
            work_done: std::mem::take(&mut r.work_done),
            internal_comment: std::mem::take(&mut r.internal_comment),
            warranty: std::mem::take(&mut r.warranty_text),
            client_address: r.client_address.take(),
            client_source: r.client_source.take(),
            storage: self.storage(),
            pickup_point_id: r.pickup_point_id.or(r.service_point_id),
            client_part: r.client_part.take().map(|name| ClientPartInfo {
                name,
                pending: r.client_part_pending,
            }),
            warranty_state: self.warranty_state()?,
            updated_at: r.updated_at,
            repair_days: self.repair_days(today),
            status_days: self.status_days(today),
            prepaid_on: sums.prepaid_on,
            last_payment_on: sums.latest.map(|x| x.0),
            payment_method: sums.method,
            extra_costs: Money::from_kopecks(self.extra_costs),
            parts_cost,
            costs,
            profit: issued.as_ref().map(|x| x.profit),
            master_pay: issued.map(|x| x.master_pay),
        })
    }
}

fn overflow() -> CoreError {
    CoreError::Internal("Себестоимость заказа не помещается в число".into())
}

/// Берём цену на момент списания. Возврат удаляет строку списания.
pub(super) async fn parts_by_order(
    tx: &DatabaseTransaction,
    ids: &[i64],
) -> Result<HashMap<i64, Money>, CoreError> {
    use order_part::Column as C;
    let mut totals: HashMap<i64, Money> = HashMap::new();
    for chunk in ids.chunks(ID_CHUNK) {
        let rows = order_part::Entity::find()
            .select_only()
            .columns([C::OrderId, C::Price, C::Quantity])
            .filter(C::OrderId.is_in(chunk.iter().copied()))
            .into_tuple::<(i64, i64, i64)>()
            .all(tx)
            .await?;
        for (id, price, quantity) in rows {
            let cost = totals.entry(id).or_default();
            let line = price.checked_mul(quantity).ok_or_else(overflow)?;
            *cost = Money::from_kopecks(cost.kopecks().checked_add(line).ok_or_else(overflow)?);
        }
    }
    Ok(totals)
}
