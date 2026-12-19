//! Синтетические строки справочника для проверки переноса, копий и замены базы.
use mw_core::{Core, CoreError, NewStockItem};
use mw_db::entity::{stock_entry_request, stock_offer};
use mw_domain::money::Money;
use mw_domain::search::{index_text, normalize_search};
use sea_orm::{ActiveModelTrait, Set};

pub async fn item(core: &Core) -> Result<i64, CoreError> {
    let new = NewStockItem {
        name: "Плата".into(),
        ..Default::default()
    };
    Ok(core.create_stock_item(&super::admin(), new).await?.id)
}

pub async fn offer(
    core: &Core,
    supplier: &str,
    item: Option<i64>,
    hidden: bool,
) -> Result<stock_offer::Model, CoreError> {
    let now = core.now();
    Ok(stock_offer::ActiveModel {
        supplier: Set(supplier.into()),
        supplier_key: Set(normalize_search(supplier)),
        sku: Set("0012".into()),
        identity_kind: Set("sku".into()),
        identity_key: Set("0012".into()),
        name: Set("Плата".into()),
        name_key: Set("плата".into()),
        category_path: Set("Комплектующие / Платы".into()),
        search_text: Set(index_text(&[supplier, "0012", "Плата"])),
        price: Set(Some(Money::from_rubles(1250).kopecks())),
        stock_item_id: Set(item),
        hidden: Set(hidden),
        version: Set(3),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(core.db())
    .await?)
}

pub async fn request(
    core: &Core,
    user_id: Option<i64>,
    item_id: i64,
) -> Result<stock_entry_request::Model, CoreError> {
    Ok(stock_entry_request::ActiveModel {
        request_key: Set("create-board".into()),
        kind: Set("entry".into()),
        user_id: Set(user_id),
        fingerprint: Set("abc".into()),
        result_json: Set(serde_json::json!({"id": item_id}).to_string()),
        created_at: Set(core.now()),
    }
    .insert(core.db())
    .await?)
}
