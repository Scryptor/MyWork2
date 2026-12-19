use mw_db::entity::{stock_offer, stock_offer::Column as C};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, Set};
use serde_json::{Map, Value, json};

use super::{
    ENTITY, StockOffer, StockOfferLink, StockOfferPatch, read, set_offer_keys, validate_offer,
};
use crate::audit::{STOCK_OFFER_LINKED, STOCK_OFFER_UNLINKED};
use crate::stock::entry::current_actor;
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

async fn load(tx: &DatabaseTransaction, id: i64) -> Result<stock_offer::Model, CoreError> {
    stock_offer::Entity::find_by_id(id)
        .one(tx)
        .await?
        .ok_or(CoreError::NotFound { entity: ENTITY, id })
}

fn check_version(row: &stock_offer::Model, expected: i64) -> Result<(), CoreError> {
    if row.version != expected {
        return Err(CoreError::Conflict {
            entity: ENTITY,
            id: row.id,
            current_version: row.version,
        });
    }
    Ok(())
}

fn apply(row: &mut stock_offer::Model, patch: StockOfferPatch) -> Map<String, Value> {
    let mut changes = Map::new();
    for (key, field, value) in [
        ("supplier", &mut row.supplier, patch.supplier),
        ("sku", &mut row.sku, patch.sku),
        ("name", &mut row.name, patch.name),
        ("category_path", &mut row.category_path, patch.category_path),
        ("part_type", &mut row.part_type, patch.part_type),
        ("device_type", &mut row.device_type, patch.device_type),
        ("brand", &mut row.brand, patch.brand),
        ("model", &mut row.model, patch.model),
        ("color", &mut row.color, patch.color),
    ] {
        if let Some(value) = value
            && field.as_str() != value.trim()
        {
            changes.insert(key.into(), json!([field, value.trim()]));
            *field = value.trim().to_owned();
        }
    }
    if let Some(price) = patch.price.map(|p| p.map(Money::kopecks))
        && row.price != price
    {
        changes.insert("price".into(), json!([row.price, price]));
        row.price = price;
    }
    if let Some(hidden) = patch.hidden
        && row.hidden != hidden
    {
        changes.insert("hidden".into(), json!([row.hidden, hidden]));
        row.hidden = hidden;
    }
    changes
}

impl StockOfferPatch {
    /// Общая проверка версии, значений и ключей. При обычной правке ключ
    /// можно поменять, при импорте вызывающий код проверяет его неизменность.
    pub(in crate::stock) fn prepare(
        self,
        row: &mut stock_offer::Model,
        version: i64,
    ) -> Result<Map<String, Value>, CoreError> {
        let changes = apply(row, self);
        if !changes.is_empty() {
            check_version(row, version)?;
            validate_offer(row)?;
            set_offer_keys(row);
        }
        Ok(changes)
    }
}

async fn check_identity(
    tx: &DatabaseTransaction,
    row: &stock_offer::Model,
) -> Result<(), CoreError> {
    let duplicate = stock_offer::Entity::find()
        .filter(C::SupplierKey.eq(&row.supplier_key))
        .filter(C::IdentityKind.eq(&row.identity_kind))
        .filter(C::IdentityKey.eq(&row.identity_key))
        .filter(C::Id.ne(row.id))
        .one(tx)
        .await?;
    if let Some(other) = duplicate {
        let (code, section) = if other.hidden {
            ("duplicate_hidden", "в скрытых предложениях")
        } else {
            ("duplicate", "в справочнике")
        };
        return Err(CoreError::Validation(vec![FieldError::with_message(
            if row.sku.is_empty() { "name" } else { "sku" },
            code,
            format!(
                "У этого поставщика уже есть такое предложение. Откройте №{} {section}",
                other.id
            ),
        )]));
    }
    Ok(())
}

fn target_error(code: &'static str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message("target", code, message)])
}

fn require_edit(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::StockView)?;
    actor.require(Permission::StockEdit)
}

impl Core {
    async fn begin_offer_edit(
        &self,
        actor: &Actor,
    ) -> Result<(DatabaseTransaction, Actor), CoreError> {
        require_edit(actor)?;
        let tx = self.begin_write().await?;
        let actor = current_actor(&tx, actor).await?;
        require_edit(&actor)?;
        Ok((tx, actor))
    }

    pub async fn update_stock_offer(
        &self,
        actor: &Actor,
        id: i64,
        version: i64,
        patch: StockOfferPatch,
    ) -> Result<StockOffer, CoreError> {
        let (tx, actor) = self.begin_offer_edit(actor).await?;
        let (offer, changed) = self
            .update_stock_offer_in(&tx, &actor, id, version, patch)
            .await?;
        tx.commit().await?;
        if changed {
            self.stock_changes.send_replace(());
        }
        Ok(offer)
    }

    /// Правка в открытой транзакции записи. Права и единственное уведомление после
    /// фиксации остаются у вызывающей команды, в том числе для части импорта.
    pub(in crate::stock) async fn update_stock_offer_in(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        version: i64,
        patch: StockOfferPatch,
    ) -> Result<(StockOffer, bool), CoreError> {
        let mut row = load(tx, id).await?;
        let changes = patch.prepare(&mut row, version)?;
        let changed = !changes.is_empty();
        if changed {
            check_identity(tx, &row).await?;
            let now = self.now();
            row.updated_at = now;
            row.version += 1;
            row = stock_offer::ActiveModel::from(row)
                .reset_all()
                .update(tx)
                .await?;
            write_audit(
                tx,
                now,
                actor,
                NewAuditEntry {
                    action: "stock.offer_updated",
                    order_id: None,
                    client_id: None,
                    stock_item_id: None,
                    summary: format!("Изменено предложение №{id} «{}»", row.name),
                    details: Some(json!({ "offer_id": id, "changes": changes })),
                },
            )
            .await?;
        }
        let item = read::target(tx, actor, row.stock_item_id).await?;
        Ok((read::offer(actor, row, item.as_ref()), changed))
    }

    /// Привязка к существующей позиции или явная отвязка. Новую цель нельзя
    /// поставить вместо прежней одной командой.
    pub async fn set_stock_offer_link(
        &self,
        actor: &Actor,
        id: i64,
        cmd: StockOfferLink,
    ) -> Result<StockOffer, CoreError> {
        let (tx, actor) = self.begin_offer_edit(actor).await?;
        let (offer, changed) = self.set_stock_offer_link_in(&tx, &actor, id, cmd).await?;
        tx.commit().await?;
        if changed {
            self.stock_changes.send_replace(());
        }
        Ok(offer)
    }

    /// Внутри общей транзакции право записи проверяет вызывающая команда:
    /// для новой позиции требуется добавление, для существующей — изменение.
    pub(in crate::stock) async fn set_stock_offer_link_in(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        cmd: StockOfferLink,
    ) -> Result<(StockOffer, bool), CoreError> {
        let row = load(tx, id).await?;
        let requested = cmd.target.map(|target| target.id);
        // Сначала проверяем текущую связь. Недоступный номер нельзя угадать
        // по отличиям между повтором, конфликтом версии и заменой цели.
        let Some(item_id) = row.stock_item_id.or(requested) else {
            return Ok((read::offer(actor, row, None), false));
        };
        let unavailable = || target_error("unavailable", "Связь с позицией недоступна");
        let item = read::target(tx, actor, Some(item_id))
            .await?
            .ok_or_else(unavailable)?;
        if row.stock_item_id == requested {
            return Ok((read::offer(actor, row, Some(&item)), false));
        }
        check_version(&row, cmd.version)?;
        let (action, label) = if let Some(target) = cmd.target {
            if row.stock_item_id.is_some() {
                return Err(target_error(
                    "already_linked",
                    "Сначала отвяжите предложение от прежней позиции",
                ));
            }
            if row.hidden {
                return Err(target_error(
                    "hidden",
                    "Сначала верните предложение в справочник",
                ));
            }
            if item.deleted_at.is_some() {
                return Err(unavailable());
            }
            if item.version != target.version {
                return Err(CoreError::Conflict {
                    entity: super::super::ENTITY,
                    id: item.id,
                    current_version: item.version,
                });
            }
            (STOCK_OFFER_LINKED, "Привязано")
        } else {
            (STOCK_OFFER_UNLINKED, "Отвязано")
        };
        let now = self.now();
        let row = stock_offer::ActiveModel {
            id: Set(id),
            stock_item_id: Set(requested),
            version: Set(row.version + 1),
            updated_at: Set(now),
            ..Default::default()
        }
        .update(tx)
        .await?;
        write_audit(
            tx,
            now,
            actor,
            NewAuditEntry {
                action,
                order_id: None,
                client_id: None,
                stock_item_id: Some(item.id),
                summary: format!("{label} предложение №{id} «{}»", row.name),
                details: Some(json!({ "offer_id": id, "supplier": row.supplier, "sku": row.sku })),
            },
        )
        .await?;
        Ok((read::offer(actor, row, Some(&item)), true))
    }
}
