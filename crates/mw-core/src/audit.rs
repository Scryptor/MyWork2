use chrono::{NaiveDateTime, SubsecRound};
use mw_db::entity::{audit_log, stock_item};
use mw_domain::permission::Permission;
use sea_orm::ExprTrait;
use sea_orm::sea_query::{Condition, Expr, LikeExpr, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, NotSet, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use serde::{Deserialize, Serialize};

use crate::page::validate_page;
use crate::{Actor, Core, CoreError, Page};

pub(crate) const STOCK_OFFER_LINKED: &str = "stock.offer_linked";
pub(crate) const STOCK_OFFER_UNLINKED: &str = "stock.offer_unlinked";

/// Запись журнала для чтения. `details` — разобранный JSON; `null`, если его нет или он повреждён.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct AuditEntry {
    /// Номер записи.
    pub id: i64,
    /// Когда произошло (местное время предприятия).
    pub at: NaiveDateTime,
    /// Номер пользователя; пусто для системных действий.
    #[schema(required = true)]
    pub user_id: Option<i64>,
    /// Имя пользователя на момент действия.
    pub user_name: String,
    /// Код действия.
    pub action: String,
    /// Номер заказа, к которому относится запись.
    #[schema(required = true)]
    pub order_id: Option<i64>,
    /// Номер клиента, к которому относится запись.
    #[schema(required = true)]
    pub client_id: Option<i64>,
    /// Номер позиции склада, к которой относится запись.
    #[schema(required = true)]
    pub stock_item_id: Option<i64>,
    /// Краткое описание.
    pub summary: String,
    /// Подробности в JSON; пусто, если их нет.
    #[schema(required = true)]
    pub details: Option<serde_json::Value>,
}

/// Условия отбора журнала. `from` и `to` включительны; `action_prefix` — буквальное начало кода.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AuditFilter {
    pub order_id: Option<i64>,
    pub client_id: Option<i64>,
    pub stock_item_id: Option<i64>,
    pub user_id: Option<i64>,
    pub action_prefix: Option<String>,
    pub from: Option<NaiveDateTime>,
    pub to: Option<NaiveDateTime>,
}

impl From<audit_log::Model> for AuditEntry {
    fn from(m: audit_log::Model) -> Self {
        let details = m
            .details
            .and_then(|text| match serde_json::from_str(&text) {
                Ok(v) => Some(v),
                Err(_) => {
                    tracing::warn!(audit_id = m.id, "повреждённый JSON в деталях журнала");
                    None
                }
            });
        AuditEntry {
            id: m.id,
            at: m.at,
            user_id: m.user_id,
            user_name: m.user_name,
            action: m.action,
            order_id: m.order_id,
            client_id: m.client_id,
            stock_item_id: m.stock_item_id,
            summary: m.summary,
            details,
        }
    }
}

impl AuditEntry {
    /// История клиента и заказа доступна без прав на склад. Адрес хранения
    /// дополняет запись только у тех, кто видит склад или полный журнал.
    pub(crate) fn for_reader(row: audit_log::Model, actor: &Actor) -> Self {
        let mut entry = Self::from(row);
        if !actor.permissions().contains(Permission::AuditView)
            && crate::clients::client_access(actor).is_err()
        {
            match entry.action.as_str() {
                "client.updated" => {
                    if let Some(fields) = entry
                        .details
                        .as_mut()
                        .and_then(serde_json::Value::as_object_mut)
                    {
                        for key in ["address", "source", "note"] {
                            fields.remove(key);
                        }
                    }
                }
                "client.merged" => entry.details = None,
                _ => {}
            }
        }
        if matches!(
            entry.action.as_str(),
            "cash.recorded" | "cash.legacy_reviewed"
        ) && !actor.permissions().contains(Permission::CashView)
        {
            entry.summary = "Операция кассы".to_owned();
            entry.details = None;
        }
        if matches!(
            entry.action.as_str(),
            "order.part_added" | "order.part_returned"
        ) && let Some(details) = entry
            .details
            .as_mut()
            .and_then(serde_json::Value::as_object_mut)
        {
            let location = details.remove("stock_location");
            if actor.permissions().contains(Permission::StockView)
                || actor.permissions().contains(Permission::AuditView)
            {
                if let Some(serde_json::Value::String(text)) = location {
                    entry.summary.push_str(&text);
                }
            } else {
                details.remove("service_point_id");
                // В прежних версиях коды ячеек входили в саму сводку.
                if details.remove("places_reduced").is_some()
                    && location.is_none()
                    && let Some((brief, _)) = entry.summary.rsplit_once(" (из ячеек: ")
                {
                    entry.summary.truncate(brief.len());
                }
            }
        }
        entry
    }
}

impl Core {
    /// Журнал: новые сверху. С `order_id` или `client_id` доступен любому (история в карточке),
    /// с `stock_item_id` — с правом `stock_view` (история позиции склада), иначе нужно право
    /// `audit_view`.
    pub async fn list_audit(
        &self,
        actor: &Actor,
        filter: &AuditFilter,
        limit: u64,
        offset: u64,
    ) -> Result<Page<AuditEntry>, CoreError> {
        if filter.order_id.is_none() && filter.client_id.is_none() {
            if filter.stock_item_id.is_some() {
                actor.require_any(&[Permission::StockView, Permission::AuditView])?;
            } else {
                actor.require(Permission::AuditView)?;
            }
        }
        validate_page(limit, offset)?;
        let mut select = audit_log::Entity::find();
        // Причину переноса отчёта видят те же сотрудники, что и саму диагностику.
        if !actor.permissions().contains(Permission::OrdersEdit) {
            select =
                select.filter(Expr::col(audit_log::Column::Action).not_like("order.diagnostic%"));
        }
        if let Some(id) = filter.order_id {
            select = select.filter(audit_log::Column::OrderId.eq(id));
        }
        if let Some(id) = filter.client_id {
            select = select.filter(audit_log::Column::ClientId.eq(id));
            // История заказов открыта всем вошедшим. Имена и подписи общих файлов
            // доступны только тем, кто видит клиентов или полный журнал.
            if !actor.permissions().contains(Permission::ClientsView)
                && !actor.permissions().contains(Permission::AuditView)
            {
                select =
                    select.filter(Expr::col(audit_log::Column::Action).not_like("attachment.%"));
            }
        }
        if let Some(id) = filter.stock_item_id {
            select = select.filter(audit_log::Column::StockItemId.eq(id));
        }
        if !actor.permissions().contains(Permission::StockDelete) {
            // История удаления остаётся доступной. По событиям связи нельзя
            // сопоставить предложение с удалённой позицией даже через счётчик.
            let mut live = Query::select();
            live.expr(Expr::val(1))
                .from(stock_item::Entity)
                .and_where(
                    Expr::col(stock_item::Column::Id)
                        .equals((audit_log::Entity, audit_log::Column::StockItemId)),
                )
                .and_where(stock_item::Column::DeletedAt.is_null());
            select = select.filter(
                Condition::any()
                    .add(
                        audit_log::Column::Action
                            .is_not_in([STOCK_OFFER_LINKED, STOCK_OFFER_UNLINKED]),
                    )
                    .add(Expr::exists(live)),
            );
        }
        if let Some(id) = filter.user_id {
            select = select.filter(audit_log::Column::UserId.eq(id));
        }
        if let Some(prefix) = filter.action_prefix.as_deref().filter(|p| !p.is_empty()) {
            select = select.filter(
                Expr::col(audit_log::Column::Action)
                    .like(LikeExpr::new(mw_domain::search::like_prefix(prefix)).escape('\\')),
            );
        }
        if let Some(from) = filter.from {
            select = select.filter(audit_log::Column::At.gte(from.trunc_subsecs(0)));
        }
        if let Some(to) = filter.to {
            select = select.filter(audit_log::Column::At.lte(to.trunc_subsecs(0)));
        }
        let total = select.clone().count(&self.db).await?;
        let items = select
            .order_by_desc(audit_log::Column::At)
            .order_by_desc(audit_log::Column::Id)
            .limit(limit)
            .offset(offset)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| AuditEntry::for_reader(row, actor))
            .collect();
        Ok(Page { items, total })
    }
}

/// Запись журнала действий. `summary` — по-русски, без паролей и других секретов.
pub(crate) struct NewAuditEntry {
    pub action: &'static str,
    pub order_id: Option<i64>,
    pub client_id: Option<i64>,
    pub stock_item_id: Option<i64>,
    pub summary: String,
    pub details: Option<serde_json::Value>,
}

/// Откуда пришла правка записи, если не из неё самой: приписка к сводке записи журнала, чтобы в
/// истории было видно, что заказ, клиента или позицию склада изменил не человек в карточке. В
/// `details` пометки нет: там лежит карта полей правки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditVia {
    /// Переименование или объединение значения справочника.
    Dictionary,
}

impl EditVia {
    /// Приписка к сводке записи журнала.
    pub(crate) fn suffix_ru(self) -> &'static str {
        match self {
            Self::Dictionary => " (из справочника)",
        }
    }
}

/// Пишет в журнал через переданное соединение; вызывается внутри транзакции изменения.
pub(crate) async fn write_audit(
    conn: &impl ConnectionTrait,
    at: NaiveDateTime,
    actor: &Actor,
    e: NewAuditEntry,
) -> Result<(), CoreError> {
    write_audit_id(conn, at, actor, e).await.map(|_| ())
}

/// Номер из самой вставки связывает действие с журналом в той же транзакции.
pub(crate) async fn write_audit_id(
    conn: &impl ConnectionTrait,
    at: NaiveDateTime,
    actor: &Actor,
    e: NewAuditEntry,
) -> Result<i64, CoreError> {
    let inserted = audit_log::Entity::insert(audit_row(at, actor, e))
        .exec(conn)
        .await?;
    Ok(inserted.last_insert_id)
}

/// Пакет записей одного действия в той же транзакции. Как и в одиночной
/// записи, у каждой карточки остаётся своя строка в журнале.
pub(crate) async fn write_audit_batch(
    conn: &impl ConnectionTrait,
    at: NaiveDateTime,
    actor: &Actor,
    entries: impl IntoIterator<Item = NewAuditEntry>,
) -> Result<(), CoreError> {
    let rows = entries.into_iter().map(|e| audit_row(at, actor, e));
    audit_log::Entity::insert_many(rows)
        .exec_without_returning(conn)
        .await?;
    Ok(())
}

fn audit_row(at: NaiveDateTime, actor: &Actor, e: NewAuditEntry) -> audit_log::ActiveModel {
    audit_log::ActiveModel {
        id: NotSet,
        at: Set(at),
        user_id: Set(actor.user_id),
        user_name: Set(actor.name.clone()),
        action: Set(e.action.to_owned()),
        order_id: Set(e.order_id),
        client_id: Set(e.client_id),
        summary: Set(e.summary),
        details: Set(e.details.map(|d| d.to_string())),
        stock_item_id: Set(e.stock_item_id),
    }
}
