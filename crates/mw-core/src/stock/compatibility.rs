//! Дополнительные устройства позиции. В поиске оба ключа должны принадлежать одной паре.
use super::{MAX_TEXT_CHARS, StockCompatibleDevice, StockFilter};
use crate::sql::text_sort;
use crate::{Actor, Core, CoreError};
use mw_db::entity::{stock_compatibility as device, stock_item};
use mw_domain::permission::Permission;
use mw_domain::search::{like_contains, normalize_search};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Condition, Expr, ExprTrait, Func, LikeExpr, Order, Query, UnionType};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, QueryTrait,
    Set, StatementBuilder,
};
use std::collections::{HashMap, HashSet};

const MAX_PAIRS: usize = 200;

impl Core {
    /// Бренды неудалённых позиций или модели одного бренда, включая дополнительные пары.
    pub async fn stock_device_values(
        &self,
        actor: &Actor,
        query: &str,
        brand: Option<&str>,
    ) -> Result<Vec<String>, CoreError> {
        use device::Column as D;
        use stock_item::Column as C;
        actor.require(Permission::StockView)?;
        super::validate_search_text(&[("query", query), ("brand", brand.unwrap_or_default())])?;
        let backend = self.db.get_database_backend();
        let mut devices = Query::select();
        devices
            .columns([C::BrandKey, C::Brand, C::ModelKey, C::Model])
            .from(stock_item::Entity)
            .and_where(C::DeletedAt.is_null());
        let mut extra = Query::select();
        extra
            .columns([D::BrandKey, D::Brand, D::ModelKey, D::Model].map(|c| (device::Entity, c)))
            .from(device::Entity)
            .inner_join(
                stock_item::Entity,
                Expr::col((device::Entity, D::StockItemId)).equals((stock_item::Entity, C::Id)),
            )
            .and_where(C::DeletedAt.is_null());
        devices.union(UnionType::All, extra);

        let mut values = Query::select();
        let brand_key = normalize_search(brand.unwrap_or_default());
        let (key, value) = if brand_key.is_empty() {
            (C::BrandKey, C::Brand)
        } else {
            values.and_where(Expr::col(C::BrandKey).eq(brand_key));
            (C::ModelKey, C::Model)
        };
        let wanted = normalize_search(query);
        if !wanted.is_empty() {
            values
                .and_where(Expr::col(key).like(LikeExpr::new(like_contains(&wanted)).escape('\\')));
        }
        // Одно написание на ключ и одинаковый порядок на обеих СУБД.
        values
            .expr(Func::min(text_sort(backend, Expr::col(value))))
            .from_subquery(devices, "devices")
            .and_where(Expr::col(key).ne(""))
            .group_by_col(key)
            .order_by_expr(text_sort(backend, Expr::col(key)), Order::Asc)
            .limit(20);
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(&values, &backend))
            .await?;
        rows.into_iter()
            .map(|row| Ok(row.try_get_by_index(0)?))
            .collect()
    }
}

pub(super) fn clean(
    item: &stock_item::Model,
    devices: &[StockCompatibleDevice],
) -> Result<Vec<StockCompatibleDevice>, CoreError> {
    let error = |code: &str, message: &'static str| {
        CoreError::Validation(vec![FieldError::with_message(
            "compatibility",
            code,
            message,
        )])
    };
    let mut keys = HashSet::from([(normalize_search(&item.brand), normalize_search(&item.model))]);
    let mut result = Vec::new();
    for d in devices {
        let brand = d.brand.trim();
        let model = d.model.trim();
        if brand.is_empty() || model.is_empty() {
            return Err(error(
                "required",
                "Для совместимого устройства укажите бренд и модель",
            ));
        }
        if brand.chars().count() > MAX_TEXT_CHARS || model.chars().count() > MAX_TEXT_CHARS {
            return Err(error(
                "too_long",
                "Бренд и модель должны содержать не более 200 знаков каждый",
            ));
        }
        if keys.insert((normalize_search(brand), normalize_search(model))) {
            if result.len() == MAX_PAIRS {
                return Err(error(
                    "too_many",
                    "Можно указать до 200 дополнительных устройств",
                ));
            }
            result.push(StockCompatibleDevice {
                brand: brand.to_owned(),
                model: model.to_owned(),
            });
        }
    }
    Ok(result)
}

/// Подзапрос возвращает только номера позиций: совпадение нескольких пар не умножает строки.
pub(super) fn condition(filter: &StockFilter) -> Condition {
    use device::Column as D;
    use stock_item::Column as C;
    if filter.brand.is_none() && filter.model.is_none() {
        return Condition::all();
    }
    let mut primary = Condition::all();
    let mut extra = device::Entity::find().select_only().column(D::StockItemId);
    if let Some(brand) = &filter.brand {
        let key = normalize_search(brand);
        primary = primary.add(C::BrandKey.eq(key.clone()));
        extra = extra.filter(D::BrandKey.eq(key));
    }
    if let Some(model) = &filter.model {
        let key = normalize_search(model);
        primary = primary.add(C::ModelKey.eq(key.clone()));
        extra = extra.filter(D::ModelKey.eq(key));
    }
    Condition::any()
        .add(primary)
        .add(C::Id.in_subquery(extra.into_query()))
}

pub(super) async fn load(
    conn: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<StockCompatibleDevice>>, CoreError> {
    use device::Column as D;
    let mut result = HashMap::<i64, Vec<StockCompatibleDevice>>::new();
    if !ids.is_empty() {
        let rows = device::Entity::find()
            .select_only()
            .columns([D::StockItemId, D::Brand, D::Model])
            .filter(D::StockItemId.is_in(ids.iter().copied()))
            .order_by_asc(D::StockItemId)
            .order_by_asc(D::Ordinal)
            .into_tuple::<(i64, String, String)>()
            .all(conn)
            .await?;
        for (id, brand, model) in rows {
            result
                .entry(id)
                .or_default()
                .push(StockCompatibleDevice { brand, model });
        }
    }
    Ok(result)
}

pub(super) async fn read(
    conn: &impl ConnectionTrait,
    id: i64,
) -> Result<Vec<StockCompatibleDevice>, CoreError> {
    Ok(load(conn, &[id]).await?.remove(&id).unwrap_or_default())
}

pub(super) async fn insert(
    conn: &impl ConnectionTrait,
    id: i64,
    devices: &[StockCompatibleDevice],
) -> Result<(), CoreError> {
    // По шесть параметров на строку, оставляем запас до ограничения SQLite.
    let mut ordinal = 0..;
    for batch in devices.chunks(100) {
        let rows = batch
            .iter()
            .zip(ordinal.by_ref())
            .map(|(d, ordinal)| device::ActiveModel {
                stock_item_id: Set(id),
                ordinal: Set(ordinal),
                brand: Set(d.brand.clone()),
                model: Set(d.model.clone()),
                brand_key: Set(normalize_search(&d.brand)),
                model_key: Set(normalize_search(&d.model)),
            });
        device::Entity::insert_many(rows)
            .exec_without_returning(conn)
            .await?;
    }
    Ok(())
}

pub(super) async fn replace(
    conn: &impl ConnectionTrait,
    id: i64,
    devices: &[StockCompatibleDevice],
) -> Result<(), CoreError> {
    device::Entity::delete_many()
        .filter(device::Column::StockItemId.eq(id))
        .exec(conn)
        .await?;
    insert(conn, id, devices).await
}
