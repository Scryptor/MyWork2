//! Итоги считаются на том же снимке, что и страница журнала. Денежные суммы не проходят через float.
use super::{
    CashBook, CashFilter, CashGroup, CashLine, CashOpening, CashOpeningQuery, CashTotals, add,
    invalid, neg,
};
use crate::{Actor, Core, CoreError};
use chrono::NaiveDate;
use mw_db::entity::{cash_entry as entry, service_point, stock_operation};
use mw_domain::{
    cash::CashKind, money::Money, payment::PaymentMethod, permission::Permission,
    search::normalize_search,
};
use sea_orm::{
    ColumnTrait, Condition, DatabaseTransaction, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect,
};
use std::collections::{BTreeMap, HashMap, HashSet};

type Groups = BTreeMap<String, CashTotals>;
type Names = HashMap<i64, String>;

pub(super) fn kind(row: &entry::Model) -> Result<CashKind, CoreError> {
    parse_kind(&row.kind)
}

fn parse_kind(value: &str) -> Result<CashKind, CoreError> {
    value
        .parse()
        .map_err(|_| CoreError::Internal("Неизвестный вид операции кассы".into()))
}

pub(super) fn method(row: &entry::Model) -> Result<Option<PaymentMethod>, CoreError> {
    row.method
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| CoreError::Internal("Неизвестный способ оплаты в кассе".into()))
}

pub(super) fn point_scope(id: i64) -> Condition {
    Condition::any()
        .add(entry::Column::PointId.eq(id))
        .add(entry::Column::TargetPointId.eq(id))
}

fn point_entries(point: Option<i64>) -> sea_orm::Select<entry::Entity> {
    let mut query = entry::Entity::find();
    if let Some(id) = point {
        query = query.filter(point_scope(id));
    }
    query
}

pub(super) fn cash_page(
    point: Option<i64>,
    limit: Option<u64>,
    offset: Option<u64>,
) -> Result<(u64, u64), CoreError> {
    let (limit, offset) = (limit.unwrap_or(50), offset.unwrap_or(0));
    crate::page::validate_page(limit, offset)?;
    if point.is_some_and(|id| id < 0) {
        return Err(invalid("point_id", "Неизвестная точка"));
    }
    Ok((limit, offset))
}

pub(super) async fn point_names(tx: &DatabaseTransaction) -> Result<Names, CoreError> {
    let mut names: Names = service_point::Entity::find()
        .all(tx)
        .await?
        .into_iter()
        .map(|p| (p.id, crate::reports::point_title(&p.name, p.archived)))
        .collect();
    names.insert(0, "Без точки".into());
    Ok(names)
}

pub(super) fn name(names: &Names, id: i64) -> String {
    names
        .get(&id)
        .cloned()
        .unwrap_or_else(|| format!("Точка №{id}"))
}

/// Для входящего остатка достаточно оборота по каждой паре точек и способу.
/// Предыдущие годы не должны появляться в памяти в виде отдельных платежей.
#[derive(sea_orm::FromQueryResult)]
struct Balance {
    point_id: i64,
    target_point_id: Option<i64>,
    method: Option<String>,
    estimated: bool,
    amount: i64,
}

impl From<&entry::Model> for Balance {
    fn from(row: &entry::Model) -> Self {
        Self {
            point_id: row.point_id,
            target_point_id: row.target_point_id,
            method: row.method.clone(),
            estimated: row.estimated,
            amount: row.amount,
        }
    }
}

impl Balance {
    fn delta(&self, point: Option<i64>) -> Result<Money, CoreError> {
        let value = Money::from_kopecks(self.amount);
        match (self.target_point_id, point) {
            (Some(_), None) => Ok(Money::ZERO),
            (Some(target), Some(p)) if target == p => neg(value),
            _ => Ok(value),
        }
    }
}

fn group_balances(query: sea_orm::Select<entry::Entity>) -> sea_orm::Select<entry::Entity> {
    use entry::Column as C;
    // PostgreSQL расширяет SUM(bigint) до numeric. Возвращаем целые копейки на обеих СУБД.
    query
        .select_only()
        .columns([C::PointId, C::TargetPointId, C::Method, C::Estimated])
        .column_as(
            sea_orm::sea_query::Expr::cust("CAST(SUM(amount) AS BIGINT)"),
            "amount",
        )
        .group_by(C::PointId)
        .group_by(C::TargetPointId)
        .group_by(C::Method)
        .group_by(C::Estimated)
}

async fn balances(
    tx: &DatabaseTransaction,
    query: sea_orm::Select<entry::Entity>,
) -> Result<Vec<Balance>, CoreError> {
    Ok(group_balances(query)
        .into_model::<Balance>()
        .all(tx)
        .await?)
}

/// Детализации достаточно и для итогов, и для всех фильтров кроме текстового поиска.
#[derive(sea_orm::FromQueryResult)]
struct Turnover {
    #[sea_orm(nested)]
    balance: Balance,
    kind: String,
    category: String,
    employee: String,
    entries: i64,
}

impl Turnover {
    fn selected(&self, f: &CashFilter) -> bool {
        f.kind.is_none_or(|k| k.as_str() == self.kind)
            && f.method
                .as_deref()
                .is_none_or(|m| self.balance.method.as_deref().unwrap_or("unknown") == m)
            && f.category.as_ref().is_none_or(|s| s == &self.category)
            && f.employee.as_ref().is_none_or(|s| s == &self.employee)
    }
}

async fn turnovers(
    tx: &DatabaseTransaction,
    query: sea_orm::Select<entry::Entity>,
) -> Result<Vec<Turnover>, CoreError> {
    use entry::Column as C;
    Ok(group_balances(query)
        .columns([C::Kind, C::Category, C::Employee])
        .column_as(sea_orm::sea_query::Expr::cust("COUNT(*)"), "entries")
        .group_by(C::Kind)
        .group_by(C::Category)
        .group_by(C::Employee)
        .into_model::<Turnover>()
        .all(tx)
        .await?)
}

impl CashTotals {
    fn record(
        &mut self,
        kind: CashKind,
        amount: Money,
        before: bool,
        transfer: bool,
    ) -> Result<(), CoreError> {
        self.closing = add(self.closing, amount)?;
        if before {
            self.opening = add(self.opening, amount)?;
        } else if transfer {
            self.transfer = add(self.transfer, amount)?;
        } else {
            match kind {
                CashKind::Income | CashKind::Payment => self.income = add(self.income, amount)?,
                CashKind::Expense | CashKind::Refund => {
                    self.expense = add(self.expense, neg(amount)?)?
                }
                _ => self.adjustment = add(self.adjustment, amount)?,
            }
        }
        Ok(())
    }
}

/// Сводка показывает сверки первого дня и в журнале, поэтому отбирает их отдельно.
fn opening_parts(day: NaiveDate) -> (Condition, Condition) {
    let history = Condition::all().add(entry::Column::Day.lt(day));
    let first = Condition::all()
        .add(
            Condition::any()
                .add(entry::Column::Kind.eq(CashKind::Opening.as_str()))
                .add(
                    Condition::all()
                        .add(entry::Column::Kind.eq(CashKind::LegacyAdjustment.as_str()))
                        .add(entry::Column::Expected.is_not_null()),
                ),
        )
        .add(entry::Column::Day.eq(day));
    (history, first)
}

fn opening_entries(point: Option<i64>, day: NaiveDate) -> sea_orm::Select<entry::Entity> {
    let (history, first) = opening_parts(day);
    let mut query = point_entries(point)
        .filter(Condition::any().add(history).add(first))
        .filter(entry::Column::Amount.ne(0));
    // У перевода и его сторно нет вклада в остаток всей сети.
    if point.is_none() {
        query = query.filter(entry::Column::TargetPointId.is_null());
    }
    query
}

async fn opening_amount(
    tx: &DatabaseTransaction,
    query: sea_orm::Select<entry::Entity>,
    point: Option<i64>,
) -> Result<Money, CoreError> {
    balances(tx, query)
        .await?
        .into_iter()
        .try_fold(Money::ZERO, |total, row| add(total, row.delta(point)?))
}

/// Сверка на начало дня под блокировкой писателя.
pub(super) async fn opening(
    tx: &DatabaseTransaction,
    id: i64,
    day: NaiveDate,
    method: Option<PaymentMethod>,
) -> Result<Money, CoreError> {
    let query = opening_entries(Some(id), day).filter(match method {
        Some(method) => entry::Column::Method.eq(method.as_str()),
        None => entry::Column::Method.is_null(),
    });
    opening_amount(tx, query, Some(id)).await
}

/// Те же условия, что у `Turnover::selected`, для получения самих строк журнала.
fn filtered(
    mut query: sea_orm::Select<entry::Entity>,
    f: &CashFilter,
) -> sea_orm::Select<entry::Entity> {
    use entry::Column as C;
    if let Some(kind) = f.kind {
        query = query.filter(C::Kind.eq(kind.as_str()));
    }
    if let Some(method) = f.method.as_deref() {
        query = query.filter(if method == "unknown" {
            C::Method.is_null()
        } else {
            C::Method.eq(method)
        });
    }
    if let Some(category) = &f.category {
        query = query.filter(C::Category.eq(category));
    }
    if let Some(employee) = &f.employee {
        query = query.filter(C::Employee.eq(employee));
    }
    query
}

fn matches_search(row: &entry::Model, search: &str) -> bool {
    search.is_empty()
        || [row.order_id, row.warranty_order_id]
            .into_iter()
            .flatten()
            .any(|id| id.to_string() == search.trim_start_matches('№').trim())
        || [
            &row.contact,
            &row.note,
            &row.category,
            &row.employee,
            &row.received_by,
        ]
        .iter()
        .any(|s| normalize_search(s).contains(search))
}

fn groups(rows: Groups, label: impl Fn(&str) -> String) -> Vec<CashGroup> {
    rows.into_iter()
        .map(|(key, totals)| CashGroup {
            label: label(&key),
            key,
            totals,
        })
        .collect()
}

fn label_or(key: &str, otherwise: &str) -> String {
    if key.is_empty() {
        otherwise.to_owned()
    } else {
        key.to_owned()
    }
}

#[derive(Default)]
struct Overview {
    book: CashBook,
    by_method: Groups,
    by_point: Groups,
    by_category: Groups,
    by_employee: Groups,
}

impl Overview {
    fn collect_balance(
        &mut self,
        row: Balance,
        kind: CashKind,
        scope: Option<i64>,
        before: bool,
    ) -> Result<Money, CoreError> {
        let amount = row.delta(scope)?;
        let transfer = row.target_point_id.is_some();
        self.book.estimated |= row.estimated;
        self.book.totals.record(kind, amount, before, transfer)?;
        for point in [Some(row.point_id), row.target_point_id]
            .into_iter()
            .flatten()
        {
            if scope.is_none_or(|id| id == point) {
                self.by_point.entry(point.to_string()).or_default().record(
                    kind,
                    row.delta(Some(point))?,
                    before,
                    transfer,
                )?;
            }
        }
        self.by_method
            .entry(row.method.unwrap_or_else(|| "unknown".into()))
            .or_default()
            .record(kind, amount, before, transfer)?;
        Ok(amount)
    }

    fn collect(
        &mut self,
        row: Turnover,
        f: &CashFilter,
        before: bool,
        count_groups: bool,
    ) -> Result<(), CoreError> {
        let kind = parse_kind(&row.kind)?;
        let selected = count_groups && row.selected(f);
        let transfer = row.balance.target_point_id.is_some();
        let amount = self.collect_balance(row.balance, kind, f.point_id, before)?;
        if !before {
            self.by_category
                .entry(row.category)
                .or_default()
                .record(kind, amount, false, transfer)?;
            self.by_employee
                .entry(row.employee)
                .or_default()
                .record(kind, amount, false, transfer)?;
        }
        if selected {
            self.book.selected.record(kind, amount, before, transfer)?;
            self.book.total += row.entries as u64;
        }
        Ok(())
    }

    fn finish(mut self, names: &Names) -> CashBook {
        self.book.by_point = groups(self.by_point, |key| {
            name(names, key.parse().unwrap_or_default())
        });
        self.book.by_method = groups(self.by_method, |key| {
            key.parse()
                .map_or("Не указан", PaymentMethod::label_ru)
                .into()
        });
        self.book.by_category = groups(self.by_category, |key| label_or(key, "Без статьи"));
        self.book.by_employee = groups(self.by_employee, |key| label_or(key, "Без входа"));
        self.book
    }
}

fn line(
    row: entry::Model,
    kind: CashKind,
    names: &Names,
    amount: Money,
) -> Result<CashLine, CoreError> {
    Ok(CashLine {
        id: row.id,
        kind,
        day: row.day,
        payment_time: row.payment_time,
        created_at: row.created_at,
        point_id: row.point_id,
        point: name(names, row.point_id),
        target_point_id: row.target_point_id,
        target_point: row.target_point_id.map(|id| name(names, id)),
        method: method(&row)?,
        amount,
        category: row.category,
        contact: row.contact,
        note: row.note,
        employee: row.employee,
        received_by: row.received_by,
        order_id: row.order_id,
        warranty_order_id: row.warranty_order_id,
        related_id: row.related_id,
        estimated: row.estimated,
        expected: row.expected.map(Money::from_kopecks),
        counted: row.counted.map(Money::from_kopecks),
        can_reverse: kind.reversible(),
        refundable: Money::ZERO,
    })
}

async fn mark_reversed(tx: &DatabaseTransaction, lines: &mut [CashLine]) -> Result<(), CoreError> {
    let ids: Vec<_> = lines
        .iter()
        .filter(|l| l.can_reverse)
        .map(|l| l.id)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut reversed: HashSet<i64> = entry::Entity::find()
        .select_only()
        .column(entry::Column::RelatedId)
        .filter(entry::Column::Kind.eq(CashKind::Reverse.as_str()))
        .filter(entry::Column::RelatedId.is_in(ids.iter().copied()))
        .into_tuple::<i64>()
        .all(tx)
        .await?
        .into_iter()
        .collect();
    // Отдельная отмена денежной части оставила бы склад и отчёт без исправления.
    reversed.extend(
        stock_operation::Entity::find()
            .select_only()
            .column(stock_operation::Column::CashEntryId)
            .filter(stock_operation::Column::CashEntryId.is_in(ids))
            .into_tuple::<i64>()
            .all(tx)
            .await?,
    );
    for row in lines {
        row.can_reverse &= !reversed.contains(&row.id);
    }
    Ok(())
}

impl Core {
    pub async fn cash_opening(
        &self,
        actor: &Actor,
        f: &CashOpeningQuery,
    ) -> Result<CashOpening, CoreError> {
        actor.require(Permission::CashView)?;
        let (limit, offset) = cash_page(f.point_id, f.limit, f.offset)?;
        let tx = crate::core::read_snapshot(&self.db).await?;
        let query = opening_entries(f.point_id, f.day);
        let amount = opening_amount(&tx, query.clone(), f.point_id).await?;
        let total = query.clone().count(&tx).await?;
        let names = point_names(&tx).await?;
        let rows = query
            .order_by_desc(entry::Column::Day)
            .order_by_desc(entry::Column::Id)
            .offset(offset)
            .limit(limit)
            .all(&tx)
            .await?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let kind = kind(&row)?;
            let delta = Balance::from(&row).delta(f.point_id)?;
            let mut item = line(row, kind, &names, delta)?;
            item.can_reverse = false;
            items.push(item);
        }
        tx.rollback().await?;
        Ok(CashOpening {
            amount,
            total,
            items,
        })
    }

    pub async fn cash_book(
        &self,
        actor: &Actor,
        filter: &CashFilter,
    ) -> Result<CashBook, CoreError> {
        self.cash_snapshot(actor, filter, false).await
    }

    pub(crate) async fn cash_snapshot(
        &self,
        actor: &Actor,
        f: &CashFilter,
        export: bool,
    ) -> Result<CashBook, CoreError> {
        actor.require(Permission::CashView)?;
        crate::reports::check_period(f.from, f.to)?;
        let (limit, offset) = cash_page(f.point_id, f.limit, f.offset)?;
        if f.method
            .as_deref()
            .is_some_and(|m| m != "unknown" && m.parse::<PaymentMethod>().is_err())
        {
            return Err(invalid("method", "Неизвестный способ оплаты"));
        }
        let search = normalize_search(f.search.as_deref().unwrap_or(""));
        let tx = crate::core::read_snapshot(&self.db).await?;
        let names = point_names(&tx).await?;
        let mut view = Overview::default();
        let mut query = point_entries(f.point_id);
        if let Some(end) = f.to {
            query = query.filter(entry::Column::Day.lte(end));
        }
        let mut period = query.clone();
        let page_only = !export && search.is_empty();
        if let Some(start) = f.from {
            let (history, first) = opening_parts(start);
            for balance in balances(&tx, query.clone().filter(history)).await? {
                view.collect_balance(balance, CashKind::Opening, f.point_id, true)?;
            }
            for group in turnovers(&tx, query.clone().filter(first.clone())).await? {
                view.collect(group, f, true, page_only)?;
            }
            query = query.filter(entry::Column::Day.gte(start));
            period = query.clone().filter(first.not());
        }
        for group in turnovers(&tx, period).await? {
            view.collect(group, f, false, page_only)?;
        }

        let query = filtered(query, f)
            .order_by_desc(entry::Column::Day)
            .order_by_desc(entry::Column::Id);
        let mut cursor = None;
        // Для обычной страницы достаточно одного запроса. Для поиска и выгрузки
        // перебираем порции после отбора в БД, пока не закончатся записи.
        loop {
            let mut chunk = query.clone();
            if page_only {
                chunk = chunk.offset(offset).limit(limit);
            } else {
                if let Some((day, id)) = cursor {
                    chunk = chunk.filter(
                        Condition::any().add(entry::Column::Day.lt(day)).add(
                            Condition::all()
                                .add(entry::Column::Day.eq(day))
                                .add(entry::Column::Id.lt(id)),
                        ),
                    );
                }
                chunk = chunk.limit(512);
            }
            let rows = chunk.all(&tx).await?;
            let Some(last) = rows.last() else {
                break;
            };
            cursor = Some((last.day, last.id));
            let done = page_only || rows.len() < 512;
            for row in rows {
                if !matches_search(&row, &search) {
                    continue;
                }
                let kind = kind(&row)?;
                let amount = Balance::from(&row).delta(f.point_id)?;
                let book = &mut view.book;
                if !page_only {
                    let before = f.from == Some(row.day)
                        && (kind == CashKind::Opening
                            || (kind == CashKind::LegacyAdjustment && row.expected.is_some()));
                    book.selected
                        .record(kind, amount, before, row.target_point_id.is_some())?;
                    let index = book.total;
                    book.total += 1;
                    if export {
                        crate::export::ensure_rows(book.items.len() + 1, crate::EXPORT_ROWS_MAX)?;
                    } else if index < offset || index >= offset + limit {
                        continue;
                    }
                }
                // При просмотре всей сети перемещение показываем со стороны отправителя.
                let shown = if f.point_id.is_none() {
                    Money::from_kopecks(row.amount)
                } else {
                    amount
                };
                book.items.push(line(row, kind, &names, shown)?);
            }
            if done {
                break;
            }
        }
        if !export {
            mark_reversed(&tx, &mut view.book.items).await?;
            super::refunds::mark(&tx, &mut view.book.items).await?;
            if !actor.permissions().contains(Permission::OrdersEdit) {
                for line in &mut view.book.items {
                    if line.warranty_order_id.is_some() {
                        line.can_reverse = false;
                    }
                }
            }
            if let Some(point) = f.point_id {
                view.book.shift = super::shifts::current(&tx, point).await?;
            }
        }
        tx.rollback().await?;
        Ok(view.finish(&names))
    }
}
