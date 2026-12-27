//! Разово заполняем отсутствующие и пустые договоры. Собственные условия,
//! даже с нестандартной разметкой или повреждённым JSON, не перезаписываем.

use mw_domain::act_terms::TERMS_V1;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for key in ["intake_terms", "issue_terms"] {
            let mut query = Query::select();
            query
                .column(Alias::new("value"))
                .from(Alias::new("settings"))
                .and_where(Expr::col(Alias::new("key")).eq(key));
            if let Some(row) = m.get_connection().query_one(&query).await? {
                let raw: String = row.try_get_by_index(0)?;
                if !serde_json::from_str::<String>(&raw).is_ok_and(|s| s.trim().is_empty()) {
                    continue;
                }
            }

            // Текст именно первой редакции, даже если у новых импортов он изменится.
            let mut insert = Query::insert();
            insert
                .into_table(Alias::new("settings"))
                .columns([Alias::new("key"), Alias::new("value")])
                .values([key.into(), serde_json::json!(TERMS_V1).to_string().into()])
                .map_err(|e| DbErr::Migration(format!("договор: {e}")))?
                .values([format!("{key}_formatted").into(), "true".into()])
                .map_err(|e| DbErr::Migration(format!("оформление договора: {e}")))?
                .on_conflict(
                    OnConflict::column(Alias::new("key"))
                        .update_column(Alias::new("value"))
                        .to_owned(),
                );
            m.exec_stmt(insert).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{entity::setting, testing::all_backends};
    use mw_domain::act_terms::TERMS_V1;
    use sea_orm::{DatabaseConnection, EntityTrait, Set};

    async fn stored(db: &DatabaseConnection, key: &str) -> Option<String> {
        setting::Entity::find_by_id(key)
            .one(db)
            .await
            .unwrap()
            .map(|row| row.value)
    }

    async fn put(db: &DatabaseConnection, key: &str, value: &str) {
        setting::Entity::delete_by_id(key).exec(db).await.unwrap();
        setting::Entity::insert(setting::ActiveModel {
            key: Set(key.into()),
            value: Set(value.into()),
        })
        .exec(db)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn act_terms_seed_only_missing_or_blank() {
        let terms = serde_json::to_string(TERMS_V1).unwrap();
        for (label, db) in all_backends().await {
            for key in ["intake_terms", "issue_terms"] {
                assert_eq!(
                    stored(&db, key).await.as_ref(),
                    Some(&terms),
                    "{label}: {key}"
                );
                assert_eq!(
                    stored(&db, &format!("{key}_formatted")).await.as_deref(),
                    Some("true"),
                    "{label}: {key}"
                );
            }
            put(&db, "intake_terms", r#""""#).await;
            crate::migrate(&db).await.unwrap();
            assert_eq!(
                stored(&db, "intake_terms").await.as_deref(),
                Some(r#""""#),
                "{label}"
            );
        }
    }

    #[tokio::test]
    async fn act_terms_upgrade_does_not_rewrite_custom_or_unreadable_data() {
        use super::Migration;
        use crate::entity::document_template;
        use sea_orm::{ActiveModelTrait, ColumnTrait, QueryFilter};
        use sea_orm_migration::{MigrationTrait, SchemaManager};

        let terms = serde_json::to_string(TERMS_V1).unwrap();
        let html = r#""  Свой \u003cbr>договор  ""#;
        for (label, db) in all_backends().await {
            let template = document_template::ActiveModel {
                kind: Set("intake_act".into()),
                model: Set(Some(r#"  {"preserved": true}  "#.into())),
                version: Set(7),
                updated_at: Set("2026-12-26T12:34:56".parse().unwrap()),
            }
            .insert(&db)
            .await
            .unwrap();
            // До обновления этих четырёх настроек могло не быть, одна из них
            // могла быть испорчена либо содержать собственный текст.
            for (intake, issue, seed_intake, seed_issue) in [
                (None, Some(html), true, false),
                (Some(r#""Текст""#), Some(r#""""#), false, true),
                (Some(r#"" \t\r\n ""#), Some("23"), true, false),
                (Some("null"), Some("не JSON"), false, false),
                (Some(r#"{"text":"не строка"}"#), None, false, true),
            ] {
                setting::Entity::delete_many()
                    .filter(setting::Column::Key.is_in([
                        "intake_terms",
                        "issue_terms",
                        "intake_terms_formatted",
                        "issue_terms_formatted",
                    ]))
                    .exec(&db)
                    .await
                    .unwrap();
                let cases = [
                    ("intake_terms", intake, seed_intake),
                    ("issue_terms", issue, seed_issue),
                ];
                for (key, value, _) in cases {
                    if let Some(raw) = value {
                        put(&db, key, raw).await;
                    }
                }
                Migration.up(&SchemaManager::new(&db)).await.unwrap();
                for (key, value, seeded) in cases {
                    let expected = if seeded { Some(terms.as_str()) } else { value };
                    assert_eq!(
                        stored(&db, key).await.as_deref(),
                        expected,
                        "{label}: {key}"
                    );
                    assert_eq!(
                        stored(&db, &format!("{key}_formatted")).await.as_deref(),
                        seeded.then_some("true"),
                        "{label}: {key}"
                    );
                }
                assert_eq!(
                    document_template::Entity::find_by_id("intake_act")
                        .one(&db)
                        .await
                        .unwrap()
                        .as_ref(),
                    Some(&template),
                    "{label}"
                );
            }
        }
    }
}
