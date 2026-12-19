use std::collections::{HashMap, HashSet};

use mw_db::entity::{stock_item, stock_offer, stock_offer::Column as C};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::search::{like_contains, normalize_search};
use sea_orm::sea_query::{Condition, Expr, ExprTrait, LikeExpr, Order, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, QueryTrait, Select, StatementBuilder,
};

use super::{StockOffer, StockOfferLinkState, StockOfferPage, StockOfferQuery, validate_text};
use crate::core::read_snapshot;
use crate::page::validate_page;
use crate::sql::text_sort;
use crate::{Actor, Core, CoreError};

fn visible_items(actor: &Actor) -> Select<stock_item::Entity> {
    let items = stock_item::Entity::find();
    if actor.permissions().contains(Permission::StockDelete) {
        items
    } else {
        items.filter(stock_item::Column::DeletedAt.is_null())
    }
}

pub(super) async fn target(
    conn: &impl ConnectionTrait,
    actor: &Actor,
    id: Option<i64>,
) -> Result<Option<stock_item::Model>, CoreError> {
    let Some(id) = id else { return Ok(None) };
    Ok(visible_items(actor)
        .filter(stock_item::Column::Id.eq(id))
        .one(conn)
        .await?)
}

/// Все пути чтения, включая ответ на правку, скрывают недоступную цель целиком.
pub(in crate::stock) fn offer(
    actor: &Actor,
    row: stock_offer::Model,
    item: Option<&stock_item::Model>,
) -> StockOffer {
    let link = match item.filter(|m| Some(m.id) == row.stock_item_id) {
        None if row.stock_item_id.is_none() => StockOfferLinkState::Free,
        Some(m) if m.deleted_at.is_none() => StockOfferLinkState::Live {
            id: m.id,
            version: m.version,
            display_name: super::super::display_name(m),
        },
        Some(m) if actor.permissions().contains(Permission::StockDelete) => {
            StockOfferLinkState::Deleted { id: m.id }
        }
        _ => StockOfferLinkState::Unavailable,
    };
    StockOffer {
        id: row.id,
        supplier: row.supplier,
        sku: row.sku,
        name: row.name,
        category_path: row.category_path,
        part_type: row.part_type,
        device_type: row.device_type,
        brand: row.brand,
        model: row.model,
        color: row.color,
        price: row.price.map(Money::from_kopecks),
        link,
        hidden: row.hidden,
        version: row.version,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn filtered(actor: &Actor, q: &StockOfferQuery) -> Select<stock_offer::Entity> {
    let mut rows = stock_offer::Entity::find();
    if let Some(supplier) = &q.supplier {
        rows = rows.filter(C::SupplierKey.eq(normalize_search(supplier)));
    }
    if let Some(hidden) = q
        .hidden
        .or_else(|| q.stock_item_id.is_none().then_some(false))
    {
        rows = rows.filter(C::Hidden.eq(hidden));
    }
    if let Some(linked) = q.linked {
        rows = rows.filter(if linked {
            C::StockItemId.is_not_null()
        } else {
            C::StockItemId.is_null()
        });
    }
    if let Some(id) = q.stock_item_id {
        // Скрытая позиция не должна влиять даже на total при подборе номера.
        let ids = visible_items(actor)
            .select_only()
            .column(stock_item::Column::Id)
            .filter(stock_item::Column::Id.eq(id));
        rows = rows.filter(C::StockItemId.in_subquery(ids.into_query()));
    }

    let code = q.query.trim();
    if !code.is_empty() {
        // Поиск по словам без телефонных преобразований search_tokens.
        let normalized = normalize_search(code);
        let mut words = Condition::all();
        for word in normalized.split_whitespace() {
            words = words.add(
                Expr::col(C::SearchText).like(LikeExpr::new(like_contains(word)).escape('\\')),
            );
        }
        let exact = C::Sku.eq(code);
        let by_name = Condition::all()
            .add(C::Sku.eq(""))
            .add(C::NameKey.eq(normalized));
        // При коллизии в рамках одного поставщика оба точных ключа попадают в первые две строки.
        let priority: Expr = Expr::case(exact.clone(), 0)
            .case(by_name, 1)
            .finally(2)
            .into();
        rows = rows
            .filter(Condition::any().add(exact).add(words))
            .order_by_asc(priority);
    }
    rows
}

impl Core {
    /// Список, количество и доступность связанных позиций относятся к одному снимку.
    pub async fn stock_offers(
        &self,
        actor: &Actor,
        q: StockOfferQuery,
    ) -> Result<StockOfferPage, CoreError> {
        actor.require(Permission::StockView)?;
        validate_page(q.limit, q.offset)?;
        // Проверяем до построения SQL, чтобы вставленный прайс не создал тысячи LIKE.
        let mut errors = Vec::new();
        validate_text(&mut errors, "query", &q.query);
        if let Some(supplier) = &q.supplier {
            validate_text(&mut errors, "supplier", supplier);
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }
        let tx = read_snapshot(&self.db).await?;
        let rows = filtered(actor, &q);
        let total = rows.clone().count(&tx).await?;
        let page = rows
            .order_by_asc(text_sort(tx.get_database_backend(), C::NameKey.into_expr()))
            .order_by_asc(C::Id)
            .limit(q.limit)
            .offset(q.offset)
            .all(&tx)
            .await?;
        let ids: HashSet<i64> = page.iter().filter_map(|row| row.stock_item_id).collect();
        let mut targets = HashMap::new();
        if !ids.is_empty() {
            for item in visible_items(actor)
                .filter(stock_item::Column::Id.is_in(ids))
                .all(&tx)
                .await?
            {
                targets.insert(item.id, item);
            }
        }
        tx.commit().await?;
        let items = page
            .into_iter()
            .map(|row| {
                let item = row.stock_item_id.and_then(|id| targets.get(&id));
                offer(actor, row, item)
            })
            .collect();
        Ok(StockOfferPage { items, total })
    }

    /// Для каждого непустого ключа берём написание последнего изменённого предложения.
    pub async fn stock_suppliers(&self, actor: &Actor) -> Result<Vec<String>, CoreError> {
        actor.require(Permission::StockView)?;
        let backend = self.db.get_database_backend();
        let mut ranked = Query::select();
        ranked
            .columns([C::SupplierKey, C::Supplier])
            .expr_as(
                Expr::cust("ROW_NUMBER() OVER (PARTITION BY supplier_key ORDER BY updated_at DESC, id DESC)"),
                "position",
            )
            .from(stock_offer::Entity)
            .and_where(C::SupplierKey.ne(""));
        let mut names = Query::select();
        names
            .column(C::Supplier)
            .from_subquery(ranked, "ranked")
            .and_where(Expr::col("position").eq(1))
            .order_by_expr(text_sort(backend, Expr::col(C::SupplierKey)), Order::Asc);
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(&names, &backend))
            .await?;
        rows.into_iter()
            .map(|row| Ok(row.try_get_by_index(0)?))
            .collect()
    }
}
