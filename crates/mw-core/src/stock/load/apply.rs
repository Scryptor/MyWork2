//! Записываем только заново разрешённые под блокировкой действия.
//! Номера из RETURNING сопоставляем по ключу в части, порядок БД не определён.
use std::collections::HashMap;

use chrono::NaiveDateTime;
use mw_db::entity::{stock_balance, stock_item, stock_offer};
use mw_domain::money::Money;
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{OnConflict, Query};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, NotSet,
    QueryFilter, QueryTrait, Set,
};
use serde_json::json;

use super::preview::{self, Values};
use super::table::{MAX_DATA_ROWS, fits_json, invalid};
use super::{
    StockLoadBatch, StockLoadCategoryChoice as Category, StockLoadChoice, StockLoadField as Field,
    StockLoadInput, StockLoadItemChoice as Item, StockLoadOfferChoice as Offer, StockLoadPreview,
    StockLoadResult, StockLoadResultRow, StockLoadSummary,
};
use crate::attachments::valid_key;
use crate::audit::{STOCK_OFFER_LINKED, write_audit_batch};
use crate::stock::entry::{Request, check_import};
use crate::stock::{NewStockItem, StockOfferPatch, balances, catalog, items};
use crate::{Actor, Core, CoreError, NewAuditEntry};

const MAX_BATCH_BYTES: usize = 1024 * 1024;
const MAX_BATCH_ROWS: usize = 500;

fn check_size(batch: &StockLoadBatch) -> Result<(), CoreError> {
    if batch.rows.is_empty() {
        return Err(invalid("rows", "required", "Выберите хотя бы одну строку"));
    }
    if batch.rows.len() > MAX_BATCH_ROWS {
        return Err(invalid(
            "rows",
            "too_many_rows",
            "Передайте не больше 500 строк за один раз",
        ));
    }
    if !fits_json(batch, MAX_BATCH_BYTES) {
        return Err(invalid(
            "rows",
            "too_large",
            "Размер части превышает 1 МиБ. Разделите её на несколько частей",
        ));
    }
    Ok(())
}

fn require_actions(actor: &Actor, choice: &StockLoadChoice) -> Result<(), CoreError> {
    if choice.offer == Offer::Insert || matches!(choice.stock, Item::Create | Item::CreateSeparate)
    {
        actor.require(StockCreate)?;
    }
    if matches!(choice.offer, Offer::Update(_)) || matches!(choice.stock, Item::Link(_)) {
        actor.require(StockEdit)?;
    }
    Ok(())
}

fn stale(numbers: &[u32]) -> CoreError {
    let list = numbers
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    CoreError::Validation(vec![FieldError::with_message(
        "rows",
        "stale",
        format!("Данные изменились. Проверьте заново строки {list}."),
    )])
}

fn mismatch() -> CoreError {
    CoreError::Internal("Не удалось сопоставить результат записи с проверенными строками".into())
}

impl Core {
    pub async fn apply_stock_load(
        &self,
        actor: &Actor,
        cmd: StockLoadBatch,
    ) -> Result<StockLoadResult, CoreError> {
        check_size(&cmd)?;
        let StockLoadBatch {
            load_id,
            request_key,
            batch_no,
            batch_count,
            options,
            acknowledged_import_id,
            rows,
        } = cmd;
        actor.require(StockView)?;
        actor.require_any(&[StockCreate, StockEdit])?;
        let (tx, actor) = self.begin_write_as(actor).await?;
        actor.require(StockView)?;
        actor.require_any(&[StockCreate, StockEdit])?;
        for choice in rows.iter().filter_map(|r| r.row.choice.as_ref()) {
            require_actions(&actor, choice)?;
        }
        let separate_key = load_id != request_key;
        let request = Request::new(
            &actor,
            request_key,
            "load",
            (
                &load_id,
                batch_no,
                batch_count,
                &options,
                acknowledged_import_id,
                &rows,
            ),
        )?;
        if let Some(result) = request.previous(&tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if !separate_key || !valid_key(&load_id) {
            return Err(invalid("load_id", "invalid", "Проверьте номер загрузки"));
        }
        if !(1..=MAX_DATA_ROWS).contains(&batch_count) {
            return Err(invalid(
                "batch_count",
                "out_of_range",
                "Проверьте количество частей загрузки",
            ));
        }
        if !(1..=batch_count).contains(&batch_no) {
            return Err(invalid(
                "batch_no",
                "out_of_range",
                "Проверьте номер части загрузки",
            ));
        }

        let (rows, tokens): (Vec<_>, Vec<_>) = rows.into_iter().map(|r| (r.row, r.token)).unzip();
        let input = StockLoadInput { options, rows };
        let preview = preview::resolve(&tx, &actor, &input).await?;
        let mut changed = Vec::new();
        for ((row, checked), token) in input.rows.iter().zip(&preview.rows).zip(tokens) {
            let Some(choice) = &checked.choice else {
                changed.push(row.source_row);
                continue;
            };
            require_actions(&actor, choice)?;
            if row.choice.as_ref() != Some(choice) || checked.token.as_ref() != Some(&token) {
                changed.push(row.source_row);
            }
        }
        if !changed.is_empty() {
            return Err(stale(&changed));
        }
        check_import(preview.pending_import_id, acknowledged_import_id)?;
        let now = self.now();
        let mut write = BatchWrite::prepare(&tx, now, &load_id, &input, &preview).await?;
        write.insert_items(&tx).await?;
        write.save_offers(&tx).await?;
        write.audit.push(summary_entry(
            &load_id,
            batch_no,
            batch_count,
            &preview.summary,
        ));
        write_audit_batch(&tx, now, &actor, write.audit).await?;
        let result = StockLoadResult {
            summary: preview.summary,
            rows: write.results,
        };
        request.save(&tx, now, &result).await?;
        tx.commit().await?;
        // Часть непустая, у каждой принятой строки есть хотя бы одно действие.
        self.stock_changes.send_replace(());
        Ok(result)
    }
}

fn summary_entry(
    load_id: &str,
    batch_no: u32,
    batch_count: u32,
    summary: &StockLoadSummary,
) -> NewAuditEntry {
    NewAuditEntry {
        action: "stock.load_applied",
        order_id: None,
        client_id: None,
        stock_item_id: None,
        summary: format!(
            "Импорт наименований · часть {batch_no} из {batch_count} · строк {} · новых предложений {} · изменений {} · новых позиций {} · привязок к существующим {}",
            summary.selected,
            summary.insert_offers,
            summary.update_offers,
            summary.create_items,
            summary.link_existing
        ),
        details: Some(json!({
            "load_id": load_id, "batch_no": batch_no,
            "batch_count": batch_count, "summary": summary,
        })),
    }
}

fn new_offer(
    now: NaiveDateTime,
    supplier: &str,
    sku: &str,
    v: &Values<'_>,
) -> Result<stock_offer::Model, CoreError> {
    let mut model = stock_offer::Model {
        id: 0,
        supplier: supplier.trim().to_owned(),
        sku: sku.trim().to_owned(),
        name: v.name.to_owned(),
        category_path: v.category_path.to_owned(),
        part_type: v.part_type.to_owned(),
        device_type: v.device_type.to_owned(),
        brand: v.brand.to_owned(),
        model: v.model.to_owned(),
        color: v.color.to_owned(),
        price: v.price.map(Money::kopecks),
        stock_item_id: None,
        hidden: false,
        supplier_key: String::new(),
        identity_kind: String::new(),
        identity_key: String::new(),
        name_key: String::new(),
        search_text: String::new(),
        created_at: now,
        updated_at: now,
        version: 1,
    };
    catalog::validate_offer(&model)?;
    catalog::set_offer_keys(&mut model);
    Ok(model)
}

fn selected_patch(fields: &[Field], v: &Values<'_>) -> StockOfferPatch {
    let text = |f, s: &str| fields.contains(&f).then(|| s.to_owned());
    StockOfferPatch {
        name: text(Field::Name, v.name),
        category_path: text(Field::CategoryPath, v.category_path),
        part_type: text(Field::PartType, v.part_type),
        device_type: text(Field::DeviceType, v.device_type),
        brand: text(Field::Brand, v.brand),
        model: text(Field::Model, v.model),
        color: text(Field::Color, v.color),
        price: fields.contains(&Field::Price).then_some(v.price),
        ..Default::default()
    }
}

/// Индекс каждой модели указывает на её строку в results.
struct BatchWrite<'a> {
    load_id: &'a str,
    point: Option<i64>,
    results: Vec<StockLoadResultRow>,
    items: Vec<(usize, stock_item::Model)>,
    offers: Vec<(usize, stock_offer::Model)>,
    audit: Vec<NewAuditEntry>,
}

impl<'a> BatchWrite<'a> {
    async fn prepare(
        tx: &DatabaseTransaction,
        now: NaiveDateTime,
        load_id: &'a str,
        input: &StockLoadInput,
        preview: &StockLoadPreview,
    ) -> Result<Self, CoreError> {
        let mut write = Self {
            load_id,
            point: if preview.summary.create_items > 0 {
                balances::point(input.options.service_point_id.unwrap_or(0))?
            } else {
                None
            },
            results: Vec::with_capacity(input.rows.len()),
            items: Vec::new(),
            offers: Vec::new(),
            audit: Vec::new(),
        };
        // Для обновления нужны полные модели, в том числе прежняя связь.
        // Загружаем их одним запросом, не раскрывая скрытую цель в ответе.
        let ids: Vec<_> = preview
            .rows
            .iter()
            .filter_map(|r| r.offer.as_ref().map(|o| o.id))
            .collect();
        let mut existing = HashMap::new();
        if !ids.is_empty() {
            for o in stock_offer::Entity::find()
                .filter(stock_offer::Column::Id.is_in(ids))
                .all(tx)
                .await?
            {
                existing.insert(o.id, o);
            }
        }
        for (index, (row, checked)) in input.rows.iter().zip(&preview.rows).enumerate() {
            let choice = checked.choice.as_ref().ok_or_else(mismatch)?;
            let v = checked.values(row, &choice.offer);
            let mut result = StockLoadResultRow {
                source_row: row.source_row,
                offer_id: None,
                item_id: None,
            };
            match choice.stock {
                Item::Create | Item::CreateSeparate => {
                    let new = NewStockItem {
                        service_point_id: write.point,
                        category_id: match choice.category {
                            Category::Id(id) => Some(id),
                            Category::None => None,
                            Category::Auto => return Err(mismatch()),
                        },
                        name: v.name.to_owned(),
                        part_type: v.part_type.to_owned(),
                        device_type: v.device_type.to_owned(),
                        brand: v.brand.to_owned(),
                        model: v.model.to_owned(),
                        color: v.color.to_owned(),
                        price: checked.item_price.ok_or_else(mismatch)?,
                        quantity: 0,
                        restock_threshold: 0,
                        ..Default::default()
                    };
                    let (model, _) = items::prepare_item(now, &new)?;
                    write.items.push((index, model));
                }
                Item::Link(target) => result.item_id = Some(target.id),
                Item::Skip => {}
                Item::Auto => return Err(mismatch()),
            }
            if let Some(saved) = &checked.offer {
                let outdated = || stale(&[row.source_row]);
                let mut model = existing.remove(&saved.id).ok_or_else(outdated)?;
                let linking = choice.stock != Item::Skip;
                if model.version != saved.version
                    || model.hidden
                    || (linking && model.stock_item_id.is_some())
                {
                    return Err(outdated());
                }
                if let Offer::Update(fields) = &choice.offer {
                    let key = catalog::identity(&model.supplier, &model.sku, &model.name);
                    let changes = selected_patch(fields, &v).prepare(&mut model, saved.version)?;
                    if changes.len() != fields.len()
                        || key != catalog::identity(&model.supplier, &model.sku, &model.name)
                    {
                        return Err(outdated());
                    }
                    model.version += 1;
                    // При одновременной привязке номер предложения доступен
                    // только в защищённом событии связи. Иначе по времени правки
                    // и создания можно восстановить пару и после удаления позиции.
                    let mut details = json!({ "fields": fields });
                    let summary = if linking {
                        "Изменено предложение поставщика".to_owned()
                    } else {
                        details["offer_id"] = json!(saved.id);
                        format!("Изменено предложение №{}", saved.id)
                    };
                    write.audit.push(NewAuditEntry {
                        action: "stock.offer_updated",
                        order_id: None,
                        client_id: None,
                        stock_item_id: None,
                        summary,
                        details: Some(details),
                    });
                }
                if linking {
                    model.version += 1;
                }
                model.updated_at = now;
                result.offer_id = Some(saved.id);
                write.offers.push((index, model));
            } else if choice.offer == Offer::Insert {
                let model = new_offer(
                    now,
                    &input.options.supplier,
                    row.sku.as_deref().unwrap_or_default(),
                    &v,
                )?;
                write.offers.push((index, model));
            }
            write.results.push(result);
        }
        Ok(write)
    }

    async fn insert_items(&mut self, tx: &DatabaseTransaction) -> Result<(), CoreError> {
        use stock_item::Column as C;
        if self.items.is_empty() {
            return Ok(());
        }
        let mut names = HashMap::new();
        let mut models = Vec::with_capacity(self.items.len());
        for (index, model) in self.items.drain(..) {
            if names
                .insert(model.name_key.clone(), (index, model.category_id))
                .is_some()
            {
                return Err(mismatch());
            }
            models.push(items::new_item_row(model));
        }
        // Предпросмотр разрешает только одну новую позицию с таким именем в части.
        // Совпадения с прежними позициями в RETURNING не попадают.
        let mut insert = stock_item::Entity::insert_many(models).into_query();
        insert.returning(Query::returning().columns([C::Id, C::NameKey]));
        let mut balances = Vec::new();
        for saved in tx.query_all(&insert).await? {
            let id: i64 = saved.try_get_by_index(0)?;
            let key: String = saved.try_get_by_index(1)?;
            let (index, category) = names.remove(&key).ok_or_else(mismatch)?;
            self.results[index].item_id = Some(id);
            // Идентификатор загрузки есть у сводки и защищённого события
            // привязки. В обычной истории он раскрыл бы связь после удаления.
            let mut details = json!({ "id": id });
            if let Some(point) = self.point {
                balances.push(stock_balance::ActiveModel {
                    stock_item_id: Set(id),
                    service_point_id: Set(point),
                    unplaced: Set(0),
                    restock_threshold: Set(None),
                });
                details["service_point_id"] = json!(point);
            }
            if let Some(category_id) = category {
                details["category_id"] = json!(category_id);
            }
            self.audit.push(NewAuditEntry {
                action: "stock.created",
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary: format!("Добавлена позиция склада · арт. {id}"),
                details: Some(details),
            });
        }
        if !names.is_empty() {
            return Err(mismatch());
        }
        if !balances.is_empty() {
            stock_balance::Entity::insert_many(balances)
                .exec_without_returning(tx)
                .await?;
        }
        Ok(())
    }

    async fn save_offers(&mut self, tx: &DatabaseTransaction) -> Result<(), CoreError> {
        use stock_offer::Column as C;
        let mut inserts = Vec::new();
        let mut updates = Vec::new();
        let mut keys = HashMap::new();
        for (index, mut model) in self.offers.drain(..) {
            let result = &self.results[index];
            if result.item_id.is_some() {
                model.stock_item_id = result.item_id;
            }
            if result.offer_id.is_some() {
                updates.push(stock_offer::ActiveModel::from(model).reset_all());
            } else {
                let key = (
                    model.supplier_key.clone(),
                    model.identity_kind.clone(),
                    model.identity_key.clone(),
                );
                if keys.insert(key, index).is_some() {
                    return Err(mismatch());
                }
                let mut row = stock_offer::ActiveModel::from(model).reset_all();
                row.id = NotSet;
                inserts.push(row);
            }
        }
        if !inserts.is_empty() {
            let mut insert = stock_offer::Entity::insert_many(inserts).into_query();
            insert.returning(Query::returning().columns([
                C::Id,
                C::SupplierKey,
                C::IdentityKind,
                C::IdentityKey,
            ]));
            for saved in tx.query_all(&insert).await? {
                let key = (
                    saved.try_get_by_index(1)?,
                    saved.try_get_by_index(2)?,
                    saved.try_get_by_index(3)?,
                );
                let index = keys.remove(&key).ok_or_else(mismatch)?;
                self.results[index].offer_id = Some(saved.try_get_by_index(0)?);
            }
            if !keys.is_empty() {
                return Err(mismatch());
            }
        }
        if !updates.is_empty() {
            // Модели прочитаны под блокировкой писателя, обе версии сверены
            // до вставки первой позиции. Артикул, поставщик и ключ не меняются.
            stock_offer::Entity::insert_many(updates)
                .on_conflict(
                    OnConflict::column(C::Id)
                        .update_columns([
                            C::Name,
                            C::NameKey,
                            C::CategoryPath,
                            C::PartType,
                            C::DeviceType,
                            C::Brand,
                            C::Model,
                            C::Color,
                            C::Price,
                            C::SearchText,
                            C::StockItemId,
                            C::UpdatedAt,
                            C::Version,
                        ])
                        .to_owned(),
                )
                .exec_without_returning(tx)
                .await?;
        }
        for r in &self.results {
            if let (Some(offer_id), Some(item_id)) = (r.offer_id, r.item_id) {
                self.audit.push(NewAuditEntry {
                    action: STOCK_OFFER_LINKED,
                    order_id: None,
                    client_id: None,
                    stock_item_id: Some(item_id),
                    summary: format!("Привязано предложение №{offer_id}"),
                    details: Some(json!({ "load_id": self.load_id, "offer_id": offer_id })),
                });
            }
        }
        Ok(())
    }
}
