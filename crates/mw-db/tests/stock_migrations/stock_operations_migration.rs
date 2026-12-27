//! При обновлении старая цена и остаток не создают фиктивную оплату.
#![allow(clippy::unwrap_used)]
use mw_db::entity::{cash_entry, stock_item, stock_operation};
use mw_db::testing::all_backends_up_to;
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait};

#[tokio::test]
async fn old_stock_does_not_generate_money_or_losses() -> Result<(), sea_orm::DbErr> {
    for (backend, db) in all_backends_up_to(49).await {
        db.execute_unprepared("INSERT INTO stock_items (id, name, price, quantity, created_at, updated_at) VALUES (6,'Модуль', 150000, 2, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)").await?;
        mw_db::migrate(&db).await?;
        mw_db::migrate(&db).await?;
        let item = stock_item::Entity::find_by_id(6).one(&db).await?.unwrap();
        assert_eq!((item.quantity, item.price), (2, 150000), "{backend}");
        assert_eq!(
            stock_operation::Entity::find().count(&db).await?,
            0,
            "{backend}"
        );
        assert_eq!(cash_entry::Entity::find().count(&db).await?, 0, "{backend}");
        mw_db::transfer::check_schema(&db).await?;
    }
    Ok(())
}
