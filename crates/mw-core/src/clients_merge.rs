//! Похожие клиенты и объединение клиентов.

use std::collections::HashSet;

use mw_db::entity::{attachment, client, client_phone, order};
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use sea_orm::ExprTrait;
use sea_orm::sea_query::{Expr, Order, Query};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clients::{
    ClientFields, ClientListItem, ClientPhone, apply_client_fields, display_name, find_live,
    list_items, load_phones, phone_country_required, validate_client, write_phones,
};
use crate::error::check_version;
use crate::sql::text_sort;
use crate::{Actor, Client, Core, CoreError, NewAuditEntry, write_audit};

const ENTITY: &str = "клиент";

/// Сколько клиентов можно влить в один за раз.
pub const MAX_MERGE_SOURCES: usize = 10;

/// Больше похожих клиентов не показывается: первые по имени.
pub const MAX_SIMILAR_CLIENTS: u64 = 20;

/// Номер записи и её версия, на которую рассчитывает клиент.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VersionedId {
    /// Номер записи.
    pub id: i64,
    /// Версия записи.
    pub version: i64,
}

/// Объединение клиентов: все источники вливаются в цель.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MergeClients {
    /// Клиент, который остаётся.
    pub target_id: i64,
    /// Версия клиента, который остаётся.
    pub target_version: i64,
    /// Клиенты, которые вливаются и удаляются: от 1 до 10, без повторов и без цели.
    pub sources: Vec<VersionedId>,
    /// ФИО итогового клиента.
    pub full_name: String,
    /// Адрес итогового клиента.
    pub address: String,
    /// Заметка итогового клиента.
    pub note: String,
    /// Откуда клиент узнал о сервисе.
    pub source: String,
    /// Итоговый клиент в чёрном списке.
    pub blacklisted: bool,
    /// Номера, которые не попадут в итогового клиента (по ключу номера: `8…` и `+7…` — один номер).
    /// Международный ключ начинается с «+», местный от десяти цифр — с «=».
    /// Лишний, неизвестный ключ пропускается. Нужен, когда вместе больше десяти телефонов.
    #[serde(default)]
    pub drop_phones: Vec<String>,
}

impl Core {
    /// Старая ссылка: только при объединении и только тому, кому доступен справочник.
    pub async fn merged_client(&self, actor: &Actor, id: i64) -> Result<Client, CoreError> {
        crate::clients::client_access(actor)?;
        let missing = || CoreError::NotFound { entity: ENTITY, id };
        let mut seen = HashSet::new();
        let mut current = id;
        while seen.insert(current) {
            let model = client::Entity::find_by_id(current)
                .one(&self.db)
                .await?
                .ok_or_else(missing)?;
            if model.deleted_at.is_none() {
                return if current == id {
                    Err(missing())
                } else {
                    self.get_client(actor, current).await
                };
            }
            current = model.merged_into_id.ok_or_else(missing)?;
        }
        Err(missing())
    }

    /// Клиенты, похожие на этого: то же непустое имя (без учёта регистра и ё) или общий телефон;
    /// не больше [`MAX_SIMILAR_CLIENTS`], по имени.
    pub async fn similar_clients(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<Vec<ClientListItem>, CoreError> {
        crate::clients::client_access(actor)?;
        let subject = find_live(&self.db, id)
            .await?
            .ok_or(CoreError::NotFound { entity: ENTITY, id })?;
        let own_keys: Vec<String> = load_phones(&self.db, &[id])
            .await?
            .remove(&id)
            .unwrap_or_default()
            .iter()
            .map(ClientPhone::key)
            .filter(|k| k.len() >= 6)
            .collect();
        let mut cond = Condition::any();
        if !subject.name_key.is_empty() {
            cond = cond.add(client::Column::NameKey.eq(subject.name_key.clone()));
        }
        if !own_keys.is_empty() {
            let shared = Query::select()
                .column(client_phone::Column::ClientId)
                .from(client_phone::Entity)
                .and_where(Expr::col(client_phone::Column::PhoneKey).is_in(own_keys))
                .to_owned();
            cond = cond.add(client::Column::Id.in_subquery(shared));
        }
        if cond.is_empty() {
            return Ok(Vec::new());
        }
        let models = client::Entity::find()
            .filter(client::Column::DeletedAt.is_null())
            .filter(client::Column::Id.ne(id))
            .filter(cond)
            .order_by(
                text_sort(
                    self.db.get_database_backend(),
                    client::Column::NameKey.into_expr(),
                ),
                Order::Asc,
            )
            .order_by_asc(client::Column::Id)
            .limit(MAX_SIMILAR_CLIENTS)
            .all(&self.db)
            .await?;
        list_items(&self.db, models).await
    }

    /// Вливает клиентов-источников в цель одной транзакцией (право `clients_merge`).
    pub async fn merge_clients(&self, actor: &Actor, m: MergeClients) -> Result<Client, CoreError> {
        actor.require(Permission::ClientsMerge)?;
        let source_ids: Vec<i64> = m.sources.iter().map(|s| s.id).collect();
        let distinct: HashSet<i64> = source_ids.iter().copied().collect();
        if m.sources.is_empty()
            || m.sources.len() > MAX_MERGE_SOURCES
            || distinct.len() != source_ids.len()
            || distinct.contains(&m.target_id)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "sources", "invalid",
            )]));
        }

        let tx = self.begin_write().await?;
        let target = find_live(&tx, m.target_id)
            .await?
            .ok_or(CoreError::NotFound {
                entity: ENTITY,
                id: m.target_id,
            })?;
        check_version(ENTITY, target.id, target.version, m.target_version)?;
        let mut all_ids = vec![target.id];
        all_ids.extend(&source_ids);
        let mut phone_map = load_phones(&tx, &all_ids).await?;

        let mut snapshots: Vec<Client> = Vec::new();
        for s in &m.sources {
            let model = find_live(&tx, s.id).await?.ok_or(CoreError::NotFound {
                entity: ENTITY,
                id: s.id,
            })?;
            check_version(ENTITY, s.id, model.version, s.version)?;
            let phones = phone_map.remove(&s.id).unwrap_or_default();
            snapshots.push(Client::from_parts(model, phones));
        }

        // Телефоны цели, затем источников по порядку; номера с одинаковым ключом не повторяются.
        let target_phones = phone_map.remove(&target.id).unwrap_or_default();
        let rows = target_phones
            .iter()
            .chain(snapshots.iter().flat_map(|c| c.phones.iter()));
        let mut dropped = HashSet::new();
        for raw in &m.drop_phones {
            let input = raw.trim();
            // До поддержки стран форма передавала последние десять цифр даже у иностранного
            // номера. Удалять по такому ключу можно только однозначное совпадение.
            if input.len() == 10 && input.bytes().all(|n| n.is_ascii_digit()) {
                let mut candidates = rows
                    .clone()
                    .filter(|p| p.phone.ends_with(input))
                    .map(ClientPhone::key);
                if let Some(key) = candidates.next() {
                    if candidates.any(|other| other != key) {
                        return Err(phone_country_required());
                    }
                    dropped.insert(key);
                }
            } else {
                let mode = match input.as_bytes().first() {
                    Some(b'+') => Some("intl"),
                    Some(b'=') => Some("none"),
                    _ => None,
                };
                dropped.insert(mw_domain::phone::key(input, mode));
            }
        }
        let mut seen = HashSet::new();
        let mut merged_phones: Vec<ClientPhone> = Vec::new();
        for p in rows {
            let key = p.key();
            if !dropped.contains(&key) && seen.insert(key) {
                merged_phones.push(p.clone());
            }
        }
        let full_name = m.full_name.trim().to_owned();
        let phones = validate_client(&full_name, &merged_phones).map_err(CoreError::Validation)?;

        let now = self.now();
        apply_client_fields(
            &tx,
            target.id,
            m.target_version,
            now,
            ClientFields {
                discount: mw_domain::money::Money::from_kopecks(target.discount),
                discount_bps: target.discount_bps,
                full_name: &full_name,
                phones: &phones,
                address: m.address.trim(),
                note: m.note.trim(),
                source: m.source.trim(),
                blacklisted: m.blacklisted,
            },
        )
        .await?;
        write_phones(&tx, target.id, &phones).await?;

        crate::orders::touch_clients(&tx, &source_ids).await?;
        let moved = order::Entity::update_many()
            .col_expr(order::Column::ClientId, Expr::value(target.id))
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .filter(order::Column::ClientId.is_in(source_ids.clone()))
            .exec(&tx)
            .await?
            .rows_affected;

        // Путь к оригиналу неизменен, даже если у клиентов есть одноимённые файлы.
        let moved_files = attachment::Entity::update_many()
            .col_expr(attachment::Column::ClientId, Expr::value(target.id))
            .filter(attachment::Column::ClientId.is_in(source_ids.iter().copied()))
            .exec(&tx)
            .await?
            .rows_affected;

        // Источники скрываются (мягкое удаление), номера освобождаются; снимок остаётся в журнале.
        client_phone::Entity::delete_many()
            .filter(client_phone::Column::ClientId.is_in(source_ids.clone()))
            .exec(&tx)
            .await?;
        client::Entity::update_many()
            .col_expr(client::Column::DeletedAt, Expr::value(now))
            .col_expr(client::Column::MergedIntoId, Expr::value(target.id))
            .col_expr(client::Column::NameKey, Expr::value(""))
            .col_expr(client::Column::Phone, Expr::value(""))
            .col_expr(client::Column::PhoneKey, Expr::value(""))
            .col_expr(
                client::Column::Version,
                Expr::col(client::Column::Version).add(1),
            )
            .filter(client::Column::Id.is_in(source_ids))
            .exec(&tx)
            .await?;

        let names: Vec<String> = snapshots
            .iter()
            .map(|c| format!("«{}»", display_name(&c.full_name, &c.phones)))
            .collect();
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "client.merged",
                order_id: None,
                client_id: Some(target.id),
                stock_item_id: None,
                summary: format!("Объединены клиенты: {}", names.join(", ")),
                details: Some(json!({ "sources": snapshots, "moved_orders": moved, "moved_files": moved_files })),
            },
        )
        .await?;
        let updated = find_live(&tx, target.id)
            .await?
            .ok_or(CoreError::NotFound {
                entity: ENTITY,
                id: target.id,
            })?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(Client::from_parts(updated, phones).visible_to(actor))
    }
}
