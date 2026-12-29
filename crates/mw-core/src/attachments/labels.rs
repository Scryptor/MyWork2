//! Исходник принадлежит загрузившему. Ссылка в общем макете даёт доступ, пока доступен макет.
use super::store;
use crate::{
    Actor, Core, CoreError,
    labels::{self, USE, owner},
};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, imageops::FilterType};
use mw_db::entity::{attachment, label_image as file, label_image_use as link};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait,
    QueryFilter, Set,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};

pub(crate) const KIND: &str = "label_image";
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_STORED: usize = 24 * 1024 * 1024;
const MAX_SIDE: u32 = 3200;
const MAX_PIXELS: u64 = 24_000_000;
const MAX_IMAGES: usize = 32;
type Result<T> = std::result::Result<T, CoreError>;

#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelImage {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub created: bool,
}

fn unsupported() -> CoreError {
    CoreError::InUse("Нужна картинка PNG или JPEG до 10 МиБ и 24 миллионов точек".into())
}
fn missing() -> CoreError {
    CoreError::InUse("Изображение недоступно. Выберите файл заново".into())
}

pub(crate) fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.is_empty() || bytes.len() > MAX_STORED {
        return Err(unsupported());
    }
    let format = image::guess_format(bytes).map_err(|_| unsupported())?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err(unsupported());
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| unsupported())?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(unsupported());
    }
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|_| unsupported())?;
    if let Some(o) = orientation {
        img.apply_orientation(o)
    }
    Ok(img)
}

fn process(bytes: Vec<u8>) -> Result<(Vec<u8>, u32, u32, String)> {
    if bytes.len() > MAX_BYTES {
        return Err(unsupported());
    }
    let mut img = decode(&bytes)?;
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3)
    }
    let mut out = Cursor::new(vec![]);
    img.to_rgba8()
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| unsupported())?;
    let png = out.into_inner();
    if png.len() > MAX_STORED {
        return Err(unsupported());
    }
    let digest = hex::encode(Sha256::digest(&png));
    Ok((png, img.width(), img.height(), digest))
}

async fn accessible(db: &impl ConnectionTrait, actor: &Actor, token: &str) -> Result<file::Model> {
    let row = file::Entity::find()
        .filter(file::Column::Token.eq(token))
        .one(db)
        .await?
        .ok_or_else(missing)?;
    if row.owner_id != owner(actor)
        && link::Entity::find()
            .filter(link::Column::ImageId.eq(row.attachment_id))
            .filter(
                Condition::any()
                    .add(link::Column::Shared.eq(true))
                    .add(link::Column::OwnerId.eq(owner(actor))),
            )
            .one(db)
            .await?
            .is_none()
    {
        return Err(missing());
    }
    Ok(row)
}

pub(crate) async fn clear_links(tx: &DatabaseTransaction, kind: &str, ids: Vec<i64>) -> Result<()> {
    if !ids.is_empty() {
        link::Entity::delete_many()
            .filter(link::Column::Kind.eq(kind))
            .filter(link::Column::SourceId.is_in(ids))
            .exec(tx)
            .await?;
    }
    Ok(())
}

pub(crate) async fn link_images(
    tx: &DatabaseTransaction,
    actor: &Actor,
    kind: &str,
    id: i64,
    shared: bool,
    ids: &BTreeSet<String>,
) -> Result<()> {
    let mut files = Vec::new();
    for token in ids {
        files.push(accessible(tx, actor, token).await?.attachment_id)
    }
    clear_links(tx, kind, vec![id]).await?;
    for image_id in files {
        link::ActiveModel {
            image_id: Set(image_id),
            source_id: Set(id),
            owner_id: Set(if shared { -1 } else { owner(actor) }),
            kind: Set(kind.to_string()),
            shared: Set(shared),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }
    Ok(())
}

impl Core {
    pub async fn upload_label_image(&self, actor: &Actor, bytes: Vec<u8>) -> Result<LabelImage> {
        labels::check(&self.db, actor, USE).await?;
        let (png, width, height, digest) = self.photo_gate.run(move || process(bytes)).await??;
        let core = self.clone();
        let actor = actor.clone();
        self.run_detached(async move {
            let (tx, actor) = core.label_write(&actor, USE).await?;
            let root = core.data_dir()?;
            if let Some(old) = file::Entity::find()
                .filter(file::Column::OwnerId.eq(owner(&actor)))
                .filter(file::Column::Digest.eq(&digest))
                .one(&tx)
                .await?
                && let Some(a) = attachment::Entity::find_by_id(old.attachment_id)
                    .one(&tx)
                    .await?
                && !core.is_missing(root, &a)
            {
                tx.commit().await?;
                return Ok(LabelImage {
                    id: old.token,
                    width,
                    height,
                    created: false,
                });
            }
            let token = uuid::Uuid::new_v4().simple().to_string();
            let rel = format!("attachments/labels/{token}.png");
            let path = store::resolve(root, &rel).ok_or_else(missing)?;
            let folder = path.parent().ok_or_else(missing)?;
            let inserted = attachment::ActiveModel {
                kind: Set(KIND.into()),
                name: Set("label.png".into()),
                caption: Set(String::new()),
                content_type: Set("image/png".into()),
                width: Set(Some(width as i32)),
                height: Set(Some(height as i32)),
                size: Set(png.len() as i64),
                legacy: Set(false),
                created_at: Set(core.now()),
                path: Set(rel),
                ..Default::default()
            }
            .insert(&tx)
            .await?;
            file::ActiveModel {
                attachment_id: Set(inserted.id),
                token: Set(token.clone()),
                owner_id: Set(owner(&actor)),
                digest: Set(digest),
                created_utc: Set(core.now_utc().timestamp()),
            }
            .insert(&tx)
            .await?;
            core.label_audit(
                &tx,
                &actor,
                "labels.image",
                "Загружен рисунок этикетки",
                inserted.id,
            )
            .await?;
            let write_error = |_: std::io::Error| {
                CoreError::Unavailable("Не удалось сохранить изображение этикетки")
            };
            tokio::fs::create_dir_all(folder)
                .await
                .map_err(write_error)?;
            if let Err(e) = tokio::fs::write(&path, png).await.map_err(write_error) {
                let _ = tokio::fs::remove_file(path).await;
                return Err(e);
            }
            if let Err(e) = tx.commit().await {
                let _ = tokio::fs::remove_file(path).await;
                return Err(e.into());
            }
            Ok(LabelImage {
                id: token,
                width,
                height,
                created: true,
            })
        })
        .await
    }

    pub async fn label_image_bytes(&self, actor: &Actor, id: &str) -> Result<Vec<u8>> {
        labels::check(&self.db, actor, USE).await?;
        let file = accessible(&self.db, actor, id).await?;
        let row = attachment::Entity::find_by_id(file.attachment_id)
            .one(&self.db)
            .await?
            .filter(|a| {
                a.kind == KIND && a.path == format!("attachments/labels/{}.png", file.token)
            })
            .ok_or_else(missing)?;
        let path = store::resolve(self.data_dir()?, &row.path).ok_or_else(missing)?;
        if tokio::fs::metadata(&path)
            .await
            .map_err(|_| missing())?
            .len()
            > MAX_STORED as u64
        {
            return Err(missing());
        }
        let bytes = tokio::fs::read(&path).await.map_err(|_| missing())?;
        if hex::encode(Sha256::digest(&bytes)) != file.digest {
            return Err(missing());
        }
        Ok(bytes)
    }

    /// Явная отмена неподтверждённого импорта не задевает уже используемый файл.
    pub async fn discard_label_image(&self, actor: &Actor, id: &str) -> Result<()> {
        let (tx, actor) = self.label_write(actor, USE).await?;
        let f = accessible(&tx, &actor, id).await?;
        if f.owner_id != owner(&actor) {
            return Err(missing());
        }
        if link::Entity::find()
            .filter(link::Column::ImageId.eq(f.attachment_id))
            .one(&tx)
            .await?
            .is_some()
        {
            return Err(CoreError::InUse("Изображение уже используется".into()));
        }
        let path = store::resolve(
            self.data_dir()?,
            &format!("attachments/labels/{}.png", f.token),
        )
        .ok_or_else(missing)?;
        attachment::Entity::delete_by_id(f.attachment_id)
            .filter(attachment::Column::Kind.eq(KIND))
            .exec(&tx)
            .await?;
        tx.commit().await?;
        let _ = tokio::fs::remove_file(path).await;
        Ok(())
    }

    pub(crate) async fn label_images(
        &self,
        actor: &Actor,
        ids: &BTreeSet<String>,
    ) -> Result<mw_thermal::Images> {
        if ids.len() > MAX_IMAGES {
            return Err(CoreError::InUse(
                "За раз можно использовать до 32 разных изображений".into(),
            ));
        }
        let mut images = BTreeMap::new();
        let mut total = 0;
        for id in ids {
            let bytes = self.label_image_bytes(actor, id).await?;
            let image = self
                .photo_gate
                .run(move || decode(&bytes).map(|i| i.into_rgba8()))
                .await??;
            total += u64::from(image.width()) * u64::from(image.height());
            if total > MAX_PIXELS {
                return Err(CoreError::InUse(
                    "Слишком много крупных изображений в макете".into(),
                ));
            }
            images.insert(id.clone(), image);
        }
        Ok(images)
    }
}
