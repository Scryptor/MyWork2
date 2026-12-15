//! История заказа: записи журнала без права на просмотр всего журнала.

use std::collections::HashSet;

use chrono::NaiveDateTime;
use mw_db::entity::{audit_log, order, status};
use mw_domain::status::StatusKind;
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde::{Deserialize, Serialize};

use crate::page::validate_page;
use crate::{Actor, AuditEntry, Core, CoreError, Page, PageRequest};

/// Обращение по гарантии из истории заказа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderWarrantyCase {
    /// Отдельный заказ обращения. У записей прежней программы такого номера нет.
    #[serde(default)]
    #[schema(required = true)]
    pub order_id: Option<i64>,
    #[serde(default)]
    #[schema(required = true)]
    pub warranty_state: Option<mw_domain::warranty::WarrantyState>,
    /// Номер записи журнала.
    pub id: i64,
    /// Когда обратился клиент (местное время предприятия).
    pub at: NaiveDateTime,
    /// Жалоба клиента при приёме по гарантии.
    pub complaint: String,
    /// Последнее обращение до следующей выдачи заказа.
    pub active: bool,
}

impl From<AuditEntry> for OrderWarrantyCase {
    fn from(entry: AuditEntry) -> Self {
        let details = entry.details.unwrap_or_default();
        Self {
            order_id: None,
            warranty_state: None,
            id: entry.id,
            at: details["at"]
                .as_str()
                .and_then(|at| at.parse().ok())
                .unwrap_or(entry.at),
            complaint: details["complaint"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or(entry.summary),
            active: false,
        }
    }
}

/// Прежний приём в той же карточке продолжается только до первой неотменённой выдачи.
/// Проверку используют карточка и переходы по статусам, в том числе из старого клиента.
pub(super) async fn active_legacy(
    db: &impl sea_orm::ConnectionTrait,
    order: &order::Model,
    latest_id: i64,
) -> Result<bool, CoreError> {
    let issued = status::Entity::find()
        .select_only()
        .column(status::Column::Id)
        .filter(status::Column::Kind.eq(StatusKind::Issued.as_str()))
        .into_tuple::<i64>()
        .all(db)
        .await?;
    if issued.contains(&order.status_id) {
        return Ok(false);
    }
    // Идём от новых записей к старым, чтобы встретить отмену до самой выдачи.
    // Обычный возврат в работу после выдачи не открывает старую жалобу.
    let moves = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(order.id))
        .filter(audit_log::Column::Action.eq("order.status_changed"))
        .filter(audit_log::Column::Id.gt(latest_id))
        .order_by_desc(audit_log::Column::Id)
        .all(db)
        .await?;
    let mut cancelled = HashSet::new();
    Ok(!moves.into_iter().map(AuditEntry::from).any(|entry| {
        entry.details.is_some_and(|details| {
            // При выкупе устройство осталось у нас. После отмены жалоба всё ещё активна.
            if details["settlement"]["kind"] == "buyout" {
                return false;
            }
            if let Some(issue_id) = details["undo_issue_audit_id"].as_i64() {
                cancelled.insert(issue_id);
                return false;
            }
            if cancelled.remove(&entry.id) {
                return false;
            }
            // До появления отметки выдачи в журнале сохранялся только номер статуса.
            details["to_issued"].as_bool().unwrap_or_else(|| {
                details["to"]
                    .as_i64()
                    .is_some_and(|to| issued.contains(&to))
            })
        })
    }))
}

impl Core {
    /// Гарантийные обращения по порядку приёма, новые сверху. Дату обращения можно
    /// указать задним числом, а дата выдачи у заказа остаётся от первой выдачи.
    pub async fn order_warranty_cases(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<Vec<OrderWarrantyCase>, CoreError> {
        let mut cases: Vec<_> = audit_log::Entity::find()
            .filter(audit_log::Column::OrderId.eq(id))
            .filter(audit_log::Column::Action.eq("order.warranty_case"))
            .order_by_desc(audit_log::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(AuditEntry::from)
            .map(OrderWarrantyCase::from)
            .collect();
        let order = self.get_order_model(actor, id).await?;
        let mut linked = Vec::new();
        if order.deleted_at.is_none() {
            use mw_db::entity::order_device;
            let links = order_device::Entity::find()
                .filter(order_device::Column::RelatedOrderId.eq(id))
                .filter(order_device::Column::WarrantyState.ne(""))
                .all(&self.db)
                .await?;
            if !links.is_empty() {
                let states = links
                    .into_iter()
                    .map(|r| (r.order_id, r.warranty_state))
                    .collect::<std::collections::HashMap<_, _>>();
                for child in order::Entity::find()
                    .filter(order::Column::Id.is_in(states.keys().copied()))
                    .filter(order::Column::DeletedAt.is_null())
                    .filter(order::Column::ClientId.eq(order.client_id))
                    .order_by_desc(order::Column::Id)
                    .all(&self.db)
                    .await?
                {
                    linked.push(OrderWarrantyCase {
                        id: child.id,
                        order_id: Some(child.id),
                        at: child.received_at,
                        complaint: child.malfunction,
                        active: false,
                        warranty_state: states.get(&child.id).and_then(|s| s.parse().ok()),
                    });
                }
            }
        }
        let Some(latest) = cases.first_mut() else {
            return Ok(linked);
        };
        latest.active = active_legacy(&self.db, &order, latest.id).await?;
        linked.append(&mut cases);
        Ok(linked)
    }

    /// Записи журнала заказа, новые сверху. Права `audit_view` не нужно (достаточно войти);
    /// нет заказа — «не найден».
    pub async fn order_history(
        &self,
        actor: &Actor,
        id: i64,
        page: PageRequest,
    ) -> Result<Page<AuditEntry>, CoreError> {
        self.order_history_before(actor, id, page, None).await
    }

    /// То же, но только записи после курсора `(время, номер)` в порядке показа (время и номер по
    /// убыванию): листание по курсору не повторяет страницу, когда сверху успели прибавиться новые
    /// записи, и не сбивается, если время записи меньше, чем у более старой по номеру (перевод
    /// часов). `total` — всех записей заказа.
    pub async fn order_history_before(
        &self,
        actor: &Actor,
        id: i64,
        page: PageRequest,
        before: Option<(NaiveDateTime, i64)>,
    ) -> Result<Page<AuditEntry>, CoreError> {
        validate_page(page.limit, page.offset)?;
        // Удалённый заказ, как и в `get_order`, отдаётся: в истории видно, кто его удалил.
        if order::Entity::find_by_id(id).one(&self.db).await?.is_none() {
            return Err(CoreError::NotFound {
                entity: "заказ",
                id,
            });
        }
        let select = audit_log::Entity::find().filter(audit_log::Column::OrderId.eq(id));
        let total = select.clone().count(&self.db).await?;
        let select = match before {
            Some((at, b)) => select.filter(
                Condition::any().add(audit_log::Column::At.lt(at)).add(
                    Condition::all()
                        .add(audit_log::Column::At.eq(at))
                        .add(audit_log::Column::Id.lt(b)),
                ),
            ),
            None => select,
        };
        let items = select
            .order_by_desc(audit_log::Column::At)
            .order_by_desc(audit_log::Column::Id)
            .limit(page.limit)
            .offset(page.offset)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|row| AuditEntry::for_reader(row, actor))
            .collect();
        Ok(Page { items, total })
    }
}
