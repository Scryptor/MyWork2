//! Непредсказуемая ссылка на статус каждого заказа. Старый номер при новом импорте
//! получает другой ключ. Обновление не меняет ни версии, ни даты заказов.
use sea_orm::sea_query::CaseStatement;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let a = Alias::new;
        m.alter_table(
            Table::alter()
                .table(a("orders"))
                .add_column(ColumnDef::new(a("status_token")).string_len(32).null())
                .to_owned(),
        )
        .await?;

        let db = m.get_connection();
        let mut last = None::<i64>;
        loop {
            let mut query = Query::select();
            query
                .column(a("id"))
                .from(a("orders"))
                .order_by(a("id"), Order::Asc)
                .limit(128);
            if let Some(id) = last {
                query.and_where(Expr::col(a("id")).gt(id));
            }
            let rows = db.query_all(&query).await?;
            if rows.is_empty() {
                break;
            }
            let mut cases = CaseStatement::new();
            let mut ids = Vec::with_capacity(rows.len());
            for row in rows {
                let id = row.try_get_by_index::<i64>(0)?;
                let mut key = [0; 16];
                getrandom::fill(&mut key).map_err(|_| {
                    DbErr::Migration("не удалось получить ключ статуса заказа".into())
                })?;
                cases = cases.case(Expr::col(a("id")).eq(id), hex::encode(key));
                ids.push(id);
                last = Some(id);
            }
            let mut update = Query::update();
            update
                .table(a("orders"))
                .value(a("status_token"), cases)
                .and_where(Expr::col(a("id")).is_in(ids));
            db.execute(&update).await?;
        }
        m.create_index(
            Index::create()
                .name("idx_orders_status_token")
                .table(a("orders"))
                .col(a("status_token"))
                .unique()
                .to_owned(),
        )
        .await
    }
}
