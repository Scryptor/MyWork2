//! Общие файлы клиента. Права заказа не дают доступа к материалам других ремонтов.

use mw_db::entity::attachment;
use mw_domain::permission::Permission;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Set};

use super::{Attachment, photo, store, to_api, write_upload};
use crate::{Actor, Core, CoreError, clients::find_live};

pub(super) fn require_edit(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::ClientsView)?;
    actor.require(Permission::ClientsEdit)
}

async fn require_live(db: &impl ConnectionTrait, id: i64) -> Result<(), CoreError> {
    find_live(db, id).await?.ok_or(CoreError::NotFound {
        entity: "клиент",
        id,
    })?;
    Ok(())
}

impl Core {
    pub async fn list_client_attachments(
        &self,
        actor: &Actor,
        client_id: i64,
    ) -> Result<Vec<Attachment>, CoreError> {
        actor.require(Permission::ClientsView)?;
        let data_dir = self.data_dir()?;
        require_live(&self.db, client_id).await?;
        let rows = attachment::Entity::find()
            .filter(attachment::Column::ClientId.eq(client_id))
            .order_by_asc(attachment::Column::CreatedAt)
            .order_by_asc(attachment::Column::Id)
            .all(&self.db)
            .await?;
        Ok(rows
            .into_iter()
            .map(|m| {
                let missing = self.is_missing(data_dir, &m);
                to_api(m, missing)
            })
            .collect())
    }

    pub async fn add_client_attachment(
        &self,
        actor: &Actor,
        client_id: i64,
        name: &str,
        bytes: Vec<u8>,
    ) -> Result<Attachment, CoreError> {
        require_edit(actor)?;
        let core = self.clone();
        let actor = actor.clone();
        let name = name.to_owned();

        self.run_detached(async move {
            core.add_client_attachment_inner(&actor, client_id, name, bytes)
                .await
        })
        .await
    }

    async fn add_client_attachment_inner(
        &self,
        actor: &Actor,
        client_id: i64,
        name: String,
        bytes: Vec<u8>,
    ) -> Result<Attachment, CoreError> {
        let data_dir = self.data_dir()?.to_owned();
        require_live(&self.db, client_id).await?;
        let written = write_upload(
            &self.photo_gate,
            data_dir,
            format!("attachments/clients/{client_id}"),
            move || photo::prepare_original(&name, bytes),
        )
        .await?;
        let files = written.files.clone();
        let inserted = async {
            let tx = self.begin_write().await?;
            // За время загрузки клиента могли объединить с другим.
            require_live(&tx, client_id).await?;
            let active = attachment::ActiveModel {
                client_id: Set(Some(client_id)),
                ..written.into_active(None, None, self.now())
            };
            let model = self.insert_attachment(&tx, actor, active).await?;
            tx.commit().await?;
            Ok::<_, CoreError>(to_api(model, false))
        }
        .await;
        if inserted.is_err() {
            store::remove_files(&files);
        }
        inserted
    }
}
