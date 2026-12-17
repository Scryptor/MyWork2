//! Порядок списка заказов и его выгрузки. Сравнение по номеру всегда последнее.

use super::{
    Calculation, OrderSort, OrderSortField as Field, cl, handoffs_by_order, o, order_query,
    parts_by_order, payment_sums_by_order, st,
};
use crate::master_rates::ReportRates;
use crate::sql::text_sort;
use crate::{Actor, CoreError};
use chrono::NaiveDate;
use mw_db::entity::{
    client, order, order_device, order_part, order_payment, service_point, status,
};
use mw_domain::money::Money;
use mw_domain::payment::PaymentStage;
use mw_domain::permission::Permission;
use mw_domain::search::{normalize_search, partner_number_key};
use sea_orm::sea_query::{Expr, ExprTrait, Func, NullOrdering, Order, Query, SelectStatement};
use sea_orm::{
    ConnectionTrait, DatabaseBackend, DatabaseTransaction, FromQueryResult, StatementBuilder,
};
use std::cmp::{Ordering, Reverse};

pub(super) fn client_access(actor: &Actor) -> Result<(), CoreError> {
    actor.require_any(&[Permission::ClientsView, Permission::OrdersCreate])
}

pub(super) fn authorize(actor: &Actor, field: Field) -> Result<(), CoreError> {
    match field {
        Field::ClientAddress | Field::ClientSource => client_access(actor),
        Field::Profit | Field::MasterPay => actor.require(Permission::ReportsView),
        Field::Storage => actor.require(Permission::StockView),
        _ => Ok(()),
    }
}

/// Ранжируем точный номер заказа выше номера партнёра. В запросе с именем
/// сервиса целый номер важнее совпадения отдельного слова.
fn priority(query: &str) -> Option<Expr> {
    let query = order_query(query);
    if query.is_empty() {
        return None;
    }
    let mut scores = Vec::<Expr>::new();
    let mut numbers = |words: Vec<&str>, weight: i32| {
        let ids = words
            .iter()
            .filter_map(|word| {
                let id = word.parse::<i64>().ok()?;
                (id > 0 && id.to_string() == *word).then_some(id)
            })
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            scores.push(
                Expr::case(o(order::Column::Id).is_in(ids), weight * 2)
                    .finally(0)
                    .into(),
            );
        }
        let keys = words
            .into_iter()
            .map(partner_number_key)
            .filter(|k| !k.is_empty())
            .collect::<Vec<_>>();
        if !keys.is_empty() {
            scores.push(
                Expr::case(o(order::Column::PartnerOrderNumberKey).is_in(keys), weight)
                    .finally(0)
                    .into(),
            );
        }
    };
    numbers(vec![&query], 4);
    if query.contains(' ') && query.contains(char::is_alphabetic) {
        numbers(
            query
                .split_whitespace()
                .filter(|w| w.chars().any(|c| c.is_ascii_digit()))
                .collect(),
            1,
        );
    }
    scores.into_iter().reduce(|a, b| a.add(b))
}

/// Индекс по order_id позволяет сортировать по платежам и деталям без выгрузки
/// всех строк в память приложения. SUM нужен только для сравнения внутри БД.
fn payments(prepaid: bool) -> SelectStatement {
    use order_payment::Column as P;
    let mut q = Query::select();
    q.from(order_payment::Entity)
        .and_where(Expr::col(P::OrderId).equals((order::Entity, order::Column::Id)));
    if prepaid {
        q.and_where(Expr::col(P::Stage).eq(PaymentStage::BeforeIssue.as_str()));
    }
    q
}

fn paid(prepaid: bool) -> Expr {
    let q = payments(prepaid)
        .expr(Expr::col(order_payment::Column::Amount).sum())
        .take();
    Func::coalesce([Expr::from(q), Expr::val(0_i64)]).into()
}

fn last_payment_method() -> Expr {
    use order_payment::Column as P;
    // Тот же приоритет дня, известного времени и номера, что в payment_sums_by_order.
    payments(false)
        .and_where(Expr::col(P::ReversalOf).is_null())
        .column(P::PaymentMethod)
        .order_by(P::Day, Order::Desc)
        .order_by_with_nulls(P::PaymentTime, Order::Desc, NullOrdering::Last)
        .order_by(P::Id, Order::Desc)
        .limit(1)
        .take()
        .into()
}

fn parts_cost() -> Expr {
    use order_part::Column as P;
    let q = Query::select()
        .from(order_part::Entity)
        .expr(Expr::col(P::Price).mul(Expr::col(P::Quantity)).sum())
        .and_where(Expr::col(P::OrderId).equals((order::Entity, order::Column::Id)))
        .take();
    Func::coalesce([Expr::from(q), Expr::val(0_i64)]).into()
}

/// При обычной сортировке СУБД сама отбирает страницу.
pub(super) fn apply(
    q: &mut SelectStatement,
    backend: DatabaseBackend,
    sort: OrderSort,
    query: &str,
) -> bool {
    use order::Column as C;
    let text = |e: Expr| text_sort(backend, e);
    let direction = if sort.descending {
        Order::Desc
    } else {
        Order::Asc
    };
    let estimate = || Func::coalesce([o(C::EstimateFrom), o(C::EstimateTo)]);
    let key = match sort.field {
        Field::Id => o(C::Id),
        Field::ReceivedAt => o(C::ReceivedAt),
        Field::IssuedAt => o(C::IssuedAt),
        Field::UpdatedAt => o(C::UpdatedAt),
        Field::ClientName => text(cl(client::Column::NameKey)),
        Field::ClientAddress => text(cl(client::Column::Address)),
        Field::ClientSource => text(cl(client::Column::Source)),
        Field::Phone => text(cl(client::Column::PhoneKey)),
        Field::DeviceType => text(o(C::DeviceTypeKey)),
        Field::Brand => text(o(C::BrandKey)),
        Field::Model => text(o(C::ModelKey)),
        Field::Device => text(Expr::cust(
            "CASE WHEN orders.brand_key = '' AND orders.model_key = '' THEN orders.device_type_key ELSE trim(orders.brand_key || ' ' || orders.model_key) END",
        )),
        Field::Status => st(status::Column::SortOrder),
        Field::Master => text(o(C::MasterKey)),
        Field::FinalPrice => o(C::FinalPrice),
        Field::Amount => Func::coalesce([
            o(C::FinalPrice)
                .add(o(C::UrgencyFee))
                .sub(o(C::Discount))
                .sub(o(C::SettlementWaiver)),
            estimate().into(),
        ])
        .into(),
        Field::Estimate => estimate().into(),
        Field::Discount => o(C::Discount),
        Field::UrgencyFee => o(C::UrgencyFee),
        Field::ExtraCosts => o(C::ExtraCosts),
        Field::Malfunction => text(o(C::Malfunction)),
        Field::WorkDone => text(o(C::WorkDone)),
        Field::InternalComment => text(o(C::InternalComment)),
        Field::Color => text(o(C::Color)),
        Field::DeviceCondition => text(o(C::DeviceCondition)),
        Field::Completeness => text(o(C::Completeness)),
        Field::Warranty => text(o(C::WarrantyText)),
        Field::Serial => text(o(C::Serial)),
        Field::Barcode => text(o(C::Barcode)),
        Field::PartnerOrderNumber => text(o(C::PartnerOrderNumberKey)),
        Field::NeedParts => o(C::NeedParts),
        Field::Flags => Expr::case(o(C::NeedCall).eq(true), 2)
            .finally(0)
            .add(Expr::case(o(C::NeedParts).eq(true), 1).finally(0)),
        Field::Point | Field::PickupPoint => {
            let point = if sort.field == Field::Point {
                o(C::ServicePointId)
            } else {
                Func::coalesce([o(C::PickupPointId), o(C::ServicePointId)]).into()
            };
            q.left_join(
                service_point::Entity,
                point.equals((service_point::Entity, service_point::Column::Id)),
            );
            text(Expr::col((
                service_point::Entity,
                service_point::Column::Name,
            )))
        }
        Field::ClientPart => text(Expr::cust(
            "CASE WHEN orders.client_part IS NULL THEN NULL WHEN orders.client_part_pending THEN '1' || orders.client_part ELSE '2' || orders.client_part END",
        )),
        Field::WarrantyState => text(Expr::col((
            order_device::Entity,
            order_device::Column::WarrantyState,
        ))),
        Field::Prepayment => paid(true),
        Field::Paid => paid(false),
        Field::PrepaidOn | Field::LastPaymentOn => payments(sort.field == Field::PrepaidOn)
            .and_where(Expr::col(order_payment::Column::ReversalOf).is_null())
            .expr(Expr::col(order_payment::Column::Day).max())
            .take()
            .into(),
        Field::PaymentMethod => text(last_payment_method()),
        Field::PartsCost => parts_cost(),
        Field::Costs => o(C::ExtraCosts).add(parts_cost()),
        Field::Receiver
        | Field::Issuer
        | Field::Remaining
        | Field::RepairDays
        | Field::StatusDays
        | Field::Profit
        | Field::MasterPay
        | Field::Storage => return false,
    };
    if let Some(rank) = priority(query) {
        q.order_by_expr(rank, Order::Desc);
    }
    q.order_by_expr_with_nulls(key, direction, NullOrdering::Last)
        .order_by_expr(o(C::Id), Order::Desc);
    true
}

#[derive(Ord, PartialOrd, Eq, PartialEq)]
enum Key {
    Text(String),
    Days(i64),
    Amount(Money),
}

/// Вычисляемые столбцы используют те же функции, что и вывод строки. Запрос
/// не загружает тексты работ, комментарии, данные клиента или содержимое файлов.
pub(super) async fn sorted_ids(
    tx: &DatabaseTransaction,
    actor: &Actor,
    mut q: SelectStatement,
    sort: OrderSort,
    query: &str,
    today: NaiveDate,
) -> Result<Vec<i64>, CoreError> {
    let rank = priority(query);
    let ranked = rank.is_some();
    if let Some(expr) = rank {
        q.expr_as(expr, "priority");
    }
    let names = matches!(sort.field, Field::Receiver | Field::Issuer);
    if names {
        q.column((order::Entity, order::Column::Id));
    } else {
        Calculation::select(&mut q, actor);
    }
    let stmt = StatementBuilder::build(&q, &tx.get_database_backend());
    let rows = tx.query_all_raw(stmt).await?;
    let ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    let field = sort.field;
    let mut stamps = if names {
        handoffs_by_order(tx, &ids).await?
    } else {
        Default::default()
    };
    let mut payments = if field == Field::Remaining {
        payment_sums_by_order(tx, &ids).await?
    } else {
        Default::default()
    };
    let financial = matches!(field, Field::Profit | Field::MasterPay);
    let mut parts = if financial {
        parts_by_order(tx, &ids).await?
    } else {
        Default::default()
    };
    let rates = if financial {
        Some(ReportRates::load(tx).await?)
    } else {
        None
    };
    let mut keys = Vec::with_capacity(rows.len());
    for (r, id) in rows.into_iter().zip(ids) {
        let rank = if ranked {
            r.try_get::<i32>("", "priority")?
        } else {
            0
        };
        let calc = || Calculation::from_query_result(&r, "");
        let key = match field {
            Field::Receiver | Field::Issuer => {
                let pair = stamps.remove(&id).unwrap_or_default();
                let who = if field == Field::Receiver {
                    pair.received_by
                } else {
                    pair.issued_by
                };
                who.map(|s| Key::Text(normalize_search(&s.name)))
            }
            Field::Remaining => calc()?
                .remaining(payments.remove(&id).unwrap_or_default().paid)?
                .map(Key::Amount),
            Field::RepairDays => calc()?.repair_days(today).map(Key::Days),
            Field::StatusDays => Some(Key::Days(calc()?.status_days(today))),
            Field::Profit | Field::MasterPay => {
                let calc = calc()?;
                let cost = parts.remove(&id).unwrap_or_default();
                calc.issued(calc.costs(cost)?, rates.as_ref())?.map(|x| {
                    Key::Amount(if field == Field::Profit {
                        x.profit
                    } else {
                        x.master_pay
                    })
                })
            }
            Field::Storage => calc()?.storage().map(Key::Text),
            _ => {
                return Err(CoreError::Internal(
                    "Неверное поле сортировки заказов".into(),
                ));
            }
        };
        keys.push((Reverse(rank), key, Reverse(id)));
    }
    keys.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| match (&a.1, &b.1) {
                (Some(x), Some(y)) if sort.descending => y.cmp(x),
                (Some(x), Some(y)) => x.cmp(y),
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                _ => Ordering::Equal,
            })
            .then_with(|| a.2.cmp(&b.2))
    });
    Ok(keys.into_iter().map(|(_, _, Reverse(id))| id).collect())
}
