//! Данные, общие для всех строк одного прайса. Списки IN ограничены, для совпадений
//! с неуникальным именем собираем только счётчик, отпечаток и пять примеров.
use std::collections::{HashMap, HashSet};

use mw_db::entity::{service_point, stock_category, stock_item, stock_offer};
use mw_domain::permission::Permission::{StockDelete, StockEdit};
use mw_domain::search::normalize_search;
use mw_domain::validation::FieldError;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Select,
};
use sha2::{Digest, Sha256};

use super::{
    StockLoadCategoryChoice as Category, StockLoadInput, StockLoadItemChoice as Item,
    StockLoadItemMatch, StockLoadItemMatches, StockLoadOfferMatch, StockLoadOfferMatches,
};
use crate::stock::catalog::{self, OfferKey};
use crate::stock::{StockOffer, display_name};
use crate::{Actor, CoreError};

const CHUNK: usize = 500;
const EXAMPLES: usize = 5;

#[derive(Default)]
pub(super) struct Matches {
    pub offers: HashMap<OfferKey, StockOffer>,
    pub similar: HashMap<String, StockLoadOfferMatches>,
    pub items: HashMap<String, ItemGroup>,
    pub targets: HashMap<i64, StockLoadItemMatch>,
    pub categories: Categories,
    pub point: Option<service_point::Model>,
}

#[derive(Default)]
pub(super) struct ItemGroup {
    pub summary: StockLoadItemMatches,
    pub digest: Sha256,
}

fn example(item: &stock_item::Model) -> StockLoadItemMatch {
    StockLoadItemMatch {
        id: item.id,
        version: item.version,
        display_name: display_name(item),
        model: item.model.clone(),
        color: item.color.clone(),
        deleted: item.deleted_at.is_some(),
    }
}

fn visible(actor: &Actor) -> Select<stock_item::Entity> {
    let items = stock_item::Entity::find();
    if actor.permissions().contains(StockDelete) {
        items
    } else {
        items.filter(stock_item::Column::DeletedAt.is_null())
    }
}

impl Matches {
    pub(super) async fn load(
        conn: &impl ConnectionTrait,
        actor: &Actor,
        input: &StockLoadInput,
        keys: &[Option<OfferKey>],
    ) -> Result<Self, CoreError> {
        let mut result = Self::default();
        let options = &input.options;
        let supplier = normalize_search(if options.catalog {
            &options.supplier
        } else {
            ""
        });
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for (row, key) in input.rows.iter().zip(keys) {
            if key.is_none() {
                continue;
            }
            names.insert(normalize_search(&row.name));
            if options.catalog
                && options.stock
                && actor.permissions().contains(StockEdit)
                && let Some(Item::Link(target)) = row.choice.as_ref().map(|c| c.stock)
            {
                ids.insert(target.id);
            }
        }
        if options.catalog {
            let mut found = Vec::new();
            // По одному точному ключу в БД не более одной строки, включая скрытые.
            for kind in ["sku", "name"] {
                let values: Vec<_> = keys
                    .iter()
                    .flatten()
                    .filter(|k| k.identity_kind == kind)
                    .map(|k| k.identity_key.as_str())
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();
                for chunk in values.chunks(CHUNK) {
                    use stock_offer::Column as C;
                    let offers = stock_offer::Entity::find()
                        .filter(C::SupplierKey.eq(&supplier))
                        .filter(C::IdentityKind.eq(kind))
                        .filter(C::IdentityKey.is_in(chunk.iter().copied()))
                        .all(conn)
                        .await?;
                    ids.extend(
                        offers
                            .iter()
                            .filter(|o| !o.hidden)
                            .filter_map(|o| o.stock_item_id),
                    );
                    found.extend(offers);
                }
            }
            let ids: Vec<_> = ids.into_iter().collect();
            let mut targets = HashMap::new();
            for chunk in ids.chunks(CHUNK) {
                for item in visible(actor)
                    .filter(stock_item::Column::Id.is_in(chunk.iter().copied()))
                    .all(conn)
                    .await?
                {
                    if item.deleted_at.is_none() {
                        result.targets.insert(item.id, example(&item));
                    }
                    targets.insert(item.id, item);
                }
            }
            for o in found {
                let key = catalog::identity(&o.supplier, &o.sku, &o.name);
                let target = o.stock_item_id.and_then(|id| targets.get(&id));
                if !o.hidden {
                    names.insert(o.name_key.clone());
                }
                result
                    .offers
                    .insert(key, catalog::read::offer(actor, o, target));
            }
            let alternatives: HashSet<_> = input
                .rows
                .iter()
                .zip(keys)
                .filter(|(_, key)| key.as_ref().is_some_and(|k| !result.offers.contains_key(k)))
                .map(|(row, _)| normalize_search(&row.name))
                .collect();
            result.load_similar(conn, &supplier, alternatives).await?;
        }
        if options.stock {
            result.load_items(conn, actor, names).await?;
            result.categories = Categories::load(conn).await?;
            if let Some(id) = options.service_point_id.filter(|&id| id != 0) {
                result.point = service_point::Entity::find_by_id(id).one(conn).await?;
            }
        }
        Ok(result)
    }

    async fn load_similar(
        &mut self,
        conn: &impl ConnectionTrait,
        supplier: &str,
        names: HashSet<String>,
    ) -> Result<(), CoreError> {
        use stock_offer::Column as C;
        let names: Vec<_> = names.into_iter().collect();
        for chunk in names.chunks(CHUNK) {
            let mut after = None;
            loop {
                let mut query = stock_offer::Entity::find()
                    .select_only()
                    .columns([C::Id, C::NameKey, C::Name, C::Sku])
                    .filter(C::SupplierKey.eq(supplier))
                    .filter(C::Hidden.eq(false))
                    .filter(C::NameKey.is_in(chunk.iter().cloned()));
                if let Some(id) = after {
                    query = query.filter(C::Id.gt(id));
                }
                let page = query
                    .order_by_asc(C::Id)
                    .limit(CHUNK as u64)
                    .into_tuple::<(i64, String, String, String)>()
                    .all(conn)
                    .await?;
                let done = page.len() < CHUNK;
                for (id, key, name, sku) in page {
                    after = Some(id);
                    let group = self.similar.entry(key).or_default();
                    group.total += 1;
                    if group.examples.len() < EXAMPLES {
                        group.examples.push(StockLoadOfferMatch { id, name, sku });
                    }
                }
                if done {
                    break;
                }
            }
        }
        Ok(())
    }

    async fn load_items(
        &mut self,
        conn: &impl ConnectionTrait,
        actor: &Actor,
        names: HashSet<String>,
    ) -> Result<(), CoreError> {
        use stock_item::Column as C;
        let names: Vec<_> = names.into_iter().collect();
        for chunk in names.chunks(CHUNK) {
            let mut after = None;
            loop {
                let mut query = visible(actor).filter(C::NameKey.is_in(chunk.iter().cloned()));
                if let Some(id) = after {
                    query = query.filter(C::Id.gt(id));
                }
                let page = query
                    .order_by_asc(C::Id)
                    .limit(CHUNK as u64)
                    .all(conn)
                    .await?;
                let done = page.len() < CHUNK;
                for item in page {
                    after = Some(item.id);
                    let group = self.items.entry(item.name_key.clone()).or_default();
                    group.digest.update(item.id.to_be_bytes());
                    group.digest.update(item.version.to_be_bytes());
                    group.digest.update([u8::from(item.deleted_at.is_some())]);
                    group.summary.total += 1;
                    if group.summary.examples.len() < EXAMPLES {
                        group.summary.examples.push(example(&item));
                    }
                }
                if done {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// Отпечаток пути включает все версии предков. Перемещение другой ветки на него не влияет.
#[derive(Default)]
pub(super) struct Categories {
    children: HashMap<(Option<i64>, String), i64>,
    leaves: HashMap<String, Option<i64>>,
    pub paths: HashMap<i64, [u8; 32]>,
}

impl Categories {
    async fn load(conn: &impl ConnectionTrait) -> Result<Self, CoreError> {
        let mut tree = Self::default();
        let mut by_parent = HashMap::<_, Vec<_>>::new();
        for node in stock_category::Entity::find().all(conn).await? {
            by_parent.entry(node.parent_id).or_default().push(node);
        }
        // Итеративный обход от корней. Узлы из повреждённых циклов не участвуют в выборе.
        let mut pending = vec![(None, [0u8; 32])];
        while let Some((parent, digest)) = pending.pop() {
            for node in by_parent.remove(&parent).into_iter().flatten() {
                let key = normalize_search(&node.name);
                tree.children.insert((parent, key.clone()), node.id);
                tree.leaves
                    .entry(key)
                    .and_modify(|id| *id = None)
                    .or_insert(Some(node.id));
                let mut hash = Sha256::new();
                hash.update(digest);
                hash.update(node.id.to_be_bytes());
                hash.update(node.version.to_be_bytes());
                hash.update(node.name.as_bytes());
                let path = hash.finalize().into();
                tree.paths.insert(node.id, path);
                pending.push((Some(node.id), path));
            }
        }
        Ok(tree)
    }

    pub fn resolve(
        &self,
        choice: Category,
        path: &str,
        fallback: Option<i64>,
    ) -> Result<Category, FieldError> {
        let unknown = || {
            FieldError::with_message(
                "category_path",
                "unknown",
                "Выберите существующую категорию или оставьте позицию без категории",
            )
        };
        let id = match choice {
            Category::None => None,
            Category::Id(id) => Some(id),
            Category::Auto if path.is_empty() => fallback,
            Category::Auto if path.contains('›') => {
                let mut parent = None;
                for name in path.split('›') {
                    parent = Some(
                        *self
                            .children
                            .get(&(parent, normalize_search(name)))
                            .ok_or_else(unknown)?,
                    );
                }
                parent
            }
            Category::Auto => {
                let unique = self
                    .leaves
                    .get(&normalize_search(path))
                    .ok_or_else(unknown)?;
                Some(unique.ok_or_else(|| {
                    FieldError::with_message(
                        "category_path",
                        "ambiguous",
                        "Есть несколько категорий с таким названием. Выберите нужную ветку",
                    )
                })?)
            }
        };
        match id {
            None => Ok(Category::None),
            Some(id) if self.paths.contains_key(&id) => Ok(Category::Id(id)),
            Some(_) => Err(FieldError::with_message(
                "category_id",
                "invalid",
                "Категория не найдена. Выберите другую",
            )),
        }
    }
}
