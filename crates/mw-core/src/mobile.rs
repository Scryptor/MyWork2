//! Одноразовые разрешения для телефона. Общие для локального окна и хоста.
//! Перезапуск сбрасывает приглашения и камеры, обычные сеансы живут в БД.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Duration, Utc};
use mw_db::entity::order;
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use crate::auth::sessions::{actor_for, current_permissions, new_token, token_hash};
use crate::{Actor, Core, CoreError, Session, attachments};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

/// Для чего сотрудник показывает QR-код на рабочем месте.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MobileTarget {
    // Именованный вариант без полей позволяет serde отклонять лишние данные.
    Login {},
    Draft { draft_key: String },
    Order { order_id: i64 },
}

/// Приглашение. В адрес после # включается только code.
#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MobileTicket {
    pub code: String,
    pub ttl_seconds: u32,
    /// Шесть цифр для отдельного ввода на телефоне. У камеры отсутствуют.
    #[schema(required = true)]
    pub pin: Option<String>,
}

impl std::fmt::Debug for MobileTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobileTicket")
            .field("ttl_seconds", &self.ttl_seconds)
            .finish_non_exhaustive()
    }
}

/// Код из QR и шесть цифр с экрана компьютера, включая ведущие нули.
#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MobileLogin {
    pub code: String,
    pub pin: String,
}

#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MobileCode {
    pub code: String,
}

/// Результат обмена конкретного QR-кода для окна, выдавшего приглашение.
#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MobileTicketStatus {
    Pending,
    SignedIn,
    Camera { ttl_seconds: u32 },
    Closed,
}

/// Разрешает только загрузку изображений в выбранный на компьютере заказ или черновик.
#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MobileCamera {
    pub token: String,
    pub ttl_seconds: u32,
}

const TICKET_SECS: u32 = 90;
const CAMERA_SECS: u32 = 600;
const MAX_SHOTS: u8 = 10;
const MAX_ACTIVE: usize = 512;
const MAX_PER_SESSION: usize = 8;

/// По исходному хешу можно отозвать и ещё не открытый QR, и запущенную камеру.
/// В ответ на запрос телефона этот ключ не возвращается.
struct Grant {
    owner: String,
    target: MobileTarget,
    expires: DateTime<Utc>,
    stage: Stage,
}

enum Stage {
    Ticket { pin_hash: Option<String> },
    Redeeming,
    SignedIn,
    Camera { hash: String, remaining: u8 },
}

/// Пока идёт проверка прав и запись сеанса, запрос статуса видит ожидание.
/// При ошибке или отмене запроса приглашение остаётся одноразовым.
struct Redemption<'a> {
    access: &'a MobileAccess,
    key: String,
    owner: String,
    target: MobileTarget,
    outcome: Option<(Stage, DateTime<Utc>)>,
}

impl Drop for Redemption<'_> {
    fn drop(&mut self) {
        let mut grants = self.access.grants.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((stage, expires)) = self.outcome.take() {
            // Не восстанавливаем отозванный код.
            if let Some(grant) = grants.get_mut(&self.key) {
                grant.stage = stage;
                grant.expires = expires;
            }
        } else {
            grants.remove(&self.key);
        }
    }
}

/// Разрешение на чтение тела одного запроса. После обработки изображения
/// полномочия повторно проверяются под той же блокировкой, что и запись.
pub struct MobileUpload {
    code_hash: String,
    camera_hash: String,
    target: MobileTarget,
    _slot: OwnedSemaphorePermit,
}

pub(crate) struct MobileAccess {
    grants: Mutex<HashMap<String, Grant>>,
    signals: Mutex<HashMap<String, watch::Sender<()>>>,
    uploads: Arc<Semaphore>,
}

impl Default for MobileAccess {
    fn default() -> Self {
        Self {
            grants: Mutex::default(),
            signals: Mutex::default(),
            uploads: Arc::new(Semaphore::new(2)),
        }
    }
}

impl MobileAccess {
    fn active(&self, now: DateTime<Utc>) -> MutexGuard<'_, HashMap<String, Grant>> {
        let mut grants = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        grants.retain(|_, grant| grant.expires > now || matches!(grant.stage, Stage::Redeeming));
        grants
    }

    fn signals(&self) -> MutexGuard<'_, HashMap<String, watch::Sender<()>>> {
        let mut signals = self.signals.lock().unwrap_or_else(|e| e.into_inner());
        signals.retain(|_, tx| tx.receiver_count() > 0);
        signals
    }
}

impl MobileTarget {
    async fn check(&self, db: &impl ConnectionTrait, actor: &Actor) -> Result<(), CoreError> {
        match self {
            Self::Login {} => Ok(()),
            Self::Draft { draft_key } => {
                actor.require(Permission::OrdersCreate)?;
                if !attachments::valid_key(draft_key) {
                    return Err(CoreError::Validation(vec![FieldError::new(
                        "draft_key",
                        "invalid",
                    )]));
                }
                Ok(())
            }
            Self::Order { order_id } => {
                actor.require(Permission::OrdersEdit)?;
                if order::Entity::find_by_id(*order_id)
                    .filter(order::Column::DeletedAt.is_null())
                    .one(db)
                    .await?
                    .is_none()
                {
                    return Err(CoreError::NotFound {
                        entity: "заказ",
                        id: *order_id,
                    });
                }
                Ok(())
            }
        }
    }
}

fn new_pin() -> Result<String, CoreError> {
    let mut bytes = [0; 4];
    getrandom::fill(&mut bytes)
        .map_err(|_| CoreError::Internal("не удалось создать код подтверждения".into()))?;
    Ok(format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000))
}

impl Core {
    pub fn subscribe_mobile_photos(&self, session_token: &str) -> watch::Receiver<()> {
        self.mobile
            .signals()
            .entry(token_hash(session_token))
            .or_insert_with(|| watch::Sender::new(()))
            .subscribe()
    }

    /// Вызывать под блокировкой записи при отмене или приёме, даже если у
    /// черновика ещё нет ни одной фотографии в БД.
    pub(crate) fn close_mobile_draft(&self, key: &str) {
        self.mobile.active(self.now_utc()).retain(
            |_, g| !matches!(&g.target, MobileTarget::Draft { draft_key } if draft_key == key),
        );
    }

    async fn mobile_actor(
        &self,
        db: &impl ConnectionTrait,
        owner: &str,
    ) -> Result<Actor, CoreError> {
        let user = self.mobile_owner(db, owner).await?;
        Ok(actor_for(
            &user,
            current_permissions(db, user.role_id).await?,
        ))
    }

    pub async fn issue_mobile_ticket(
        &self,
        session_token: &str,
        target: MobileTarget,
    ) -> Result<MobileTicket, CoreError> {
        let owner = token_hash(session_token);
        let tx = self.begin_write().await?;
        let actor = self.mobile_actor(&tx, &owner).await?;
        target.check(&tx, &actor).await?;
        let code = new_token()?;
        let pin = matches!(target, MobileTarget::Login {})
            .then(new_pin)
            .transpose()?;
        let stage = Stage::Ticket {
            pin_hash: pin.as_ref().map(|p| token_hash(&format!("{code}:{p}"))),
        };
        let now = self.now_utc();
        let mut grants = self.mobile.active(now);
        let owner_full = grants.values().filter(|g| g.owner == owner).count() >= MAX_PER_SESSION;
        if grants.len() >= MAX_ACTIVE || owner_full {
            // Подтверждение входа не должно занимать место нового приглашения.
            let oldest = grants
                .iter()
                .filter(|(_, g)| {
                    matches!(g.stage, Stage::SignedIn) && (!owner_full || g.owner == owner)
                })
                .min_by_key(|(_, g)| g.expires)
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                grants.remove(&key);
            } else {
                return Err(CoreError::Unavailable(
                    "Слишком много активных кодов. Закройте лишние окна подключения",
                ));
            }
        }
        grants.insert(
            token_hash(&code),
            Grant {
                owner,
                target,
                expires: now + Duration::seconds(TICKET_SECS.into()),
                stage,
            },
        );
        Ok(MobileTicket {
            code,
            ttl_seconds: TICKET_SECS,
            pin,
        })
    }

    pub async fn mobile_ticket_status(
        &self,
        session_token: &str,
        code: &str,
    ) -> Result<MobileTicketStatus, CoreError> {
        let owner = token_hash(session_token);
        self.mobile_owner(&self.db, &owner).await?;
        let key = token_hash(code);
        let now = self.now_utc();
        let grants = self.mobile.active(now);
        let Some(grant) = grants.get(&key).filter(|g| g.owner == owner) else {
            return Ok(MobileTicketStatus::Closed);
        };
        Ok(match grant.stage {
            Stage::Ticket { .. } | Stage::Redeeming => MobileTicketStatus::Pending,
            Stage::SignedIn => MobileTicketStatus::SignedIn,
            Stage::Camera { .. } => MobileTicketStatus::Camera {
                ttl_seconds: (grant.expires - now).num_seconds() as u32,
            },
        })
    }

    pub async fn revoke_mobile_ticket(
        &self,
        session_token: &str,
        code: &str,
    ) -> Result<(), CoreError> {
        let hash = token_hash(code);
        let owner = token_hash(session_token);
        let tx = self.begin_write().await?;
        self.mobile_owner(&tx, &owner).await?;
        let mut grants = self.mobile.active(self.now_utc());
        if grants.get(&hash).is_some_and(|g| g.owner == owner) {
            grants.remove(&hash);
        }
        Ok(())
    }

    /// Проверка и погашение выполняются атомарно. Неверные цифры тоже гасят приглашение.
    fn consume_ticket(&self, code: &str, pin: Option<&str>) -> Result<Redemption<'_>, CoreError> {
        let key = token_hash(code);
        let mut grants = self.mobile.active(self.now_utc());
        let Some(grant) = grants.get_mut(&key) else {
            return Err(CoreError::Unauthenticated);
        };
        let Stage::Ticket { pin_hash } = &grant.stage else {
            return Err(CoreError::Unauthenticated);
        };
        if pin_hash.is_some() != pin.is_some() {
            return Err(CoreError::Unauthenticated);
        }
        let correct = match pin {
            None => true,
            Some(p) => {
                p.len() == 6
                    && p.bytes().all(|b| b.is_ascii_digit())
                    && pin_hash.as_deref() == Some(&token_hash(&format!("{code}:{p}")))
            }
        };
        if !correct {
            grants.remove(&key);
            return Err(CoreError::Unauthenticated);
        }
        grant.stage = Stage::Redeeming;
        Ok(Redemption {
            access: &self.mobile,
            key,
            owner: grant.owner.clone(),
            target: grant.target.clone(),
            outcome: None,
        })
    }

    pub async fn login_mobile(&self, credentials: MobileLogin) -> Result<Session, CoreError> {
        let tx = self.begin_write().await?;
        let mut grant = self.consume_ticket(&credentials.code, Some(&credentials.pin))?;
        let user = self.mobile_owner(&tx, &grant.owner).await?;
        let session = self.insert_session(&tx, user, "Телефон по QR-коду").await?;
        tx.commit().await?;
        // Код больше не даёт прав. Храним только подтверждение, в том числе
        // для телефона, успевшего войти в последнюю секунду.
        grant.outcome = Some((
            Stage::SignedIn,
            self.now_utc() + Duration::seconds(TICKET_SECS.into()),
        ));
        Ok(session)
    }

    pub async fn open_mobile_camera(&self, code: &str) -> Result<MobileCamera, CoreError> {
        let tx = self.begin_write().await?;
        let mut grant = self.consume_ticket(code, None)?;
        let actor = self.mobile_actor(&tx, &grant.owner).await?;
        grant.target.check(&tx, &actor).await.map_err(hide_target)?;
        let token = new_token()?;
        let now = self.now_utc();
        grant.outcome = Some((
            Stage::Camera {
                hash: token_hash(&token),
                remaining: MAX_SHOTS,
            },
            now + Duration::seconds(CAMERA_SECS.into()),
        ));
        Ok(MobileCamera {
            token,
            ttl_seconds: CAMERA_SECS,
        })
    }

    /// Отказ до загрузки байтов. Число одновременных обработок больших фото ограничено.
    pub async fn start_mobile_upload(&self, camera_token: &str) -> Result<MobileUpload, CoreError> {
        let (upload, owner) = self.admit_mobile_upload(camera_token)?;
        let actor = self.mobile_actor(&self.db, &owner).await?;
        upload
            .target
            .check(&self.db, &actor)
            .await
            .map_err(hide_target)?;
        Ok(upload)
    }

    fn admit_mobile_upload(&self, camera_token: &str) -> Result<(MobileUpload, String), CoreError> {
        let camera_hash = token_hash(camera_token);
        let grants = self.mobile.active(self.now_utc());
        let (key, grant) = grants
            .iter()
            .find(|(_, g)| matches!(&g.stage, Stage::Camera { hash, .. } if hash == &camera_hash))
            .ok_or(CoreError::Unauthenticated)?;
        let slot = self
            .mobile
            .uploads
            .clone()
            .try_acquire_owned()
            .map_err(|_| {
                CoreError::Unavailable(
                    "Уже загружаются другие снимки. Повторите через несколько секунд",
                )
            })?;
        Ok((
            MobileUpload {
                code_hash: key.clone(),
                camera_hash,
                target: grant.target.clone(),
                _slot: slot,
            },
            grant.owner.clone(),
        ))
    }

    pub async fn save_mobile_photo(
        &self,
        upload: MobileUpload,
        bytes: Vec<u8>,
    ) -> Result<(), CoreError> {
        // После обрыва запроса заканчиваем запись или удаляем оба файла.
        let access = self.try_hold_api_access()?;
        let core = self.clone();
        self.spawn_background(async move {
            let _guard = access;
            core.save_mobile_photo_inner(upload, bytes).await
        })
        .await
        .map_err(|_| CoreError::Internal("загрузка фото прервана".into()))?
    }

    async fn save_mobile_photo_inner(
        &self,
        upload: MobileUpload,
        bytes: Vec<u8>,
    ) -> Result<(), CoreError> {
        let directory = match &upload.target {
            MobileTarget::Draft { draft_key } => format!("attachments/drafts/{draft_key}"),
            MobileTarget::Order { order_id } => format!("attachments/orders/{order_id}"),
            MobileTarget::Login {} => return Err(CoreError::Unauthenticated),
        };
        // Имя с расширением изображения обязательно: неизвестный формат не становится файлом.
        let written = attachments::prepare_and_write(
            &self.photo_gate,
            self.data_dir()?.to_owned(),
            directory,
            "Снимок.jpg".into(),
            bytes,
        )
        .await?;
        let files = written.files.clone();
        let result = async {
            let tx = self.begin_write().await?;
            let owner = self
                .mobile
                .active(self.now_utc())
                .get(&upload.code_hash)
                .filter(
                    |g| matches!(&g.stage, Stage::Camera { hash, .. } if hash == &upload.camera_hash),
                )
                .map(|g| g.owner.clone())
                .ok_or(CoreError::Unauthenticated)?;
            let actor = self.mobile_actor(&tx, &owner).await?;
            upload
                .target
                .check(&tx, &actor)
                .await
                .map_err(hide_target)?;
            match &upload.target {
                MobileTarget::Draft { draft_key } => {
                    self.insert_draft_attachment(&tx, draft_key, written)
                        .await?
                }
                MobileTarget::Order { order_id } => {
                    self.insert_order_attachment(&tx, &actor, *order_id, written)
                        .await?
                }
                MobileTarget::Login {} => return Err(CoreError::Unauthenticated),
            };
            {
                let mut grants = self.mobile.active(self.now_utc());
                let Some(Grant {
                    stage: Stage::Camera { remaining, .. },
                    ..
                }) = grants.get_mut(&upload.code_hash)
                else {
                    return Err(CoreError::Unauthenticated);
                };
                *remaining -= 1;
                if *remaining == 0 {
                    grants.remove(&upload.code_hash);
                }
            }
            tx.commit().await?;
            if let Some(tx) = self.mobile.signals().get(&owner) {
                tx.send_replace(());
            }
            Ok(())
        }
        .await;
        if result.is_err() {
            attachments::remove_files(&files);
        }
        result
    }
}

/// Телефону не передаём номер удалённого заказа и права сотрудника.
fn hide_target(error: CoreError) -> CoreError {
    match error {
        CoreError::Forbidden(_) | CoreError::NotFound { .. } => CoreError::Unauthenticated,
        other => other,
    }
}
