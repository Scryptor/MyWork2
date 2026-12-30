//! Сверка по следам переноса. Цена заказа не подтверждает движение денег.
use super::{
    LegacyCashDecision, LegacyCashItem, LegacyCashPoint, LegacyCashQuery, LegacyCashReview, add,
    invalid, neg, read, write,
};
use crate::{Actor, Core, CoreError, NewAuditEntry, settings, write_audit};
use chrono::{NaiveDate, NaiveDateTime};
use mw_db::entity::{cash_entry as entry, legacy_import, legacy_row, order_payment, setting};
use mw_domain::{cash::CashKind, money::Money, payment::PaymentStage, permission::Permission};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    QueryTrait, sea_query::Expr,
};
use serde_json::json;
use std::collections::BTreeMap;

// Настройки входят в копию базы и стираются вместе с прежними заказами при замене.
const KEY: &str = "legacy_cash_review";
type Decisions = BTreeMap<i64, Reviewed>;

#[derive(serde::Serialize, serde::Deserialize)]
struct Reviewed {
    through: NaiveDate,
    excluded_through: Option<NaiveDate>,
}

async fn decisions(tx: &DatabaseTransaction) -> Result<Decisions, CoreError> {
    let Some(row) = setting::Entity::find_by_id(KEY).one(tx).await? else {
        return Ok(Decisions::new());
    };
    serde_json::from_str(&row.value)
        .map_err(|_| CoreError::Internal("Не удалось прочитать решения по кассе MyWork 2".into()))
}

async fn latest(tx: &DatabaseTransaction) -> Result<Option<(i64, NaiveDateTime)>, CoreError> {
    use legacy_import::Column as L;
    Ok(legacy_import::Entity::find()
        .select_only()
        .columns([L::Id, L::ImportedAt])
        .order_by_desc(L::Id)
        .into_tuple()
        .one(tx)
        .await?)
}

// Флаг legacy встречается и у прежних платежей MyWork 3.
fn imported_orders(import_id: i64) -> sea_orm::sea_query::SelectStatement {
    use legacy_row::Column as L;
    legacy_row::Entity::find()
        .select_only()
        .column(L::TargetId)
        .filter(L::ImportId.eq(import_id))
        .filter(L::TargetTable.eq("orders"))
        .filter(Expr::cust("lower(source) = 'catalog'"))
        .into_query()
}

// При отмене платежа его связь с кассой очищается внешним ключом.
fn advances(import_id: i64) -> sea_orm::Select<entry::Entity> {
    use entry::Column as C;
    use order_payment::Column as P;
    let payments = order_payment::Entity::find()
        .select_only()
        .column(P::Id)
        .filter(P::Legacy.eq(true))
        .filter(P::PaymentMethod.is_null())
        .filter(P::Stage.eq(PaymentStage::BeforeIssue.as_str()))
        .filter(P::ReversalOf.is_null())
        .filter(P::OrderId.in_subquery(imported_orders(import_id)))
        .into_query();
    entry::Entity::find()
        .filter(C::Kind.eq(CashKind::Payment.as_str()))
        .filter(C::Method.is_null())
        .filter(C::Amount.gt(0))
        .filter(C::PaymentId.in_subquery(payments))
}

#[derive(sea_orm::FromQueryResult)]
struct Advances {
    point_id: i64,
    amount: i64,
    count: i64,
    last_day: NaiveDate,
}

async fn totals(
    tx: &DatabaseTransaction,
    import_id: i64,
    through: Option<NaiveDate>,
) -> Result<Vec<Advances>, CoreError> {
    use entry::Column as C;
    let mut query = advances(import_id);
    if let Some(day) = through {
        query = query.filter(C::Day.lte(day));
    }
    Ok(query
        .select_only()
        .column(C::PointId)
        .column_as(Expr::cust("CAST(SUM(amount) AS BIGINT)"), "amount")
        .column_as(Expr::cust("COUNT(*)"), "count")
        .column_as(C::Day.max(), "last_day")
        .group_by(C::PointId)
        .order_by_asc(C::PointId)
        .into_model()
        .all(tx)
        .await?)
}

#[derive(sea_orm::FromQueryResult)]
struct Balance {
    point_id: i64,
    unknown: i64,
    last_id: i64,
    manual: i64,
    zero_day: Option<NaiveDate>,
}

/// Только сводка по точкам. Для уведомления не загружаем все заказы и строки журнала.
async fn balances(
    tx: &DatabaseTransaction,
    today: NaiveDate,
) -> Result<BTreeMap<i64, Balance>, CoreError> {
    use entry::Column as C;
    let rows = entry::Entity::find()
        .filter(C::Day.lte(today))
        .filter(sea_orm::Condition::any()
            .add(C::Method.is_null())
            .add(C::Kind.eq(CashKind::Opening.as_str())))
        .select_only()
        .column(C::PointId)
        .column_as(
            Expr::cust("CAST(SUM(CASE WHEN method IS NULL THEN amount ELSE 0 END) AS BIGINT)"),
            "unknown",
        )
        .column_as(C::Id.max(), "last_id")
        .column_as(
            Expr::cust("CAST(MAX(CASE WHEN kind IN ('opening','legacy_adjustment') THEN 1 ELSE 0 END) AS BIGINT)"),
            "manual",
        )
        .column_as(
            Expr::cust("MAX(CASE WHEN kind = 'opening' AND method IS NULL AND counted = 0 THEN day END)"),
            "zero_day",
        )
        .group_by(C::PointId)
        .into_model::<Balance>()
        .all(tx)
        .await?;
    Ok(rows.into_iter().map(|row| (row.point_id, row)).collect())
}

fn money(amount: i64) -> Result<Money, CoreError> {
    add(Money::ZERO, Money::from_kopecks(amount))
}

async fn review(
    tx: &DatabaseTransaction,
    today: NaiveDate,
    query: &LegacyCashQuery,
) -> Result<LegacyCashReview, CoreError> {
    use entry::Column as C;
    let (limit, offset) = read::cash_page(query.point_id, query.limit, query.offset)?;
    let Some((id, at)) = latest(tx).await? else {
        return Ok(LegacyCashReview::default());
    };
    let mut result = LegacyCashReview {
        import_id: Some(id),
        imported_at: Some(at),
        day: Some(at.date()),
        ..Default::default()
    };
    let sums = totals(tx, id, Some(today)).await?;
    if sums.is_empty() {
        return Ok(result);
    }
    let saved = decisions(tx).await?;
    let names = read::point_names(tx).await?;
    let balances = balances(tx, today).await?;
    for row in sums {
        let point_id = row.point_id;
        let balance = balances.get(&point_id);
        let unknown = money(balance.map_or(0, |b| b.unknown))?;
        let amount = money(row.amount)?;
        let reviewed = saved
            .get(&point_id)
            .is_some_and(|s| s.through >= row.last_day)
            || balance
                .and_then(|b| b.zero_day)
                .is_some_and(|day| day > row.last_day);
        let pending = !reviewed && unknown > Money::ZERO;
        // При любой ручной поправке неизвестно, куда сотрудник уже разнёс авансы.
        let can_exclude = pending
            && unknown >= amount
            && balance.is_some_and(|b| b.manual == 0)
            && row.last_day <= at.date()
            && at.date() <= today;
        let after = if can_exclude {
            add(unknown, neg(amount)?)?
        } else {
            unknown
        };
        let count = row.count as u64;
        let last = balance.map_or(0, |b| b.last_id);
        let revision = format!(
            "{id}/{at}/{point_id}/{last}/{count}/{}/{}/{can_exclude}/{reviewed}",
            row.amount,
            unknown.kopecks()
        );
        if query.point_id.is_none_or(|p| p == point_id) {
            result.total += count;
        }
        result.points.push(LegacyCashPoint {
            point_id,
            point: read::name(&names, point_id),
            amount,
            unknown,
            after,
            count,
            pending,
            can_exclude,
            reviewed,
            revision,
        });
    }
    if result.total > offset {
        let mut list = advances(id).filter(C::Day.lte(today));
        if let Some(point) = query.point_id {
            list = list.filter(C::PointId.eq(point));
        }
        for (order_id, day, value, point_id) in list
            .select_only()
            .columns([C::OrderId, C::Day, C::Amount, C::PointId])
            .order_by_desc(C::Day)
            .order_by_desc(C::Id)
            .offset(offset)
            .limit(limit)
            .into_tuple::<(i64, NaiveDate, i64, i64)>()
            .all(tx)
            .await?
        {
            result.items.push(LegacyCashItem {
                order_id,
                day,
                amount: money(value)?,
                point_id,
            });
        }
    }
    Ok(result)
}

impl Core {
    pub fn check_cash_review_rights(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::CashView)?;
        actor.require(Permission::CashManage)
    }

    /// Состав перенесённых предоплат и возможное изменение остатка по точкам.
    pub async fn legacy_cash_review(
        &self,
        actor: &Actor,
        query: &LegacyCashQuery,
    ) -> Result<LegacyCashReview, CoreError> {
        self.check_cash_review_rights(actor)?;
        let tx = crate::core::read_snapshot(&self.db).await?;
        let result = review(&tx, self.now().date(), query).await?;
        tx.rollback().await?;
        Ok(result)
    }

    pub async fn resolve_legacy_cash(
        &self,
        actor: &Actor,
        decision: LegacyCashDecision,
    ) -> Result<LegacyCashReview, CoreError> {
        self.check_cash_review_rights(actor)?;
        let (tx, actor) = self.begin_write_as(actor).await?;
        self.check_cash_review_rights(&actor)?;
        let now = self.now();
        let query = LegacyCashQuery {
            point_id: Some(decision.point_id),
            ..Default::default()
        };
        let current = review(&tx, now.date(), &query).await?;
        let point = current
            .points
            .iter()
            .find(|p| {
                p.point_id == decision.point_id && p.pending && p.revision == decision.revision
            })
            .ok_or_else(|| {
                invalid(
                    "revision",
                    "Состав кассы изменился или точку уже сверили. Обновите данные",
                )
            })?;
        if decision.exclude {
            if !point.can_exclude {
                return Err(invalid("exclude", "Проверьте начальный остаток вручную"));
            }
            let day = current
                .day
                .ok_or_else(|| invalid("revision", "Перенос не найден"))?;
            for row in adjustments(
                &tx,
                &actor,
                current
                    .import_id
                    .ok_or_else(|| invalid("revision", "Перенос не найден"))?,
                now,
                day,
                Some(point.point_id),
            )
            .await?
            {
                self.record_cash(&tx, &actor, row).await?;
            }
        } else {
            write_audit(
                &tx,
                now,
                &actor,
                NewAuditEntry {
                    action: "cash.legacy_reviewed",
                    order_id: None,
                    client_id: None,
                    stock_item_id: None,
                    summary: format!(
                        "Касса · предоплаты MyWork 2 оставлены без изменений · {}",
                        point.point
                    ),
                    details: Some(json!({"import_id":current.import_id,"point_id":point.point_id})),
                },
            )
            .await?;
        }
        let mut saved = decisions(&tx).await?;
        let previous = saved.get(&point.point_id).and_then(|s| s.excluded_through);
        saved.insert(
            point.point_id,
            Reviewed {
                through: now.date(),
                excluded_through: if decision.exclude {
                    Some(now.date())
                } else {
                    previous
                },
            },
        );
        settings::put(&tx, KEY, &json!(saved)).await?;
        let updated = review(&tx, now.date(), &query).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(updated)
    }
}

/// Старые платежи уже входят в остаток на начало дня переноса. Для них
/// записываем ожидаемую и фактическую суммы, как при ручной сверке. Авансы
/// самого дня переноса корректируем в оборотах, не уменьшая входящий остаток.
async fn adjustments(
    tx: &DatabaseTransaction,
    actor: &Actor,
    id: i64,
    now: NaiveDateTime,
    day: NaiveDate,
    point: Option<i64>,
) -> Result<Vec<entry::Model>, CoreError> {
    use entry::Column as C;
    let mut source = advances(id);
    if let Some(point) = point {
        source = source
            .filter(C::PointId.eq(point))
            .filter(C::Day.lte(now.date()));
    }
    let per_day = source
        .select_only()
        .columns([C::PointId, C::Day])
        .column_as(Expr::cust("CAST(SUM(amount) AS BIGINT)"), "amount")
        .group_by(C::PointId)
        .group_by(C::Day)
        .into_tuple::<(i64, NaiveDate, i64)>()
        .all(tx)
        .await?;
    let mut grouped = BTreeMap::new();
    for (point, paid, amount) in per_day {
        // В новом импорте у аванса может быть ошибочная будущая дата.
        let sum = grouped
            .entry((point, paid.max(day), paid < day))
            .or_insert(Money::ZERO);
        *sum = add(*sum, money(amount)?)?;
    }
    let mut rows = Vec::with_capacity(grouped.len());
    for ((point_id, day, opening), amount) in grouped {
        let mut row = write::blank(actor, now, CashKind::LegacyAdjustment, point_id);
        row.amount = neg(amount)?.kopecks();
        row.day = day;
        row.payment_time = None;
        if opening {
            let before = read::opening(tx, point_id, day, None).await?;
            row.expected = Some(before.kopecks());
            row.counted = Some(add(before, neg(amount)?)?.kopecks());
        }
        row.note = "Исключены предоплаты из MyWork 2. Платежи в заказах сохранены".into();
        rows.push(row);
    }
    Ok(rows)
}

/// Выполняется внутри транзакции импорта. Пользователь из прежней базы мог исчезнуть.
pub(crate) async fn import_cash_choice(
    tx: &DatabaseTransaction,
    actor: &Actor,
    import_id: i64,
    now: NaiveDateTime,
    include: bool,
) -> Result<(), CoreError> {
    let mut saved = Decisions::new();
    for row in totals(tx, import_id, None).await? {
        saved.insert(
            row.point_id,
            Reviewed {
                through: row.last_day,
                excluded_through: (!include).then_some(row.last_day),
            },
        );
    }
    if !include {
        for mut row in adjustments(tx, actor, import_id, now, now.date(), None).await? {
            row.user_id = None;
            write::insert(tx, row).await?;
        }
    }
    settings::put(tx, KEY, &json!(saved)).await
}

/// В открытой форме ещё может быть остаток до вычета или отмены аванса.
/// Встречная запись в оборотах дня не меняет сумму на его начало.
pub(super) async fn check_opening_reduction(
    tx: &DatabaseTransaction,
    point_id: i64,
    day: NaiveDate,
) -> Result<(), CoreError> {
    use entry::Column as C;
    let Some((id, _)) = latest(tx).await? else {
        return Ok(());
    };
    let entries = entry::Entity::find()
        .filter(C::PointId.eq(point_id))
        .filter(C::Method.is_null());
    if entries
        .clone()
        .filter(C::Kind.eq(CashKind::LegacyAdjustment.as_str()))
        .filter(C::Expected.is_not_null())
        .filter(C::Day.gt(day))
        .one(tx)
        .await?
        .is_some()
    {
        return Err(invalid(
            "day",
            "Остаток уже сверяли. Выберите дату последней сверки или более поздний день",
        ));
    }
    let sources = entries
        .clone()
        .select_only()
        .column(C::Id)
        .filter(C::Kind.eq(CashKind::Payment.as_str()))
        .filter(C::Estimated.eq(true))
        .filter(C::Day.lt(day))
        .filter(C::OrderId.in_subquery(imported_orders(id)))
        .into_query();
    let compensated = entries
        .clone()
        .select_only()
        .column(C::RelatedId)
        .filter(C::Kind.eq(CashKind::LegacyAdjustment.as_str()))
        .filter(C::RelatedId.is_not_null())
        .into_query();
    if entries
        .filter(C::Kind.eq(CashKind::PaymentCancel.as_str()))
        .filter(C::Day.gte(day))
        .filter(C::RelatedId.in_subquery(sources))
        .filter(C::RelatedId.not_in_subquery(compensated))
        .one(tx)
        .await?
        .is_some()
    {
        return Err(invalid(
            "day",
            "Предоплату из MyWork 2 уже отменили. Сверьте остаток на следующий день после отмены",
        ));
    }
    Ok(())
}

/// После ручного пересчёта остаток на начало дня уже задан целиком, даже если
/// сотрудник оставил ненулевую сумму. Удаление старого аванса не меняет её.
pub(super) async fn cancel_excluded(
    tx: &DatabaseTransaction,
    actor: &Actor,
    now: NaiveDateTime,
    source: &entry::Model,
) -> Result<(), CoreError> {
    use entry::Column as C;
    let excluded = decisions(tx)
        .await?
        .get(&source.point_id)
        .and_then(|s| s.excluded_through)
        .is_some_and(|day| day >= source.day);
    if !excluded
        && entry::Entity::find()
            .filter(C::PointId.eq(source.point_id))
            .filter(C::Kind.eq(CashKind::Opening.as_str()))
            .filter(C::Method.is_null())
            .filter(C::Day.gt(source.day))
            .filter(C::Day.lte(now.date()))
            .one(tx)
            .await?
            .is_none()
    {
        return Ok(());
    }
    let Some((id, _)) = latest(tx).await? else {
        return Ok(());
    };
    if advances(id)
        .filter(entry::Column::Id.eq(source.id))
        .one(tx)
        .await?
        .is_none()
    {
        return Ok(());
    }
    let mut row = write::blank(actor, now, CashKind::LegacyAdjustment, source.point_id);
    row.amount = source.amount;
    row.related_id = Some(source.id);
    row.order_id = source.order_id;
    row.note = "Предоплата MyWork 2 удалена. Сверенный остаток сохранён".into();
    write::insert(tx, row).await?;
    Ok(())
}
