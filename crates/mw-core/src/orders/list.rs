//! Список заказов: поиск по тексту заказа и клиента, фильтры, сортировка, штрихкод, нумерация.

use chrono::{Duration, NaiveDateTime};
use mw_db::entity::{client, order, status};
use mw_db::ids::{IdTable, max_id, next_id, set_next_id};
use mw_domain::barcode::{normalize_scanned, order_barcode};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::search::{like_contains, normalize_search, partner_number_key, search_tokens};
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{
    Asterisk, Condition, Expr, ExprTrait, Func, LikeExpr, NullOrdering, Order, Query,
    SelectStatement, SimpleExpr,
};
use sea_orm::{ConnectionTrait, FromQueryResult, StatementBuilder};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::handoffs::{handoffs_by_order, latest_matches};
use super::{PaymentSums, payment_sums_by_order};
use crate::page::validate_page;
use crate::sql::text_sort;
use crate::{Actor, Core, CoreError, NewAuditEntry, Page, write_audit};

/// Фильтр по тому, выдан ли заказ (по виду его статуса).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum IssuedFilter {
    /// Все заказы.
    #[default]
    Any,
    /// В работе: вид статуса не `issued`.
    InService,
    /// Выданные: вид статуса `issued`.
    Issued,
}

/// Условия списка заказов.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderFilter {
    /// Слова поиска по тексту заказа и клиента; все слова должны найтись (И).
    pub query: String,
    /// Пусто — любые статусы.
    pub status_ids: Vec<i64>,
    pub service_point_id: Option<i64>,
    pub client_id: Option<i64>,
    pub need_call: Option<bool>,
    pub need_parts: Option<bool>,
    pub issued: IssuedFilter,
    /// Диагностика дольше `diagnostics_overdue_days` суток.
    pub overdue_diagnostics: bool,
    /// Показывать и удалённые (нужно право `orders_delete`).
    pub include_deleted: bool,
    /// Тип устройства; сравнение по ключу (без учёта регистра).
    pub device_type: Option<String>,
    /// Бренд; сравнение по ключу.
    pub brand: Option<String>,
    /// Имя мастера в заказе; сравнение по ключу (без учёта регистра). Для старых сохранённых видов
    /// списка: новый выбор — по `master_user_id`.
    pub master: Option<String>,
    /// Мастер — пользователь.
    pub master_user_id: Option<i64>,
    pub receiver: Option<crate::HandoffActor>,
    pub issuer: Option<crate::HandoffActor>,
    /// Переход из отчёта по действиям, включая предыдущие обращения.
    pub handoff: Option<crate::HandoffSelection>,
    /// Принят не раньше (включительно).
    pub received_from: Option<NaiveDateTime>,
    /// Принят не позже (включительно).
    pub received_to: Option<NaiveDateTime>,
    /// Выдан не раньше (включительно).
    pub issued_from: Option<NaiveDateTime>,
    /// Выдан не позже (включительно).
    pub issued_to: Option<NaiveDateTime>,
    /// «Давно готовы»: вид статуса `ready` дольше `ready_stale_days` суток.
    pub stale_ready: bool,
}

/// Поле, по которому сортируется список заказов.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum OrderSortField {
    /// Номер заказа.
    Id,
    /// Дата приёма (по умолчанию).
    #[default]
    ReceivedAt,
    /// Дата выдачи.
    IssuedAt,
    /// Имя клиента.
    ClientName,
    /// Тип устройства.
    DeviceType,
    /// Бренд.
    Brand,
    /// Модель.
    Model,
    /// Название статуса.
    Status,
    /// Мастер.
    Master,
    /// Итоговая цена.
    FinalPrice,
}

/// Порядок списка. Второй ключ всегда `id` по убыванию.
///
/// Тип, бренд, модель и мастер сортируются по нормализованному ключу, остальной текст — двоично
/// (по кодовым точкам) на обеих СУБД; пустые `issued_at` и
/// `final_price` всегда в конце, при любом направлении.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderSort {
    pub field: OrderSortField,
    pub descending: bool,
}

impl Default for OrderSort {
    fn default() -> Self {
        Self {
            field: OrderSortField::ReceivedAt,
            descending: true,
        }
    }
}

/// Строка списка заказов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderListItem {
    #[schema(required = true)]
    pub settlement: Option<super::OrderSettlement>,
    /// Номер заказа.
    pub id: i64,
    /// Когда принят (местное время предприятия).
    pub received_at: NaiveDateTime,
    /// Когда выдан (местное время предприятия); пусто, если не выдан.
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    #[schema(required = true)]
    pub received_by: Option<crate::HandoffStamp>,
    #[schema(required = true)]
    pub issued_by: Option<crate::HandoffStamp>,
    /// Номер клиента.
    pub client_id: i64,
    /// Имя клиента.
    pub client_name: String,
    /// Номер заказа у сервиса, передавшего устройство.
    #[schema(required = true)]
    pub partner_order_number: Option<String>,
    /// Телефон клиента.
    pub client_phone: String,
    /// Клиент в чёрном списке.
    pub client_blacklisted: bool,
    /// Номер точки обслуживания; пусто — не указана.
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Номер статуса.
    pub status_id: i64,
    /// Тип устройства.
    pub device_type: String,
    /// Бренд.
    pub brand: String,
    /// Модель.
    pub model: String,
    /// Серийный номер.
    pub serial: String,
    /// Неисправность со слов клиента.
    pub malfunction: String,
    /// Имя мастера, каким оно записано в заказе.
    pub master: String,
    /// Мастер — пользователь; пусто — не выбран.
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
    /// Оценка стоимости: нижняя граница, в копейках.
    #[schema(required = true)]
    pub estimate_from: Option<Money>,
    /// Оценка стоимости: верхняя граница, в копейках.
    #[schema(required = true)]
    pub estimate_to: Option<Money>,
    /// Предоплата, в копейках.
    pub prepayment: Money,
    /// Оплачено: все платежи заказа, в копейках.
    pub paid: Money,
    /// Итоговая цена, в копейках.
    #[schema(required = true)]
    pub final_price: Option<Money>,
    /// Скидка, в копейках.
    pub discount: Money,
    /// Наценка за срочность в копейках.
    pub urgency_fee: Money,
    /// Нужно позвонить клиенту.
    pub need_call: bool,
    /// Нужны запчасти.
    pub need_parts: bool,
    /// Штрихкод заказа.
    pub barcode: String,
    /// Когда удалено (местное время предприятия); пусто, если не удалено.
    #[schema(required = true)]
    pub deleted_at: Option<NaiveDateTime>,
    /// Версия записи для проверки конфликтов правок.
    pub version: i64,
}

#[derive(FromQueryResult)]
struct Row {
    settlement_kind: String,
    settlement_waiver: i64,
    settlement_buyout: i64,
    settlement_debt: i64,
    settlement_paid: i64,
    settlement_reason: String,
    settlement_decision_id: Option<i64>,
    settlement_history: bool,

    id: i64,
    received_at: NaiveDateTime,
    issued_at: Option<NaiveDateTime>,
    client_id: i64,
    client_name: String,
    partner_order_number: Option<String>,
    client_phone: String,
    client_blacklisted: bool,
    service_point_id: Option<i64>,
    status_id: i64,
    device_type: String,
    brand: String,
    model: String,
    serial: String,
    malfunction: String,
    master: String,
    master_user_id: Option<i64>,
    estimate_from: Option<i64>,
    estimate_to: Option<i64>,
    final_price: Option<i64>,
    discount: i64,
    urgency_fee: i64,
    need_call: bool,
    need_parts: bool,
    barcode: String,
    deleted_at: Option<NaiveDateTime>,
    version: i64,
}

impl OrderListItem {
    fn from_row(r: Row, sums: PaymentSums, stamps: super::handoffs::OrderHandoffs) -> Self {
        Self {
            settlement: (r.settlement_kind != "open").then(|| super::OrderSettlement {
                kind: r
                    .settlement_kind
                    .parse()
                    .unwrap_or(mw_domain::settlement::SettlementKind::Review),
                waiver: Money::from_kopecks(r.settlement_waiver),
                buyout: Money::from_kopecks(r.settlement_buyout),
                reason: r.settlement_reason,
                decision_id: r.settlement_decision_id,
                verified_debt: Money::from_kopecks(r.settlement_debt),
                verified_paid: Money::from_kopecks(r.settlement_paid),
                can_verify: r.settlement_history,
            }),
            id: r.id,
            received_at: r.received_at,
            issued_at: r.issued_at,
            received_by: stamps.received_by,
            issued_by: stamps.issued_by,
            client_id: r.client_id,
            client_name: r.client_name,
            partner_order_number: r.partner_order_number,
            client_phone: r.client_phone,
            client_blacklisted: r.client_blacklisted,
            service_point_id: r.service_point_id,
            status_id: r.status_id,
            device_type: r.device_type,
            brand: r.brand,
            model: r.model,
            serial: r.serial,
            malfunction: r.malfunction,
            master: r.master,
            master_user_id: r.master_user_id,
            estimate_from: r.estimate_from.map(Money::from_kopecks),
            estimate_to: r.estimate_to.map(Money::from_kopecks),
            prepayment: sums.prepayment,
            paid: sums.paid,
            final_price: r.final_price.map(Money::from_kopecks),
            discount: Money::from_kopecks(r.discount),
            urgency_fee: Money::from_kopecks(r.urgency_fee),
            need_call: r.need_call,
            need_parts: r.need_parts,
            barcode: r.barcode,
            deleted_at: r.deleted_at,
            version: r.version,
        }
    }
}

pub(super) fn o(c: order::Column) -> Expr {
    Expr::col((order::Entity, c))
}

fn cl(c: client::Column) -> Expr {
    Expr::col((client::Entity, c))
}

pub(super) fn st(c: status::Column) -> Expr {
    Expr::col((status::Entity, c))
}

pub(super) fn contains(col: Expr, pattern: &str) -> SimpleExpr {
    col.like(LikeExpr::new(pattern).escape('\\'))
}

/// `FROM orders JOIN clients JOIN statuses WHERE cond`.
fn base(cond: Condition) -> SelectStatement {
    let mut q = Query::select();
    q.from(order::Entity)
        .inner_join(
            client::Entity,
            o(order::Column::ClientId).equals((client::Entity, client::Column::Id)),
        )
        .inner_join(
            status::Entity,
            o(order::Column::StatusId).equals((status::Entity, status::Column::Id)),
        )
        .cond_where(cond);
    q
}

fn sort_key(
    backend: sea_orm::DatabaseBackend,
    field: OrderSortField,
) -> (SimpleExpr, NullOrdering) {
    use OrderSortField::*;
    let text = |e: Expr| (text_sort(backend, e), NullOrdering::Last);
    match field {
        Id => (o(order::Column::Id), NullOrdering::Last),
        ReceivedAt => (o(order::Column::ReceivedAt), NullOrdering::Last),
        IssuedAt => (o(order::Column::IssuedAt), NullOrdering::Last),
        ClientName => text(cl(client::Column::SearchText)),
        DeviceType => text(o(order::Column::DeviceTypeKey)),
        Brand => text(o(order::Column::BrandKey)),
        Model => text(o(order::Column::ModelKey)),
        Status => (st(status::Column::SortOrder), NullOrdering::Last),
        Master => text(o(order::Column::MasterKey)),
        FinalPrice => (o(order::Column::FinalPrice), NullOrdering::Last),
    }
}

/// «№ 1220» и «Орбита №1220» ищем без знака номера. Один «№» не должен
/// превращаться в пустой фильтр, который возвращает все заказы.
fn order_query(input: &str) -> String {
    let query = input
        .split_whitespace()
        .map(|word| word.trim_start_matches('№'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if query.is_empty() {
        input.trim().to_owned()
    } else {
        query
    }
}

fn rank_numbers(q: &mut SelectStatement, numbers: &[&str]) {
    let ids: Vec<_> = numbers
        .iter()
        .filter_map(|&number| {
            let id = number.parse::<i64>().ok()?;
            (id > 0 && id.to_string() == number).then_some(id)
        })
        .collect();
    if !ids.is_empty() {
        q.order_by_expr(
            Expr::case(o(order::Column::Id).is_in(ids), 1)
                .finally(0)
                .into(),
            Order::Desc,
        );
    }
    let keys: Vec<_> = numbers
        .iter()
        .map(|number| partner_number_key(number))
        .filter(|key| !key.is_empty())
        .collect();
    if !keys.is_empty() {
        q.order_by_expr(
            Expr::case(o(order::Column::PartnerOrderNumberKey).is_in(keys), 1)
                .finally(0)
                .into(),
            Order::Desc,
        );
    }
}

/// Точные номера идут до прочих совпадений на всех страницах списка и в выгрузке.
/// Для сравнения нужен исходный запрос, пока search_tokens не сократил длинное число.
fn order_rows(
    q: &mut SelectStatement,
    backend: sea_orm::DatabaseBackend,
    sort: OrderSort,
    query: &str,
) {
    let query = order_query(query);
    if !query.is_empty() {
        rank_numbers(q, &[&query]);
        // После полного совпадения учитываем номер рядом с названием сервиса.
        // Части обычного телефонного номера по отдельности не ранжируем.
        if query.contains(' ') && query.contains(char::is_alphabetic) {
            let numbers: Vec<_> = query
                .split_whitespace()
                .filter(|word| word.chars().any(|c| c.is_ascii_digit()))
                .collect();
            rank_numbers(q, &numbers);
        }
    }
    let (key, nulls) = sort_key(backend, sort.field);
    let direction = if sort.descending {
        Order::Desc
    } else {
        Order::Asc
    };
    q.order_by_expr_with_nulls(key, direction, nulls)
        .order_by_expr(o(order::Column::Id), Order::Desc);
}

impl Core {
    /// Диагностика дольше `diagnostics_overdue_days` суток (для списка и сводки).
    pub(super) fn overdue_diagnostics_cond(&self) -> SimpleExpr {
        let days = i64::from(self.settings().diagnostics_overdue_days);
        let cutoff = self.now() - Duration::days(days);
        st(status::Column::Kind)
            .eq(StatusKind::Diagnostics.as_str())
            .and(o(order::Column::ReceivedAt).lt(cutoff))
    }

    /// «Давно готов»: вид `ready`, последняя смена статуса (или приём) старше `ready_stale_days`.
    pub(super) fn stale_ready_cond(&self) -> SimpleExpr {
        let days = i64::from(self.settings().ready_stale_days);
        let cutoff = self.now() - Duration::days(days);
        st(status::Column::Kind).eq(StatusKind::Ready.as_str()).and(
            Func::coalesce([
                SimpleExpr::from(o(order::Column::StatusChangedAt)),
                SimpleExpr::from(o(order::Column::ReceivedAt)),
            ])
            .lt(cutoff),
        )
    }

    async fn select_items(&self, mut q: SelectStatement) -> Result<Vec<OrderListItem>, CoreError> {
        let backend = self.db.get_database_backend();
        q.expr_as(o(order::Column::Id), "id")
            .expr_as(o(order::Column::ReceivedAt), "received_at")
            .expr_as(o(order::Column::IssuedAt), "issued_at")
            .expr_as(o(order::Column::ClientId), "client_id")
            .expr_as(cl(client::Column::FullName), "client_name")
            .expr_as(o(order::Column::PartnerOrderNumber), "partner_order_number")
            .expr_as(cl(client::Column::Phone), "client_phone")
            .expr_as(cl(client::Column::Blacklisted), "client_blacklisted")
            .expr_as(o(order::Column::ServicePointId), "service_point_id")
            .expr_as(o(order::Column::StatusId), "status_id")
            .expr_as(o(order::Column::DeviceType), "device_type")
            .expr_as(o(order::Column::Brand), "brand")
            .expr_as(o(order::Column::Model), "model")
            .expr_as(o(order::Column::Serial), "serial")
            .expr_as(o(order::Column::Malfunction), "malfunction")
            .expr_as(o(order::Column::Master), "master")
            .expr_as(o(order::Column::MasterUserId), "master_user_id")
            .expr_as(o(order::Column::EstimateFrom), "estimate_from")
            .expr_as(o(order::Column::EstimateTo), "estimate_to")
            .expr_as(o(order::Column::FinalPrice), "final_price")
            .expr_as(o(order::Column::Discount), "discount")
            .expr_as(o(order::Column::SettlementKind), "settlement_kind")
            .expr_as(o(order::Column::SettlementWaiver), "settlement_waiver")
            .expr_as(o(order::Column::SettlementBuyout), "settlement_buyout")
            .expr_as(o(order::Column::SettlementDebt), "settlement_debt")
            .expr_as(o(order::Column::SettlementPaid), "settlement_paid")
            .expr_as(o(order::Column::SettlementReason), "settlement_reason")
            .expr_as(
                o(order::Column::SettlementDecisionId),
                "settlement_decision_id",
            )
            .expr_as(o(order::Column::SettlementHistory), "settlement_history")
            .expr_as(o(order::Column::UrgencyFee), "urgency_fee")
            .expr_as(o(order::Column::NeedCall), "need_call")
            .expr_as(o(order::Column::NeedParts), "need_parts")
            .expr_as(o(order::Column::Barcode), "barcode")
            .expr_as(o(order::Column::DeletedAt), "deleted_at")
            .expr_as(o(order::Column::Version), "version");
        let stmt = StatementBuilder::build(&q, &backend);
        let rows = Row::find_by_statement(stmt).all(&self.db).await?;
        let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
        let mut payments = payment_sums_by_order(&self.db, &ids).await?;
        let mut stamps = handoffs_by_order(&self.db, &ids).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let sums = payments.remove(&row.id).unwrap_or_default();
                let pair = stamps.remove(&row.id).unwrap_or_default();
                OrderListItem::from_row(row, sums, pair)
            })
            .collect())
    }

    /// Условия списка заказов; общие для списка и выгрузки. `include_deleted` требует
    /// `orders_delete`.
    pub(crate) fn order_list_condition(
        &self,
        actor: &Actor,
        filter: &OrderFilter,
    ) -> Result<Condition, CoreError> {
        if filter.include_deleted {
            actor.require(Permission::OrdersDelete)?;
        }
        let mut cond = Condition::all();
        if !filter.include_deleted {
            cond = cond.add(o(order::Column::DeletedAt).is_null());
        }
        for token in search_tokens(&order_query(&filter.query)) {
            let p = like_contains(&token);
            let partner = partner_number_key(&token);
            cond = cond.add(
                Condition::any()
                    .add(contains(o(order::Column::SearchText), &p))
                    .add(contains(cl(client::Column::SearchText), &p))
                    .add_option((!partner.is_empty()).then(|| {
                        contains(
                            o(order::Column::PartnerOrderNumberKey),
                            &like_contains(&partner),
                        )
                    })),
            );
        }
        if !filter.status_ids.is_empty() {
            cond = cond.add(o(order::Column::StatusId).is_in(filter.status_ids.iter().copied()));
        }
        if let Some(id) = filter.service_point_id {
            cond = cond.add(o(order::Column::ServicePointId).eq(id));
        }
        if let Some(id) = filter.client_id {
            cond = cond.add(o(order::Column::ClientId).eq(id));
        }
        if let Some(id) = filter.master_user_id {
            cond = cond.add(o(order::Column::MasterUserId).eq(id));
        }
        if let Some(person) = filter.receiver {
            cond = cond.add(latest_matches(person, false));
        }
        if let Some(person) = filter.issuer {
            cond = cond.add(latest_matches(person, true));
        }
        if let Some(selection) = &filter.handoff {
            cond = cond.add(selection.order_condition(actor)?);
        }
        if let Some(v) = filter.need_call {
            cond = cond.add(o(order::Column::NeedCall).eq(v));
        }
        if let Some(v) = filter.need_parts {
            cond = cond.add(o(order::Column::NeedParts).eq(v));
        }
        let issued = StatusKind::Issued.as_str();
        match filter.issued {
            IssuedFilter::Any => {}
            IssuedFilter::InService => cond = cond.add(st(status::Column::Kind).ne(issued)),
            IssuedFilter::Issued => cond = cond.add(st(status::Column::Kind).eq(issued)),
        }
        if filter.overdue_diagnostics {
            cond = cond.add(self.overdue_diagnostics_cond());
        }
        if filter.stale_ready {
            cond = cond.add(self.stale_ready_cond());
        }
        for (value, column) in [
            (&filter.device_type, order::Column::DeviceTypeKey),
            (&filter.brand, order::Column::BrandKey),
            (&filter.master, order::Column::MasterKey),
        ] {
            if let Some(v) = value {
                cond = cond.add(o(column).eq(normalize_search(v)));
            }
        }
        if let Some(t) = filter.received_from {
            cond = cond.add(o(order::Column::ReceivedAt).gte(t));
        }
        if let Some(t) = filter.received_to {
            cond = cond.add(o(order::Column::ReceivedAt).lte(t));
        }
        if let Some(t) = filter.issued_from {
            cond = cond.add(o(order::Column::IssuedAt).gte(t));
        }
        if let Some(t) = filter.issued_to {
            cond = cond.add(o(order::Column::IssuedAt).lte(t));
        }

        Ok(cond)
    }

    /// Список заказов. Права не нужны, но `include_deleted` требует `orders_delete`.
    pub async fn list_orders(
        &self,
        actor: &Actor,
        filter: &OrderFilter,
        sort: OrderSort,
        limit: u64,
        offset: u64,
    ) -> Result<Page<OrderListItem>, CoreError> {
        let cond = self.order_list_condition(actor, filter)?;
        validate_page(limit, offset)?;
        let backend = self.db.get_database_backend();

        let mut count = base(cond.clone());
        count.expr(Func::count(Expr::col(Asterisk)));
        let row = self
            .db
            .query_one_raw(StatementBuilder::build(&count, &backend))
            .await?
            .ok_or_else(|| CoreError::Internal("пустой результат COUNT(*)".to_owned()))?;
        let total = u64::try_from(row.try_get_by_index::<i64>(0)?).unwrap_or(0);

        let mut q = base(cond);
        order_rows(&mut q, backend, sort, &filter.query);
        q.limit(limit).offset(offset);
        Ok(Page {
            items: self.select_items(q).await?,
            total,
        })
    }

    /// Строки списка для выгрузки: те же условия и порядок, без страниц; не больше `max` строк.
    pub(crate) async fn list_orders_capped(
        &self,
        actor: &Actor,
        filter: &OrderFilter,
        sort: OrderSort,
        max: u64,
    ) -> Result<Vec<OrderListItem>, CoreError> {
        let cond = self.order_list_condition(actor, filter)?;
        let mut q = base(cond);
        order_rows(&mut q, self.db.get_database_backend(), sort, &filter.query);
        q.limit(max);
        self.select_items(q).await
    }

    /// Поиск по штрихкоду сканера среди неудалённых заказов; старые коды могли совпасть.
    pub async fn find_orders_by_barcode(
        &self,
        _actor: &Actor,
        scanned: &str,
    ) -> Result<Vec<OrderListItem>, CoreError> {
        let code = normalize_scanned(scanned);
        if code.is_empty() {
            return Ok(Vec::new());
        }
        let cond = Condition::all()
            .add(o(order::Column::DeletedAt).is_null())
            .add(o(order::Column::Barcode).eq(code));
        let mut q = base(cond);
        q.order_by_expr(o(order::Column::ReceivedAt), Order::Desc)
            .order_by_expr(o(order::Column::Id), Order::Desc);
        self.select_items(q).await
    }

    /// Номер, который получит следующий созданный заказ.
    pub async fn next_order_number(&self, actor: &Actor) -> Result<i64, CoreError> {
        actor.require(Permission::SettingsManage)?;
        Ok(next_id(&self.db, IdTable::Orders).await?)
    }

    /// Следующий созданный заказ получит номер `next` (выше всех существующих).
    pub async fn set_next_order_number(&self, actor: &Actor, next: i64) -> Result<(), CoreError> {
        actor.require(Permission::SettingsManage)?;
        let tx = self.begin_write().await?;
        if next <= max_id(&tx, IdTable::Orders).await? || order_barcode(next).is_none() {
            return Err(CoreError::Validation(vec![FieldError::new(
                "next",
                "out_of_range",
            )]));
        }
        set_next_id(&tx, IdTable::Orders, next).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "orders.next_number_set",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Следующий номер заказа: {next}"),
                details: Some(json!({ "next": next })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
