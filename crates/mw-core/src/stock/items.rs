//! Позиции склада: список, сводка, позиция, добавление, правка, удаление, история.

use mw_db::entity::{legacy_row, stock_item, stock_place, stock_rack};
use mw_domain::permission::Permission;
use mw_domain::search::{like_contains, normalize_search, search_tokens};
use mw_domain::stock_place::{Grid, PlaceTarget, place_candidates, place_in_rack, rack_part};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Condition, Expr, ExprTrait, LikeExpr, Order};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, NotSet,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait, Select, SelectExt, Set,
};
use serde_json::{Map, Value, json};

use super::categories::{branch_ids, check_category};
use super::places::{
    add_to_cell, item_with_places, load_places, reduced_json, reduced_tail, release_places,
    resolve_cell,
};
use super::{
    ENTITY, MAX_NOTE_CHARS, MAX_TEXT_CHARS, NewStockItem, StockFilter, StockItem, StockItemPatch,
    StockListing, StockOriginalText, StockSortField, StockSummary, deleted_error, display_name,
    stock_item as to_item, validate,
};
use super::{StockCompatibleDevice, balances, compatibility};
use crate::core::read_snapshot;
use crate::page::validate_page;
use crate::search_index::set_stock_keys;
use crate::sql::text_sort;
use crate::{
    Actor, AuditEntry, AuditFilter, Core, CoreError, EditVia, NewAuditEntry, Page, PageRequest,
    write_audit,
};

/// В следах импорта испорченный UTF-8 и NUL записаны как hex. Отображаем так же,
/// как при переносе, не изменяя исходную запись.
fn original_field(raw: &Value, column: &str, max: usize) -> Option<String> {
    let (_, value) = raw
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(column))?;
    let text = if let Some(text) = value.as_str() {
        text.to_owned()
    } else {
        let bytes = hex::decode(value.get("hex")?.as_str()?).ok()?;
        String::from_utf8_lossy(&bytes).replace('\0', "")
    };
    (text.trim().chars().count() > max).then_some(text)
}

async fn load(conn: &impl ConnectionTrait, id: i64) -> Result<stock_item::Model, CoreError> {
    stock_item::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or(CoreError::NotFound { entity: ENTITY, id })
}

/// Неудалённые позиции.
fn live() -> Select<stock_item::Entity> {
    stock_item::Entity::find().filter(stock_item::Column::DeletedAt.is_null())
}

/// «Докупить»: порог задан, а остаток ниже него (как `mw_domain::stock::needs_restock`).
pub(super) fn restock_condition() -> Condition {
    Condition::all()
        .add(Expr::col(stock_item::Column::RestockThreshold).gt(0))
        .add(
            Expr::col(stock_item::Column::Quantity)
                .lt(Expr::col(stock_item::Column::RestockThreshold)),
        )
}

/// Запрос из одного целого числа — ещё и номер позиции.
fn item_number(query: &str) -> Option<i64> {
    let query = query.trim();
    if query.is_empty() || !query.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    query.parse().ok()
}

/// Все слова запроса есть в тексте позиции, или запрос — её номер.
pub(super) fn search_condition(query: &str) -> Condition {
    let mut words = Condition::all();
    for token in search_tokens(query) {
        words = words.add(
            Expr::col(stock_item::Column::SearchText)
                .like(LikeExpr::new(like_contains(&token)).escape('\\')),
        );
    }
    match item_number(query) {
        Some(id) => Condition::any()
            .add(words)
            .add(stock_item::Column::Id.eq(id)),
        None => words,
    }
}

/// Место, по которому ищут: шкаф, цель в нём и канонический код.
pub(super) struct PlaceScope {
    pub rack_id: i64,
    pub target: PlaceTarget,
    pub code: String,
    /// Слова `query` действуют вместе с местом (место задано явно).
    pub with_words: bool,
}

/// Шкаф и цель по коду (как есть или с русской раскладки); первое совпадение — ответ.
pub(crate) async fn resolve_place(
    conn: &impl ConnectionTrait,
    code: &str,
) -> Result<Option<(i64, PlaceTarget, String)>, CoreError> {
    let candidates = place_candidates(code);
    if candidates.is_empty() {
        return Ok(None);
    }
    let racks = stock_rack::Entity::find().all(conn).await?;
    for candidate in candidates {
        let Some(rack) = racks.iter().find(|r| r.code == rack_part(&candidate)) else {
            continue;
        };
        let grid = Grid {
            shelves: rack.shelves,
            cells_per_shelf: rack.cells_per_shelf,
        };
        if let Some(target) = place_in_rack(&candidate, &rack.code, grid) {
            return Ok(Some((rack.id, target, candidate)));
        }
    }
    Ok(None)
}

/// Место поиска: явное `place` (неузнанное — ошибка) или весь `query`, если он — код места.
pub(super) async fn place_scope(
    conn: &impl ConnectionTrait,
    filter: &StockFilter,
) -> Result<Option<PlaceScope>, CoreError> {
    let (code, with_words) = match &filter.place {
        Some(code) => (code.as_str(), true),
        None if !filter.as_text && !filter.query.trim().is_empty() => {
            (filter.query.as_str(), false)
        }
        None => return Ok(None),
    };
    match resolve_place(conn, code).await? {
        Some((rack_id, target, code)) => Ok(Some(PlaceScope {
            rack_id,
            target,
            code,
            with_words,
        })),
        None if with_words => Err(CoreError::Validation(vec![FieldError::new(
            "place",
            "no_such_place",
        )])),
        None => Ok(None),
    }
}

/// Места выбранного шкафа или ячейки.
pub(super) fn place_rows(scope: &PlaceScope) -> Select<stock_place::Entity> {
    let mut rows =
        stock_place::Entity::find().filter(stock_place::Column::RackId.eq(scope.rack_id));
    if let PlaceTarget::Cell { shelf, cell } = scope.target {
        rows = rows
            .filter(stock_place::Column::Shelf.eq(shelf))
            .filter(stock_place::Column::Cell.eq(cell));
    }
    rows
}

/// Позиции с остатком в месте.
fn place_condition(scope: &PlaceScope, point: Option<i64>) -> Condition {
    let mut places = place_rows(scope);
    if let Some(id) = point {
        // Совпадение должно быть в том же шкафу и на той же точке.
        let point_col = stock_rack::Column::ServicePointId;
        let racks = stock_rack::Entity::find()
            .select_only()
            .column(stock_rack::Column::Id)
            .filter(if id == 0 {
                point_col.is_null()
            } else {
                point_col.eq(id)
            });
        places = places.filter(stock_place::Column::RackId.in_subquery(racks.into_query()));
    }
    Condition::all().add(
        stock_item::Column::Id.in_subquery(
            places
                .select_only()
                .column(stock_place::Column::StockItemId)
                .into_query(),
        ),
    )
}

/// Единый фильтр списка и подсветки на карте. Применяется до подсчёта и разбивки на страницы.
pub(super) fn filter_condition(filter: &StockFilter, scope: Option<&PlaceScope>) -> Condition {
    let mut cond = Condition::all();
    match scope {
        Some(s) => {
            cond = cond.add(place_condition(s, filter.service_point_id));
            if s.with_words {
                cond = cond.add(search_condition(&filter.query));
            }
        }
        None => cond = cond.add(search_condition(&filter.query)),
    }

    if let Some(id) = filter.category_id {
        cond = cond.add(stock_item::Column::CategoryId.in_subquery(branch_ids(id)));
    }
    if filter.uncategorized {
        cond = cond.add(stock_item::Column::CategoryId.is_null());
    }
    cond.add(super::balance_filter::condition(filter))
        .add(compatibility::condition(filter))
}

/// Накопитель различий: поле, русское название, было, стало.
#[derive(Default)]
struct Diff {
    changes: Map<String, Value>,
    labels: Vec<&'static str>,
}

impl Diff {
    fn note(&mut self, field: &str, label: &'static str, old: Value, new: Value) {
        self.changes.insert(field.to_owned(), json!([old, new]));
        if !self.labels.contains(&label) {
            self.labels.push(label);
        }
    }
}

/// Применяет значение правки к полю и записывает различие.
macro_rules! apply {
    ($diff:ident, $m:ident, $field:ident, $label:expr, $new:expr) => {
        if let Some(new) = $new {
            if new != $m.$field {
                $diff.note(stringify!($field), $label, json!($m.$field), json!(new));
                $m.$field = new;
            }
        }
    };
}

fn trimmed(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned())
}

impl Core {
    /// Сигналы об изменениях остатков и мест хранения доступны только читателям склада.
    pub fn subscribe_stock_changes(
        &self,
        actor: &Actor,
    ) -> Result<tokio::sync::watch::Receiver<()>, CoreError> {
        actor.require(Permission::StockView)?;
        Ok(self.stock_changes.subscribe())
    }

    /// Список склада (право `stock_view`): поиск, «Докупить», сортировка, страница.
    pub async fn list_stock(
        &self,
        actor: &Actor,
        filter: &StockFilter,
        limit: u64,
        offset: u64,
    ) -> Result<Page<StockItem>, CoreError> {
        let l = self.search_stock(actor, filter, limit, offset).await?;
        Ok(Page {
            items: l.items,
            total: l.total,
        })
    }

    /// Поиск склада (право `stock_view`): как `list_stock`, плюс узнанное место. Код места в
    /// `query` (и с русской раскладки) — только позиции оттуда; `place` — явно, вместе со словами.
    pub async fn search_stock(
        &self,
        actor: &Actor,
        filter: &StockFilter,
        limit: u64,
        offset: u64,
    ) -> Result<StockListing, CoreError> {
        actor.require(Permission::StockView)?;
        let select = if filter.deleted {
            actor.require(Permission::StockDelete)?;
            stock_item::Entity::find().filter(stock_item::Column::DeletedAt.is_not_null())
        } else {
            live()
        };
        validate_page(limit, offset)?;
        // Число совпадений, версия каждой позиции и связанные данные относятся к одному снимку.
        let tx = read_snapshot(&self.db).await?;
        let backend = tx.get_database_backend();
        let scope = place_scope(&tx, filter).await?;
        let select = select.filter(filter_condition(filter, scope.as_ref()));
        let dir = if filter.sort.descending {
            Order::Desc
        } else {
            Order::Asc
        };
        let name_key = || text_sort(backend, stock_item::Column::NameKey.into_expr());
        let select = match filter.sort.field {
            StockSortField::Id => select.order_by(stock_item::Column::Id, dir),
            StockSortField::Name => select.order_by(name_key(), dir),
            StockSortField::Quantity => select.order_by(
                super::balance_filter::quantity(filter.service_point_id),
                dir,
            ),
            StockSortField::Price => select.order_by(stock_item::Column::Price, dir),
        };
        let select = select
            .order_by_asc(name_key())
            .order_by_asc(stock_item::Column::Id);
        let total = select.clone().count(&tx).await?;
        let rows = select.limit(limit).offset(offset).all(&tx).await?;
        let ids: Vec<i64> = rows.iter().map(|m| m.id).collect();
        let mut places = load_places(&tx, &ids).await?;
        let mut balances = balances::load(&tx, &ids).await?;
        let mut devices = compatibility::load(&tx, &ids).await?;
        tx.commit().await?;
        let items = rows
            .into_iter()
            .map(|m| {
                let own = places.remove(&m.id).unwrap_or_default();
                let loose = balances.remove(&m.id).unwrap_or_default();
                let pairs = devices.remove(&m.id).unwrap_or_default();
                to_item(m, own, loose, pairs)
            })
            .collect();
        Ok(StockListing {
            items,
            total,
            place: scope.map(|s| s.code),
        })
    }

    /// Сводка склада (право `stock_view`): сколько позиций надо докупить.
    pub async fn stock_summary(&self, actor: &Actor) -> Result<StockSummary, CoreError> {
        actor.require(Permission::StockView)?;
        let restock = live().filter(restock_condition()).count(&self.db).await?;
        Ok(StockSummary { restock })
    }

    /// Исходные длинные тексты из MyWork 2. Выборка по связи с позицией, без
    /// остальных полей исходной строки и без вложений.
    pub async fn stock_original_text(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<StockOriginalText, CoreError> {
        actor.require(Permission::StockView)?;
        if !live()
            .filter(stock_item::Column::Id.eq(id))
            .exists(&self.db)
            .await?
        {
            return Err(CoreError::NotFound { entity: ENTITY, id });
        }
        // SQLite сохраняет исходный регистр имени таблицы. У этой же позиции
        // могут быть и следы фотографий Stock.Photo.
        let traces = legacy_row::Entity::find()
            .select_only()
            .columns([legacy_row::Column::Source, legacy_row::Column::Raw])
            .filter(legacy_row::Column::TargetTable.eq("stock_items"))
            .filter(legacy_row::Column::TargetId.eq(id))
            .order_by_asc(legacy_row::Column::Id)
            .into_tuple::<(String, String)>()
            .all(&self.db)
            .await?;
        let Some((_, raw)) = traces
            .into_iter()
            .find(|(source, _)| normalize_search(source) == "stock")
        else {
            return Ok(StockOriginalText::default());
        };
        let row: Value = serde_json::from_str(&raw).map_err(|_| {
            CoreError::Internal(format!("Не удалось прочитать исходный текст позиции №{id}"))
        })?;
        Ok(StockOriginalText {
            name: original_field(&row, "Naimenovanie", MAX_TEXT_CHARS),
            note: original_field(&row, "Primechanie", MAX_NOTE_CHARS),
        })
    }

    /// Позиция склада (право `stock_view`); удалённой — «не найдена».
    pub async fn get_stock_item(&self, actor: &Actor, id: i64) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockView)?;
        let tx = read_snapshot(&self.db).await?;
        let model = live()
            .filter(stock_item::Column::Id.eq(id))
            .one(&tx)
            .await?
            .ok_or(CoreError::NotFound { entity: ENTITY, id })?;
        let item = balances::read(&tx, &model).await?;
        tx.commit().await?;
        Ok(item)
    }

    /// Новая позиция склада (право `stock_create`).
    pub async fn create_stock_item(
        &self,
        actor: &Actor,
        new: NewStockItem,
    ) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockCreate)?;
        let now = self.now();
        let mut m = stock_item::Model {
            id: 0,
            category_id: new.category_id,
            name: new.name.trim().to_owned(),
            device_type: new.device_type.trim().to_owned(),
            part_type: new.part_type.trim().to_owned(),
            brand: new.brand.trim().to_owned(),
            model: new.model.trim().to_owned(),
            brand_key: String::new(),
            model_key: String::new(),
            color: new.color.trim().to_owned(),
            note: new.note.trim().to_owned(),
            quantity: new.quantity,
            price: new.price.kopecks(),
            restock_threshold: new.restock_threshold,
            search_text: String::new(),
            name_key: String::new(),
            created_at: now,
            updated_at: now,
            deleted_at: None,
            version: 1,
        };
        validate(&m, None, |_| true)?;
        let place = new.place.filter(|_| m.quantity > 0);
        // Наименование проверено непустым: выводимое не зависит от номера, которого ещё нет.
        let devices = compatibility::clean(&m, &new.compatibility)?;
        set_stock_keys(&mut m, &devices);
        let tx = self.begin_write().await?;
        check_category(&tx, m.category_id).await?;
        let placed = match place {
            Some(at) => {
                let code = resolve_cell(&tx, at).await?.ok_or_else(|| {
                    CoreError::Validation(vec![FieldError::new("place", "no_such_place")])
                })?;
                Some((at, code))
            }
            None => None,
        };
        let point = match place {
            Some(at) => {
                let rack = balances::rack_point(&tx, at.rack_id).await?;
                if let Some(id) = new.service_point_id
                    && balances::point(id)? != rack
                {
                    return Err(super::places::invalid("service_point_id", "invalid"));
                }
                rack
            }
            None => balances::point(new.service_point_id.unwrap_or(0))?,
        };
        balances::check_target(&tx, point).await?;
        let model = stock_item::ActiveModel {
            id: NotSet,
            category_id: Set(m.category_id),
            name: Set(m.name),
            device_type: Set(m.device_type),
            part_type: Set(m.part_type),
            brand: Set(m.brand),
            model: Set(m.model),
            brand_key: Set(m.brand_key),
            model_key: Set(m.model_key),
            color: Set(m.color),
            note: Set(m.note),
            quantity: Set(m.quantity),
            price: Set(m.price),
            restock_threshold: Set(m.restock_threshold),
            search_text: Set(m.search_text),
            name_key: Set(m.name_key),
            created_at: Set(now),
            updated_at: Set(now),
            deleted_at: Set(None),
            version: Set(1),
        }
        .insert(&tx)
        .await?;
        let item_id = model.id;
        let mut details = match &placed {
            Some((at, code)) => {
                add_to_cell(&tx, item_id, *at, model.quantity).await?;
                json!({ "id": item_id, "placed": { "code": code, "quantity": model.quantity } })
            }
            None => json!({ "id": item_id }),
        };
        if let Some(id) = point {
            balances::credit(
                &tx,
                item_id,
                point,
                if placed.is_some() { 0 } else { model.quantity },
            )
            .await?;
            details["service_point_id"] = json!(id);
        }
        if let Some(category_id) = model.category_id {
            details["category_id"] = json!(category_id);
        }
        if !devices.is_empty() {
            compatibility::insert(&tx, item_id, &devices).await?;
            details["compatibility"] = json!(devices);
        }
        let item = item_with_places(&tx, item_id).await?;
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "stock.created",
                order_id: None,
                client_id: None,
                stock_item_id: Some(item.id),
                summary: format!("Добавлена позиция склада «{}»", item.display_name),
                details: Some(details),
            },
        )
        .await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(item)
    }

    /// Частичная правка позиции (право `stock_edit`) с проверкой версии и журналом различий.
    pub async fn update_stock_item(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        patch: StockItemPatch,
    ) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockEdit)?;
        let tx = self.begin_write().await?;
        let (updated, changed) = self
            .update_stock_item_in(&tx, actor, id, expected_version, patch, None)
            .await?;
        tx.commit().await?;
        if changed {
            self.stock_changes.send_replace(());
        }
        Ok(updated)
    }

    /// Правка позиции внутри открытой транзакции записи: всё, что делает `update_stock_item`,
    /// кроме проверки права и фиксации (замена типа запчасти из справочника идёт через неё же, с
    /// пометкой `via`). Возвращает позицию и признак, что запись изменилась.
    pub(crate) async fn update_stock_item_in(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        patch: StockItemPatch,
        via: Option<EditVia>,
    ) -> Result<(StockItem, bool), CoreError> {
        self.update_stock_item_with(tx, actor, id, expected_version, |_, _| patch, via)
            .await
    }

    /// Замена из справочника формирует правку по фактическим парам внутри той же транзакции.
    pub(crate) async fn update_stock_item_with(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        make_patch: impl FnOnce(&stock_item::Model, &[StockCompatibleDevice]) -> StockItemPatch,
        via: Option<EditVia>,
    ) -> Result<(StockItem, bool), CoreError> {
        let current = load(tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }
        let previous = compatibility::read(tx, id).await?;
        let patch = make_patch(&current, &previous);
        let mut m = current.clone();
        let mut d = Diff::default();
        apply!(d, m, category_id, "категория", patch.category_id);
        apply!(d, m, name, "наименование", trimmed(patch.name));
        apply!(
            d,
            m,
            device_type,
            "тип устройства",
            trimmed(patch.device_type)
        );
        apply!(d, m, part_type, "тип запчасти", trimmed(patch.part_type));
        apply!(d, m, brand, "бренд", trimmed(patch.brand));
        apply!(d, m, model, "модель", trimmed(patch.model));
        apply!(d, m, color, "цвет", trimmed(patch.color));
        apply!(d, m, note, "примечание", trimmed(patch.note));
        apply!(d, m, quantity, "количество", patch.quantity);
        apply!(d, m, price, "цена", patch.price.map(|p| p.kopecks()));
        apply!(
            d,
            m,
            restock_threshold,
            "докупить при",
            patch.restock_threshold
        );

        // При смене основной пары её возможный дубль удаляется даже без правки списка.
        let updated = match patch.compatibility {
            Some(pairs) => Some(compatibility::clean(&m, &pairs)?),
            None if m.brand != current.brand || m.model != current.model => {
                Some(compatibility::clean(&m, &previous)?)
            }
            None => None,
        };
        let devices = updated.as_deref().unwrap_or(&previous);
        if devices != previous {
            d.note(
                "compatibility",
                "совместимость",
                json!(previous),
                json!(devices),
            );
        }
        if d.changes.is_empty() {
            return Ok((balances::read(tx, &current).await?, false));
        }
        if current.version != expected_version {
            return Err(CoreError::Conflict {
                entity: ENTITY,
                id,
                current_version: current.version,
            });
        }
        // Пределы проверяются только у полей, которые правка меняет.
        validate(&m, Some(&current), |field| d.changes.contains_key(field))?;
        if m.category_id != current.category_id {
            check_category(tx, m.category_id).await?;
        }

        let now = self.now();
        set_stock_keys(&mut m, devices);
        let res = stock_item::Entity::update_many()
            .col_expr(stock_item::Column::CategoryId, Expr::value(m.category_id))
            .col_expr(stock_item::Column::Name, Expr::value(m.name.clone()))
            .col_expr(
                stock_item::Column::DeviceType,
                Expr::value(m.device_type.clone()),
            )
            .col_expr(
                stock_item::Column::PartType,
                Expr::value(m.part_type.clone()),
            )
            .col_expr(stock_item::Column::Brand, Expr::value(m.brand.clone()))
            .col_expr(stock_item::Column::Model, Expr::value(m.model.clone()))
            .col_expr(stock_item::Column::BrandKey, Expr::value(m.brand_key))
            .col_expr(stock_item::Column::ModelKey, Expr::value(m.model_key))
            .col_expr(stock_item::Column::Color, Expr::value(m.color.clone()))
            .col_expr(stock_item::Column::Note, Expr::value(m.note.clone()))
            .col_expr(stock_item::Column::Quantity, Expr::value(m.quantity))
            .col_expr(stock_item::Column::Price, Expr::value(m.price))
            .col_expr(
                stock_item::Column::RestockThreshold,
                Expr::value(m.restock_threshold),
            )
            .col_expr(
                stock_item::Column::SearchText,
                Expr::value(m.search_text.clone()),
            )
            .col_expr(stock_item::Column::NameKey, Expr::value(m.name_key.clone()))
            .col_expr(stock_item::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                stock_item::Column::Version,
                Expr::col(stock_item::Column::Version).add(1),
            )
            .filter(stock_item::Column::Id.eq(id))
            .filter(stock_item::Column::Version.eq(expected_version))
            .filter(stock_item::Column::DeletedAt.is_null())
            .exec(tx)
            .await?;
        check_affected(tx, res.rows_affected, id).await?;
        if d.changes.contains_key("compatibility") {
            compatibility::replace(tx, id, devices).await?;
        }
        let reduced = if d.changes.contains_key("quantity") {
            balances::change_total(tx, &current, m.quantity).await?
        } else {
            Vec::new()
        };

        let mut summary = format!("Изменено: {}", d.labels.join(", "));
        // Пометка «из справочника» — только в тексте записи, не среди полей правки.
        if let Some(via) = via {
            summary.push_str(via.suffix_ru());
        }
        let mut details = json!({ "changes": d.changes });
        if !reduced.is_empty() {
            summary.push_str(&reduced_tail(&reduced));
            details["places_reduced"] = reduced_json(&reduced);
        }
        write_audit(
            tx,
            now,
            actor,
            NewAuditEntry {
                action: "stock.updated",
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary,
                details: Some(details),
            },
        )
        .await?;
        Ok((item_with_places(tx, id).await?, true))
    }

    /// Мягкое удаление позиции (право `stock_delete`).
    pub async fn delete_stock_item(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
    ) -> Result<(), CoreError> {
        actor.require(Permission::StockDelete)?;
        let tx = self.begin_write().await?;
        let current = load(&tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }
        if current.version != expected_version {
            return Err(CoreError::Conflict {
                entity: ENTITY,
                id,
                current_version: current.version,
            });
        }
        super::operations::check_no_open_returns(&tx, id).await?;
        let now = self.now();
        let res = stock_item::Entity::update_many()
            .col_expr(stock_item::Column::DeletedAt, Expr::value(Some(now)))
            .col_expr(stock_item::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                stock_item::Column::Version,
                Expr::col(stock_item::Column::Version).add(1),
            )
            .filter(stock_item::Column::Id.eq(id))
            .filter(stock_item::Column::Version.eq(expected_version))
            .filter(stock_item::Column::DeletedAt.is_null())
            .exec(&tx)
            .await?;
        check_affected(&tx, res.rows_affected, id).await?;
        // Удалённая позиция не занимает ячейки: места снимаются все, в журнале остаётся, где лежала.
        let freed = release_places(&tx, id).await?;
        let details =
            (!freed.is_empty()).then(|| json!({ "places_reduced": reduced_json(&freed) }));
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "stock.deleted",
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary: format!("Удалена позиция склада «{}»", display_name(&current)),
                details,
            },
        )
        .await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(())
    }

    /// Восстанавливаем ту же позицию с прежним остатком. Ячейки со времени
    /// удаления могли занять или убрать, поэтому остаток остаётся не разложен.
    pub async fn restore_stock_item(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
    ) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockView)?;
        actor.require(Permission::StockDelete)?;
        let tx = self.begin_write().await?;
        let current = load(&tx, id).await?;
        if current.version != expected_version {
            return Err(CoreError::Conflict {
                entity: ENTITY,
                id,
                current_version: current.version,
            });
        }
        if current.deleted_at.is_none() {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "id",
                "invalid",
                "Позиция уже есть на складе",
            )]));
        }
        let now = self.now();
        stock_item::ActiveModel {
            id: Set(id),
            deleted_at: Set(None),
            updated_at: Set(now),
            version: Set(current.version + 1),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        let item = item_with_places(&tx, id).await?;
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "stock.restored",
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary: format!("Восстановлена позиция склада «{}»", item.display_name),
                details: Some(json!({ "quantity": item.quantity })),
            },
        )
        .await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(item)
    }

    /// Записи журнала позиции, новые сверху (право `stock_view`, без `audit_view`). Удалённая
    /// позиция отдаётся, как и история удалённого заказа: в ней видно, кто её удалил. Нет
    /// позиции — «не найдена».
    pub async fn stock_item_history(
        &self,
        actor: &Actor,
        id: i64,
        page: PageRequest,
    ) -> Result<Page<AuditEntry>, CoreError> {
        actor.require(Permission::StockView)?;
        validate_page(page.limit, page.offset)?;
        load(&self.db, id).await?;
        let filter = AuditFilter {
            stock_item_id: Some(id),
            ..Default::default()
        };
        self.list_audit(actor, &filter, page.limit, page.offset)
            .await
    }
}

/// Ноль затронутых строк: «удалена» или конфликт версий, если позиция есть, иначе «не найдена».
async fn check_affected(conn: &impl ConnectionTrait, rows: u64, id: i64) -> Result<(), CoreError> {
    if rows > 0 {
        return Ok(());
    }
    let m = load(conn, id).await?;
    if m.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Err(CoreError::Conflict {
        entity: ENTITY,
        id,
        current_version: m.version,
    })
}

#[cfg(test)]
mod tests {
    use super::item_number;

    #[test]
    fn only_a_whole_number_is_an_item_number() {
        assert_eq!(item_number(" 41 "), Some(41));
        assert_eq!(item_number("0041"), Some(41));
        for query in [
            "",
            " ",
            "41a",
            "4 1",
            "-41",
            "+41",
            "41.0",
            "99999999999999999999",
        ] {
            assert_eq!(item_number(query), None, "{query:?}");
        }
    }
}
