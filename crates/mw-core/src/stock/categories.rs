//! Независимая от справочников и шкафов иерархия категорий склада.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use mw_db::entity::{stock_category as category, stock_item};
use mw_domain::permission::Permission;
use mw_domain::search::normalize_search;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{
    CommonTableExpression, Expr, ExprTrait, Query, SelectStatement, UnionType, WithClause,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, SelectExt, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

const ENTITY: &str = "категория склада";

/// Категория склада. Вложенность задаётся ссылкой на родителя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockCategory {
    pub id: i64,
    /// Для верхнего уровня — `null`.
    #[schema(required = true)]
    pub parent_id: Option<i64>,
    pub name: String,
    pub version: i64,
    /// Число неудалённых позиций, включая все подкатегории, независимо от остатка.
    pub positions: u64,
}

/// Категории и счётчики всего склада, независимо от текущей страницы и поиска.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockCategories {
    pub categories: Vec<StockCategory>,
    pub total: u64,
    pub uncategorized: u64,
}

/// Новая категория. Названия внутри одного уровня должны различаться.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewStockCategory {
    pub parent_id: Option<i64>,
    /// От 1 до 100 знаков.
    pub name: String,
}

/// Правка названия и положения категории без изменения карточек и мест хранения.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockCategoryPatch {
    /// Явный `null` переносит ветку на верхний уровень.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub parent_id: Option<Option<i64>>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub name: Option<String>,
}

fn to_category(m: category::Model, positions: u64) -> StockCategory {
    StockCategory {
        id: m.id,
        parent_id: m.parent_id,
        name: m.name,
        version: m.version,
        positions,
    }
}

/// Подзапрос на всю ветку. Один параметр при любой глубине и количестве потомков.
/// UNION отбрасывает уже посещённые номера даже в случае повреждения данных.
pub(super) fn branch_ids(id: i64) -> SelectStatement {
    use category::{Column, Entity};
    let children = Query::select()
        .column((Entity, Column::Id))
        .from(Entity)
        .inner_join(
            "branch",
            Expr::col((Entity, Column::ParentId)).equals(("branch", Column::Id)),
        )
        .to_owned();
    let branch = Query::select()
        .column(Column::Id)
        .from(Entity)
        .and_where(Expr::col(Column::Id).eq(id))
        .union(UnionType::Distinct, children)
        .to_owned();
    let cte = CommonTableExpression::new()
        .table_name("branch")
        .column(Column::Id)
        .query(branch)
        .to_owned();
    Query::select()
        .column(Column::Id)
        .from("branch")
        .with_cte(WithClause::new().recursive(true).cte(cte).to_owned())
        .to_owned()
}

pub(super) async fn check_category(
    conn: &impl ConnectionTrait,
    id: Option<i64>,
) -> Result<(), CoreError> {
    if let Some(id) = id
        && !category::Entity::find_by_id(id).exists(conn).await?
    {
        return Err(CoreError::Validation(vec![FieldError::with_message(
            "category_id",
            "invalid",
            "Категория склада не найдена. Выберите другую категорию",
        )]));
    }
    Ok(())
}

async fn load(tx: &DatabaseTransaction, id: i64) -> Result<category::Model, CoreError> {
    category::Entity::find_by_id(id)
        .one(tx)
        .await?
        .ok_or(CoreError::NotFound { entity: ENTITY, id })
}

fn check_version(row: &category::Model, version: i64) -> Result<(), CoreError> {
    if row.version != version {
        return Err(CoreError::Conflict {
            entity: ENTITY,
            id: row.id,
            current_version: row.version,
        });
    }
    Ok(())
}

/// Общие правила для диалога категории и предварительного распределения.
pub(super) fn validate_name(name: &str) -> Result<(), FieldError> {
    if name.is_empty() {
        return Err(FieldError::new("name", "required"));
    }
    if name.chars().count() > 100 {
        return Err(FieldError::new("name", "too_long"));
    }
    if name.chars().any(char::is_control) {
        return Err(FieldError::new("name", "invalid"));
    }
    Ok(())
}

/// Все проверки находятся под блокировкой единственного писателя, в том числе
/// сверка нормализованных имён у одного родителя (также в корне).
async fn validate(
    tx: &DatabaseTransaction,
    name: &str,
    parent_id: Option<i64>,
    own_id: Option<i64>,
) -> Result<(), CoreError> {
    let error = |field: &str, code: &str| CoreError::Validation(vec![FieldError::new(field, code)]);
    validate_name(name).map_err(|e| CoreError::Validation(vec![e]))?;
    let siblings = match parent_id {
        Some(parent) => {
            if !category::Entity::find_by_id(parent).exists(tx).await? {
                return Err(error("parent_id", "invalid"));
            }
            if let Some(id) = own_id
                && category::Entity::find_by_id(parent)
                    .filter(category::Column::Id.in_subquery(branch_ids(id)))
                    .exists(tx)
                    .await?
            {
                return Err(CoreError::Validation(vec![FieldError::with_message(
                    "parent_id",
                    "cycle",
                    "Категорию нельзя поместить в себя или в собственную подкатегорию",
                )]));
            }
            category::Column::ParentId.eq(parent)
        }
        None => category::Column::ParentId.is_null(),
    };
    let normalized = normalize_search(name);
    let rows = category::Entity::find().filter(siblings).all(tx).await?;
    if rows
        .iter()
        .any(|r| Some(r.id) != own_id && normalize_search(&r.name) == normalized)
    {
        return Err(error("name", "duplicate"));
    }
    Ok(())
}

async fn positions(conn: &impl ConnectionTrait, id: i64) -> Result<u64, CoreError> {
    Ok(stock_item::Entity::find()
        .filter(stock_item::Column::DeletedAt.is_null())
        .filter(stock_item::Column::CategoryId.in_subquery(branch_ids(id)))
        .count(conn)
        .await?)
}

/// Вызывается после проверки имени и родителя под блокировкой записи.
/// При распределении для проверки уникальности уже собран индекс всех веток.
pub(super) async fn insert_validated(
    tx: &DatabaseTransaction,
    actor: &Actor,
    now: NaiveDateTime,
    new: NewStockCategory,
) -> Result<StockCategory, CoreError> {
    let row = category::ActiveModel {
        parent_id: Set(new.parent_id),
        name: Set(new.name),
        version: Set(1),
        ..Default::default()
    }
    .insert(tx)
    .await?;
    write_audit(
        tx,
        now,
        actor,
        NewAuditEntry {
            action: "stock_category.created",
            order_id: None,
            client_id: None,
            stock_item_id: None,
            summary: format!("Добавлена категория склада «{}»", row.name),
            details: Some(json!({ "id": row.id, "parent_id": row.parent_id, "name": row.name })),
        },
    )
    .await?;
    Ok(to_category(row, 0))
}

impl Core {
    /// Для счётчиков читаем только сгруппированные количества, не все позиции.
    pub async fn stock_categories(&self, actor: &Actor) -> Result<StockCategories, CoreError> {
        actor.require(Permission::StockView)?;
        let rows = category::Entity::find()
            .order_by_asc(category::Column::Id)
            .all(&self.db)
            .await?;
        let counts = stock_item::Entity::find()
            .select_only()
            .column(stock_item::Column::CategoryId)
            .expr_as(Expr::col(stock_item::Column::Id).count(), "n")
            .filter(stock_item::Column::DeletedAt.is_null())
            .group_by(stock_item::Column::CategoryId)
            .into_tuple::<(Option<i64>, i64)>()
            .all(&self.db)
            .await?;
        let mut totals: HashMap<_, _> = counts.into_iter().map(|(id, n)| (id, n as u64)).collect();
        let total = totals.values().sum();
        let uncategorized = totals.remove(&None).unwrap_or_default();

        // Родитель может иметь больший номер, чем потомки. Обходим дерево от корней
        // без рекурсии, затем поднимаем счётчики с листьев за один обратный проход.
        let mut children: HashMap<Option<i64>, Vec<usize>> = HashMap::new();
        for (index, row) in rows.iter().enumerate() {
            children.entry(row.parent_id).or_default().push(index);
        }
        let mut order = children.remove(&None).unwrap_or_default();
        let mut i = 0;
        while i < order.len() {
            let id = rows[order[i]].id;
            if let Some(mut sub) = children.remove(&Some(id)) {
                order.append(&mut sub);
            }
            i += 1;
        }
        for index in order.into_iter().rev() {
            let row = &rows[index];
            let n = totals.get(&Some(row.id)).copied().unwrap_or_default();
            *totals.entry(row.parent_id).or_default() += n;
        }
        let categories = rows
            .into_iter()
            .map(|r| {
                let n = totals.remove(&Some(r.id)).unwrap_or_default();
                to_category(r, n)
            })
            .collect();
        Ok(StockCategories {
            categories,
            total,
            uncategorized,
        })
    }

    /// Создать категорию на верхнем уровне или в существующей ветке.
    pub async fn create_stock_category(
        &self,
        actor: &Actor,
        new: NewStockCategory,
    ) -> Result<StockCategory, CoreError> {
        actor.require(Permission::StockView)?;
        actor.require(Permission::StockEdit)?;
        let tx = self.begin_write().await?;
        let name = new.name.trim().to_owned();
        validate(&tx, &name, new.parent_id, None).await?;
        let result =
            insert_validated(&tx, actor, self.now(), NewStockCategory { name, ..new }).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(result)
    }

    /// Переименовать или перенести ветку целиком, не меняя привязок позиций.
    pub async fn update_stock_category(
        &self,
        actor: &Actor,
        id: i64,
        version: i64,
        patch: StockCategoryPatch,
    ) -> Result<StockCategory, CoreError> {
        actor.require(Permission::StockView)?;
        actor.require(Permission::StockEdit)?;
        let tx = self.begin_write().await?;
        let current = load(&tx, id).await?;
        let name = patch.name.as_deref().unwrap_or(&current.name).trim();
        let parent = patch.parent_id.unwrap_or(current.parent_id);
        if name == current.name && parent == current.parent_id {
            return Ok(to_category(current, positions(&tx, id).await?));
        }
        check_version(&current, version)?;
        validate(&tx, name, parent, Some(id)).await?;
        let row = category::ActiveModel {
            id: Set(id),
            name: Set(name.to_owned()),
            parent_id: Set(parent),
            version: Set(version + 1),
        }
        .update(&tx)
        .await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "stock_category.updated",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Изменена категория склада «{}»", row.name),
                details: Some(json!({
                    "id": id,
                    "was": { "parent_id": current.parent_id, "name": current.name },
                    "became": { "parent_id": row.parent_id, "name": row.name },
                })),
            },
        )
        .await?;
        let result = to_category(row, positions(&tx, id).await?);
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(result)
    }

    /// Удаляются только пустые категории. Удалённые позиции не препятствуют
    /// этому и после восстановления будут отображаться в «Без категории».
    pub async fn delete_stock_category(
        &self,
        actor: &Actor,
        id: i64,
        version: i64,
    ) -> Result<(), CoreError> {
        actor.require(Permission::StockView)?;
        actor.require(Permission::StockEdit)?;
        let tx = self.begin_write().await?;
        let row = load(&tx, id).await?;
        check_version(&row, version)?;
        if category::Entity::find()
            .filter(category::Column::ParentId.eq(id))
            .exists(&tx)
            .await?
        {
            return Err(CoreError::InUse(
                "Сначала переместите или удалите подкатегории".into(),
            ));
        }
        if stock_item::Entity::find()
            .filter(stock_item::Column::CategoryId.eq(id))
            .filter(stock_item::Column::DeletedAt.is_null())
            .exists(&tx)
            .await?
        {
            return Err(CoreError::InUse(
                "Сначала переместите позиции из этой категории".into(),
            ));
        }
        category::Entity::delete_by_id(id).exec(&tx).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "stock_category.deleted",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Удалена категория склада «{}»", row.name),
                details: Some(json!({ "id": id, "parent_id": row.parent_id, "name": row.name })),
            },
        )
        .await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(())
    }
}
