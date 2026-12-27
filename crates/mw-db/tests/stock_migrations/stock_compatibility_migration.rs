//! Обновление склада с прежними позициями и проверка ссылок на них.
#![allow(clippy::unwrap_used)]
use crate::common::assert_constraint;
use mw_db::entity::stock_item;
use mw_db::testing::all_backends_up_to;
use sea_orm::{ConnectionTrait, EntityTrait};
use sqlx::error::ErrorKind::ForeignKeyViolation;

#[tokio::test]
async fn existing_items_keep_their_device_and_pairs_require_an_item() {
    for (backend, db) in all_backends_up_to(45).await {
        db.execute_unprepared("INSERT INTO stock_items (id, brand, model, quantity, created_at, updated_at) VALUES (9, 'Samsung','A505', 3, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)").await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let item = stock_item::Entity::find_by_id(9)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (item.brand.as_str(), item.model.as_str(), item.quantity),
            ("Samsung", "A505", 3),
            "{backend}"
        );
        let insert = |id| {
            format!(
                "INSERT INTO stock_compatibility (stock_item_id, ordinal, brand, model, brand_key, model_key) VALUES ({id}, 0, 'Honor', 'X9', 'honor', 'x9')"
            )
        };
        db.execute_unprepared(&insert(9)).await.unwrap();
        assert_constraint(
            backend,
            ForeignKeyViolation,
            db.execute_unprepared(&insert(10)).await,
        );
        // Старая база могла хранить длинную модель при коротком ручном наименовании.
        // Уникальные фрагменты не дают PostgreSQL сжать строку до размера страницы индекса.
        let model = (0u32..1500)
            .map(|i| format!("{:08x}", i.wrapping_mul(2654435761)))
            .collect::<String>();
        db.execute_unprepared(&format!("UPDATE stock_items SET name='Плата', name_key='плата', model='{model}', model_key='{model}' WHERE id=9")).await.unwrap();
    }
}
