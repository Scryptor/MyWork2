//! Список заказов: поиск по тексту заказа и клиента, фильтры, сортировка, штрихкод, нумерация.

mod details;
mod sorting;

use crate::core::read_snapshot;
use crate::master_rates::ReportRates;
use chrono::{Duration, NaiveDate, NaiveDateTime};
pub use details::OrderListDetails;
use details::{Calculation, parts_by_order};
use mw_db::entity::{client, client_phone, order, status};
use mw_db::ids::{IdTable, max_id, next_id, set_next_id};
use mw_domain::barcode::{normalize_scanned, order_barcode};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::search::{like_contains, normalize_search, partner_number_key, search_tokens};
use mw_domain::spelling::has_letter;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{
    Asterisk, Condition, Expr, ExprTrait, Func, LikeExpr, Order, Query, SelectStatement, SimpleExpr,
};
use sea_orm::{ConnectionTrait, DatabaseTransaction, FromQueryResult, StatementBuilder};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::handoffs::{handoffs_by_order, latest_matches};
use super::{PaymentSums, payment_sums_by_order};
use crate::page::validate_page;
use crate::sql::ID_CHUNK;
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
    pub zero_expenses: bool,
    pub without_master: bool,
    pub without_work: bool,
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
    /// Сумма за вычетом скидки и уступки, с наценкой, либо оценка.
    Amount,
    Device,
    Malfunction,
    Receiver,
    Issuer,
    Flags,
    Phone,
    Serial,
    Point,
    Prepayment,
    Paid,
    Remaining,
    Barcode,
    Color,
    DeviceCondition,
    Completeness,
    ClientAddress,
    ClientSource,
    WorkDone,
    InternalComment,
    Warranty,
    Estimate,
    Discount,
    UrgencyFee,
    NeedParts,
    ExtraCosts,
    PartsCost,
    Costs,
    Profit,
    MasterPay,
    PrepaidOn,
    LastPaymentOn,
    PaymentMethod,
    Storage,
    PickupPoint,
    RepairDays,
    StatusDays,
    PartnerOrderNumber,
    ClientPart,
    WarrantyState,
    UpdatedAt,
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
    pub details: OrderListDetails,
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
    /// Регион или режим основного телефона. Не задан у старых номеров.
    #[schema(required = true)]
    pub client_phone_country: Option<String>,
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
    #[serde(default)]
    #[schema(required = true)]
    pub serial_kind: Option<crate::SerialKind>,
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
    client_address: Option<String>,
    client_source: Option<String>,
    color: String,
    device_condition: String,
    completeness: String,
    work_done: String,
    internal_comment: String,
    warranty_text: String,
    client_part: Option<String>,
    client_part_pending: bool,
    updated_at: NaiveDateTime,
    pickup_point_id: Option<i64>,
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
    client_phone_country: Option<String>,
    client_blacklisted: bool,
    service_point_id: Option<i64>,
    status_id: i64,
    device_type: String,
    brand: String,
    model: String,
    serial: String,
    serial_kind: Option<String>,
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
    fn from_row(
        r: Row,
        sums: PaymentSums,
        stamps: super::handoffs::OrderHandoffs,
        details: OrderListDetails,
    ) -> Self {
        Self {
            details,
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
            client_phone_country: r.client_phone_country,
            client_blacklisted: r.client_blacklisted,
            service_point_id: r.service_point_id,
            status_id: r.status_id,
            device_type: r.device_type,
            brand: r.brand,
            model: r.model,
            serial: r.serial,
            serial_kind: super::types::serial_kind(r.serial_kind.as_deref()),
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

    async fn select_items(
        tx: &DatabaseTransaction,
        actor: &Actor,
        mut q: SelectStatement,
        today: NaiveDate,
    ) -> Result<Vec<OrderListItem>, CoreError> {
        use order::Column as C;
        let backend = tx.get_database_backend();
        Calculation::select(&mut q, actor);
        q.columns(
            [
                C::ClientId,
                C::PartnerOrderNumber,
                C::ServicePointId,
                C::StatusId,
                C::DeviceType,
                C::Brand,
                C::Model,
                C::Serial,
                C::SerialKind,
                C::Malfunction,
                C::Master,
                C::EstimateFrom,
                C::EstimateTo,
                C::SettlementReason,
                C::SettlementDecisionId,
                C::NeedCall,
                C::NeedParts,
                C::Barcode,
                C::Version,
                C::Color,
                C::DeviceCondition,
                C::Completeness,
                C::WorkDone,
                C::InternalComment,
                C::WarrantyText,
                C::ClientPart,
                C::ClientPartPending,
                C::UpdatedAt,
                C::PickupPointId,
            ]
            .map(|c| (order::Entity, c)),
        )
        .expr_as(cl(client::Column::FullName), "client_name")
        .expr_as(cl(client::Column::Phone), "client_phone")
        .left_join(
            client_phone::Entity,
            Condition::all()
                .add(
                    Expr::col((client_phone::Entity, client_phone::Column::ClientId))
                        .equals((client::Entity, client::Column::Id)),
                )
                .add(Expr::col((client_phone::Entity, client_phone::Column::Position)).eq(0)),
        )
        .expr_as(
            Expr::col((client_phone::Entity, client_phone::Column::Country)),
            "client_phone_country",
        )
        .expr_as(cl(client::Column::Blacklisted), "client_blacklisted");
        if crate::clients::client_access(actor).is_ok() {
            q.expr_as(cl(client::Column::Address), "client_address")
                .expr_as(cl(client::Column::Source), "client_source");
        } else {
            q.expr_as(Expr::val(Option::<String>::None), "client_address")
                .expr_as(Expr::val(Option::<String>::None), "client_source");
        }
        let rows = tx
            .query_all_raw(StatementBuilder::build(&q, &backend))
            .await?;
        let ids = rows
            .iter()
            .map(|r| r.try_get::<i64>("", "id"))
            .collect::<Result<Vec<_>, _>>()?;
        let mut payments = payment_sums_by_order(tx, &ids).await?;
        let mut stamps = handoffs_by_order(tx, &ids).await?;
        let mut parts = parts_by_order(tx, &ids).await?;
        let rates = if actor.permissions().contains(Permission::ReportsView) && !ids.is_empty() {
            Some(ReportRates::load(tx).await?)
        } else {
            None
        };
        rows.into_iter()
            .map(|raw| {
                let mut row = Row::from_query_result(&raw, "")?;
                let calc = Calculation::from_query_result(&raw, "")?;
                let sums = payments.remove(&row.id).unwrap_or_default();
                let pair = stamps.remove(&row.id).unwrap_or_default();
                let cost = parts.remove(&row.id).unwrap_or_default();
                let details = calc.details(&mut row, &sums, cost, rates.as_ref(), today)?;
                Ok(OrderListItem::from_row(row, sums, pair, details))
            })
            .collect()
    }

    async fn page_items(
        tx: &DatabaseTransaction,
        actor: &Actor,
        cond: Condition,
        query: &str,
        sort: OrderSort,
        page: (u64, u64),
        today: NaiveDate,
    ) -> Result<Vec<OrderListItem>, CoreError> {
        let (limit, offset) = page;
        let mut q = base(cond);
        if sorting::apply(&mut q, tx.get_database_backend(), sort, query) {
            q.limit(limit).offset(offset);
            return Self::select_items(tx, actor, q, today).await;
        }
        // Вычисляемые показатели сортируются по компактным ключам. Длинные поля
        // заказа и данные клиента читаем только для записей итоговой страницы.
        let ids = sorting::sorted_ids(tx, actor, q, sort, query, today).await?;
        let mut items = Vec::new();
        let wanted = ids
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect::<Vec<_>>();
        for chunk in wanted.chunks(ID_CHUNK) {
            let q = base(Condition::all().add(o(order::Column::Id).is_in(chunk.iter().copied())));
            let mut by_id = Self::select_items(tx, actor, q, today)
                .await?
                .into_iter()
                .map(|r| (r.id, r))
                .collect::<std::collections::HashMap<_, _>>();
            items.extend(chunk.iter().filter_map(|id| by_id.remove(id)));
        }
        Ok(items)
    }

    /// Условия списка заказов; общие для списка и выгрузки. `include_deleted` требует
    /// `orders_delete`.
    async fn order_list_condition(
        &self,
        tx: &DatabaseTransaction,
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
        let query = order_query(&filter.query);
        if let Some(ids) = crate::clients::phone_filter(&query) {
            cond = cond.add(o(order::Column::ClientId).in_subquery(ids));
        } else {
            for token in search_tokens(&query) {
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
        if filter.zero_expenses {
            cond = cond.add(o(order::Column::ExtraCosts).eq(0));
        }
        if filter.without_master {
            // Имя без ссылки на пользователя тоже занимает заказ. В старых базах
            // вместо него встречаются числа и прочерки. Как при назначении мастера,
            // отличаем их по наличию букв независимо от локали СУБД.
            let mut keys = Query::select();
            keys.distinct()
                .column(order::Column::MasterKey)
                .from(order::Entity)
                .and_where(o(order::Column::MasterUserId).is_null())
                .and_where(o(order::Column::MasterKey).ne(""));
            let mut placeholders = vec![String::new()];
            for row in tx.query_all(&keys).await? {
                let key: String = row.try_get_by_index(0)?;
                if !has_letter(&key) {
                    placeholders.push(key);
                }
            }
            cond = cond
                .add(o(order::Column::MasterUserId).is_null())
                .add(o(order::Column::MasterKey).is_in(placeholders));
        }
        if filter.without_work {
            cond = cond.add(Expr::cust("trim(orders.work_done)").eq(""));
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
        validate_page(limit, offset)?;
        sorting::authorize(actor, sort.field)?;
        let tx = read_snapshot(&self.db).await?;
        let cond = self.order_list_condition(&tx, actor, filter).await?;
        let backend = self.db.get_database_backend();

        let mut count = base(cond.clone());
        count.expr(Func::count(Expr::col(Asterisk)));
        let row = tx
            .query_one_raw(StatementBuilder::build(&count, &backend))
            .await?
            .ok_or_else(|| CoreError::Internal("пустой результат COUNT(*)".to_owned()))?;
        let total = u64::try_from(row.try_get_by_index::<i64>(0)?).unwrap_or(0);

        let items = Self::page_items(
            &tx,
            actor,
            cond,
            &filter.query,
            sort,
            (limit, offset),
            self.now().date(),
        )
        .await?;
        tx.commit().await?;
        Ok(Page { items, total })
    }

    /// Строки списка для выгрузки: те же условия и порядок, без страниц; не больше `max` строк.
    pub(crate) async fn list_orders_capped(
        &self,
        actor: &Actor,
        filter: &OrderFilter,
        sort: OrderSort,
        max: u64,
    ) -> Result<Vec<OrderListItem>, CoreError> {
        sorting::authorize(actor, sort.field)?;
        let tx = read_snapshot(&self.db).await?;
        let cond = self.order_list_condition(&tx, actor, filter).await?;
        let items = Self::page_items(
            &tx,
            actor,
            cond,
            &filter.query,
            sort,
            (max, 0),
            self.now().date(),
        )
        .await?;
        tx.commit().await?;
        Ok(items)
    }

    /// Поиск по штрихкоду сканера среди неудалённых заказов; старые коды могли совпасть.
    pub async fn find_orders_by_barcode(
        &self,
        actor: &Actor,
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
        let tx = read_snapshot(&self.db).await?;
        let items = Self::select_items(&tx, actor, q, self.now().date()).await?;
        tx.commit().await?;
        Ok(items)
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
