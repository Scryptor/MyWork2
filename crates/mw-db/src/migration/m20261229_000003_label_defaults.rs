//! Включаем раздел для мастерских без настройки, сохраняя явный выбор и личные настройки.
use sea_orm_migration::prelude::*;

const ENABLED: &str = "thermal_labels_enabled";
const SCOPE: &str = "thermal_labels_scope";

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // В 3.1.0 замена базы через импорт стирала оба ключа, но оставляла
        // принтеры. Включение раздела не должно вернуть старый доступ к ним.
        let db = m.get_connection();
        let mut printers = Query::select();
        printers
            .column(Alias::new("id"))
            .from(Alias::new("label_printers"))
            .limit(1);
        let mut keys = Query::select();
        keys.column(Alias::new("key"))
            .from(Alias::new("settings"))
            .and_where(Expr::col(Alias::new("key")).is_in([ENABLED, SCOPE]));
        if db.query_one(&keys).await?.is_none() {
            if db.query_one(&printers).await?.is_some() {
                crate::transfer::reset_label_queue_in(db).await?;
            }
            // Отсутствие ключей само по себе не доказывает замену. Без записи
            // о полной замене с резервной копией макеты и историю сохраняем.
            let mut replaced = Query::select();
            replaced
                .column(Alias::new("id"))
                .from(Alias::new("legacy_imports"))
                .and_where(Expr::col(Alias::new("mode")).eq("replace"))
                .limit(1);
            if db.query_one(&replaced).await?.is_some() {
                crate::transfer::clear_replaced_label_content(db).await?;
            }
        }

        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| {
            DbErr::Migration("Не удалось создать идентификатор мастерской для этикеток".into())
        })?;
        let scope = serde_json::json!(hex::encode(bytes)).to_string();
        let mut insert = Query::insert();
        insert
            .into_table(Alias::new("settings"))
            .columns([Alias::new("key"), Alias::new("value")])
            .values([ENABLED.into(), "true".into()])
            .map_err(|e| DbErr::Migration(e.to_string()))?
            .values([SCOPE.into(), scope.into()])
            .map_err(|e| DbErr::Migration(e.to_string()))?
            .on_conflict(
                OnConflict::column(Alias::new("key"))
                    .do_nothing()
                    .to_owned(),
            );
        m.exec_stmt(insert).await?;
        Ok(())
    }
}
