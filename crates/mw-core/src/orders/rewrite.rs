//! Замена текстового поля из справочника без повторного чтения карточки
//! и её связей для каждого заказа. Общая транзакция уже держит блокировку писателя.
use mw_db::entity::order::{self, Column as C};
use mw_domain::dictionary::DictionaryKind;
use sea_orm::sea_query::{CaseStatement, Expr, ExprTrait};
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder};
use serde_json::json;

use crate::audit::write_audit_batch;
use crate::search_index::{order_search_text, set_order_keys};
use crate::sql::ID_CHUNK;
use crate::{Actor, Core, CoreError, EditVia, NewAuditEntry};

type TextField = fn(&mut order::Model) -> &mut String;

impl Core {
    pub(crate) async fn rewrite_order_field(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        kind: DictionaryKind,
        rows: Vec<(i64, String)>,
    ) -> Result<u64, CoreError> {
        use DictionaryKind as K;
        let (column, label, field): (C, &str, TextField) = match kind {
            K::DeviceType => (C::DeviceType, "тип устройства", |m| {
                &mut m.device_type
            }),
            K::Brand => (C::Brand, "бренд", |m| &mut m.brand),
            K::Color => (C::Color, "цвет", |m| &mut m.color),
            K::Completeness => (C::Completeness, "комплектность", |m| {
                &mut m.completeness
            }),
            K::Condition => (C::DeviceCondition, "состояние", |m| {
                &mut m.device_condition
            }),
            K::Malfunction => (C::Malfunction, "неисправность", |m| {
                &mut m.malfunction
            }),
            K::WorkDone => (C::WorkDone, "выполненные работы", |m| {
                &mut m.work_done
            }),
            _ => return Err(crate::dictionaries::closed_error()),
        };
        let key_column = match kind {
            K::DeviceType => Some(C::DeviceTypeKey),
            K::Brand => Some(C::BrandKey),
            _ => None,
        };
        let name = crate::usage::usage_target(kind).column;
        let summary = format!("Изменено: {label}{}", EditVia::Dictionary.suffix_ru());
        let now = self.now();
        let mut changed = 0;
        for batch in rows.chunks(ID_CHUNK) {
            // Исходный SELECT в rewrite_dictionary_values и этот отсортированы по id.
            let models = order::Entity::find()
                .filter(C::Id.is_in(batch.iter().map(|(id, _)| *id)))
                .order_by_asc(C::Id)
                .all(tx)
                .await?;
            if !models
                .iter()
                .map(|row| row.id)
                .eq(batch.iter().map(|(id, _)| *id))
            {
                return Err(CoreError::Internal(
                    "Список заказов для замены изменился".into(),
                ));
            }
            let mut ids = Vec::new();
            let mut audit = Vec::new();
            let mut values = CaseStatement::new();
            let mut keys = CaseStatement::new();
            let mut texts = CaseStatement::new();
            for (mut model, (_, value)) in models.into_iter().zip(batch) {
                let value = value.trim();
                if field(&mut model) == value {
                    continue;
                }
                if let Some(error) = super::update::estimate_range_error(&model) {
                    return Err(CoreError::Validation(vec![error]));
                }
                let old = std::mem::replace(field(&mut model), value.to_owned());
                let id = model.id;
                ids.push(id);
                values = values.case(C::Id.eq(id), value);
                texts = texts.case(C::Id.eq(id), order_search_text(&model));
                if key_column.is_some() {
                    set_order_keys(&mut model);
                    let key = if kind == K::Brand {
                        model.brand_key
                    } else {
                        model.device_type_key
                    };
                    keys = keys.case(C::Id.eq(id), key);
                }
                audit.push(NewAuditEntry {
                    action: "order.updated",
                    order_id: Some(id),
                    client_id: Some(model.client_id),
                    stock_item_id: None,
                    summary: summary.clone(),
                    details: Some(json!({"changes":{(name):[old,value]}})),
                });
            }
            if ids.is_empty() {
                continue;
            }
            let mut update = order::Entity::update_many()
                .col_expr(column, values.finally(Expr::col(column)).into())
                .col_expr(
                    C::SearchText,
                    texts.finally(Expr::col(C::SearchText)).into(),
                )
                .col_expr(C::Version, Expr::col(C::Version).add(1))
                .col_expr(C::UpdatedAt, Expr::value(now));
            if let Some(key) = key_column {
                update = update.col_expr(key, keys.finally(Expr::col(key)).into());
            }
            update
                .filter(C::Id.is_in(ids.iter().copied()))
                .exec(tx)
                .await?;
            if matches!(kind, K::Brand | K::DeviceType | K::Color) {
                super::devices::touch_many(tx, &ids).await?;
            }
            write_audit_batch(tx, now, actor, audit).await?;
            changed += ids.len() as u64;
        }
        Ok(changed)
    }
}
