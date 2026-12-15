//! Общие шаблоны проверок и независимые снимки в заказе.
use std::collections::{HashMap, HashSet};

use chrono::NaiveDateTime;
use mw_db::entity::{attachment, order, setting};
use mw_domain::{permission::Permission, search::normalize_search, validation::FieldError};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Пользовательские шаблоны и правки встроенных шаблонов. Начальная версия — 0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistTemplates {
    pub version: i64,
    pub templates: Vec<ChecklistTemplate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistTemplate {
    pub id: String,
    pub name: String,
    pub items: Vec<ChecklistItem>,
    /// Первая модель, остальные перечислены в other_devices.
    /// У универсальных шаблонов привязка отсутствует.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub device: Option<ChecklistDevice>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub other_devices: Option<Vec<ChecklistDevice>>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub outline: Option<ChecklistOutline>,
}

/// Имена силуэтов совпадают с идентификаторами встроенных шаблонов.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistOutline {
    Phone,
    Laptop,
    Tablet,
    Console,
    Desktop,
    Display,
    Watch,
    Headphones,
    Speaker,
    Camera,
    Universal,
}

/// Для одной и той же модели можно сохранить несколько вариантов осмотра.
#[derive(
    Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema, utoipa::IntoParams,
)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ChecklistDevice {
    #[schema(min_length = 1, max_length = 256)]
    #[param(min_length = 1, max_length = 256)]
    pub device_type: String,
    #[schema(min_length = 1, max_length = 256)]
    #[param(min_length = 1, max_length = 256)]
    pub brand: String,
    #[schema(min_length = 1, max_length = 256)]
    #[param(min_length = 1, max_length = 256)]
    pub model: String,
}

/// Число действующих заказов с осмотром по этой форме при приёме.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ChecklistTemplateUsage {
    pub id: String,
    pub count: u64,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistSide {
    Left,
    Right,
    Front,
    Back,
    Top,
    Bottom,
}

/// Координата вдоль стороны в направлении нумерации гнёзд.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ChecklistPosition {
    pub side: ChecklistSide,
    #[schema(minimum = 0, maximum = 10000)]
    pub offset: u16,
}

/// Ключ пункта внутри шаблона уникален, в том числе у повторяющихся разъёмов.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistItem {
    pub key: String,
    pub label: String,
    pub group: String,
    pub icon: String,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub position: Option<ChecklistPosition>,
}

/// Шаблон копируется целиком, поскольку справочник можно изменить после приёма.
/// Отсутствие результата означает, что пункт ещё не заполняли.
/// При публикации отдельной копии после приёма её идентификатор передают в published_template_id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Checklist {
    pub template: ChecklistTemplate,
    pub results: Vec<ChecklistResult>,
    pub photos: Vec<ChecklistPhoto>,
    pub note: String,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false, min_length = 1, max_length = 64)]
    pub published_template_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistResult {
    pub key: String,
    pub status: ChecklistStatus,
    pub note: String,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistStatus {
    Ok,
    Defect,
    Skipped,
    Absent,
}

/// Прямоугольник в долях ширины и высоты фото, отсчёт от левого верхнего угла.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistPhoto {
    pub attachment_id: i64,
    pub description: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Кто и когда сохранил эту проверку в последний раз.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ChecklistStamp {
    pub at: NaiveDateTime,
    pub by: String,
    /// После проверки устройство повторно приняли по гарантии, в том числе задним числом.
    #[serde(default)]
    #[schema(required = true)]
    pub previous_intake: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredChecklist {
    checklist: Checklist,
    stamp: ChecklistStamp,
}

fn invalid(field: &str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, "invalid", message)])
}

fn label(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}

fn note(value: &str, max: usize) -> bool {
    value.chars().count() <= max && !value.contains('\0')
}

impl ChecklistDevice {
    fn key(&self, field: &str) -> Result<[String; 3], CoreError> {
        let fields = [&self.device_type, &self.brand, &self.model];
        if fields.iter().any(|value| !label(value, 256)) {
            return Err(invalid(
                field,
                "Укажите тип устройства, марку и модель, до 256 знаков в каждом поле",
            ));
        }
        Ok(fields.map(|value| normalize_search(value)))
    }
}

impl ChecklistTemplate {
    fn validate(&self, field: &str) -> Result<HashSet<&str>, CoreError> {
        if !label(&self.id, 64) || !label(&self.name, 48) || !(1..=48).contains(&self.items.len()) {
            return Err(invalid(
                field,
                "Укажите название шаблона до 48 знаков и от 1 до 48 пунктов",
            ));
        }
        let others = self.other_devices.as_deref().unwrap_or_default();
        if self.device.is_none() && !others.is_empty() {
            return Err(invalid(
                field,
                "Укажите первую модель перед добавлением других",
            ));
        }
        let mut devices = HashSet::new();
        for device in self.device.iter().chain(others) {
            if !devices.insert(device.key(field)?) {
                return Err(invalid(field, "Такая модель уже назначена этому шаблону"));
            }
        }
        let mut keys = HashSet::new();
        for item in &self.items {
            if item.position.is_some_and(|p| p.offset > 10_000) {
                return Err(invalid(
                    field,
                    "Координата гнезда должна быть от 0 до 10 000",
                ));
            }
            if !label(&item.key, 64)
                || !label(&item.icon, 64)
                || !label(&item.group, 32)
                || !label(&item.label, 40)
                || !keys.insert(item.key.as_str())
            {
                return Err(invalid(
                    field,
                    "У каждого пункта должны быть название до 40 знаков, группа до 32 знаков, значок и уникальный ключ",
                ));
            }
        }
        Ok(keys)
    }
}

impl Checklist {
    /// Отметки привязаны к ключам. Изменение порядка обхода не создаёт новую версию.
    /// У сохранённого чек-листа ключи результатов уже проверены на уникальность.
    pub(crate) fn unchanged(&self, candidate: &Self) -> bool {
        self.template == candidate.template
            && self.published_template_id == candidate.published_template_id
            && self.note == candidate.note
            && self.photos == candidate.photos
            && self.results.len() == candidate.results.len()
            && self
                .results
                .iter()
                .all(|result| candidate.results.contains(result))
    }

    fn validate(&self, field: &str) -> Result<(), CoreError> {
        let mut available = self.template.validate(field)?;
        if self
            .published_template_id
            .as_ref()
            .is_some_and(|id| !label(id, 64))
        {
            return Err(invalid(field, "Проверьте идентификатор копии шаблона"));
        }
        for result in &self.results {
            if !available.remove(result.key.as_str()) || !note(&result.note, 100) {
                return Err(invalid(
                    field,
                    "Проверьте соответствие отметок пунктам и длину пояснений (до 100 знаков)",
                ));
            }
        }
        if !note(&self.note, 300) {
            return Err(invalid(field, "Сократите примечание до 300 знаков"));
        }
        if self.photos.len() > 12 {
            return Err(invalid(field, "Можно добавить до 12 фрагментов фото"));
        }
        let axis = |start: f64, size: f64| {
            (0.0..1.0).contains(&start) && size > 0.0 && size <= 1.0 && start + size <= 1.0 + 1e-9
        };
        for photo in &self.photos {
            if photo.description.trim().is_empty() || !note(&photo.description, 180) {
                return Err(invalid(
                    field,
                    "Опишите дефект на каждом фото (до 180 знаков)",
                ));
            }
            if !axis(photo.x, photo.width) || !axis(photo.y, photo.height) {
                return Err(invalid(field, "Выберите фрагмент в пределах фото"));
            }
        }
        Ok(())
    }

    fn used_template(self, saved: &HashSet<String>) -> Option<String> {
        if self.results.is_empty() && self.photos.is_empty() && self.note.trim().is_empty() {
            return None;
        }
        self.validate("checklist").ok()?;
        if let Some(id) = self.published_template_id.filter(|id| saved.contains(id)) {
            return Some(id);
        }
        // Встроенные формы есть и без пользовательских настроек. Сравниваем
        // именно идентификатор, у нескольких шаблонов может быть один силуэт.
        let id = self.template.id;
        let name = serde::de::value::StrDeserializer::<serde::de::value::Error>::new(&id);
        (saved.contains(&id) || ChecklistOutline::deserialize(name).is_ok()).then_some(id)
    }

    pub(crate) fn snapshot(&self, actor: &Actor, at: NaiveDateTime) -> Result<String, CoreError> {
        let row = StoredChecklist {
            checklist: self.clone(),
            stamp: ChecklistStamp {
                at,
                by: actor.name().to_owned(),
                previous_intake: false,
            },
        };
        serde_json::to_string(&row).map_err(|e| CoreError::Internal(e.to_string()))
    }

    /// Проверяет доступ к фото. При сохранении вызывается в той же транзакции,
    /// которая защищает от одновременного удаления вложения.
    pub(crate) async fn check(
        &self,
        core: &Core,
        tx: &impl ConnectionTrait,
        field: &str,
        owner: PhotoOwner<'_>,
    ) -> Result<Vec<attachment::Model>, CoreError> {
        self.validate(field)?;
        if self.photos.is_empty() {
            return Ok(Vec::new());
        }
        let ids: HashSet<_> = self.photos.iter().map(|p| p.attachment_id).collect();
        let photos = attachment::Entity::find()
            .filter(attachment::Column::Id.is_in(ids.iter().copied()))
            .filter(attachment::Column::Kind.eq("photo"))
            .filter(attachment::Column::StockItemId.is_null())
            .filter(attachment::Column::ClientId.is_null());
        let missing = || {
            invalid(
                field,
                "Фото не найдено среди вложений этого заказа. Выберите его заново",
            )
        };
        let photos = match owner {
            PhotoOwner::Order(id) => photos.filter(attachment::Column::OrderId.eq(id)),
            PhotoOwner::Draft(Some(key)) => photos
                .filter(attachment::Column::OrderId.is_null())
                .filter(attachment::Column::DraftKey.eq(key)),
            PhotoOwner::Draft(None) => return Err(missing()),
        }
        .all(tx)
        .await?;
        if photos.len() != ids.len() {
            return Err(missing());
        }
        let dir = core.data_dir()?;
        if photos.iter().any(|m| core.is_missing(dir, m)) {
            return Err(missing());
        }
        Ok(photos)
    }
}

pub(crate) enum PhotoOwner<'a> {
    Draft(Option<&'a str>),
    Order(i64),
}

fn parse(text: &str) -> Result<StoredChecklist, CoreError> {
    serde_json::from_str(text)
        .map_err(|_| CoreError::Internal("Не удалось прочитать сохранённый чек-лист".into()))
}

/// Дата гарантийного обращения может быть раньше времени осмотра. Отмечаем
/// границу обращения в той же записи, сохраняя исходные результаты и подпись.
#[cfg(feature = "testing")]
pub(crate) fn mark_previous_intake(text: &str) -> Result<Option<String>, CoreError> {
    let mut saved = match parse(text) {
        Ok(saved) => saved,
        Err(error) => {
            tracing::warn!(%error);
            return Ok(None);
        }
    };
    if saved.stamp.previous_intake {
        return Ok(None);
    }
    saved.stamp.previous_intake = true;
    serde_json::to_string(&saved)
        .map(Some)
        .map_err(|e| CoreError::Internal(e.to_string()))
}

pub(crate) fn read(text: Option<&str>) -> (Option<Checklist>, Option<ChecklistStamp>) {
    match text.map(parse).transpose() {
        Ok(Some(saved)) => (Some(saved.checklist), Some(saved.stamp)),
        Ok(None) => (None, None),
        Err(error) => {
            tracing::warn!(%error);
            (None, None)
        }
    }
}

/// Повреждённые данные не затираем и не разрешаем удалять исходные снимки.
pub(crate) fn previous(text: Option<&str>) -> Result<Option<Checklist>, CoreError> {
    text.map(parse).transpose().map(|s| s.map(|v| v.checklist))
}

pub(crate) async fn guard_photo(
    tx: &impl ConnectionTrait,
    order_id: i64,
    id: i64,
) -> Result<(), CoreError> {
    if let Some(order) = order::Entity::find_by_id(order_id).one(tx).await? {
        for text in [order.checklist, order.outgoing_checklist] {
            if previous(text.as_deref())?
                .is_some_and(|c| c.photos.iter().any(|p| p.attachment_id == id))
            {
                return Err(CoreError::InUse(
                    "Фото используется в чек-листе. Сначала уберите из него фрагменты этого фото"
                        .into(),
                ));
            }
        }
    }
    Ok(())
}

const TEMPLATES: &str = "checklist_templates";

async fn load(conn: &impl ConnectionTrait) -> Result<ChecklistTemplates, CoreError> {
    let Some(row) = setting::Entity::find_by_id(TEMPLATES).one(conn).await? else {
        return Ok(ChecklistTemplates::default());
    };
    serde_json::from_str(&row.value)
        .map_err(|_| CoreError::Internal("Не удалось прочитать шаблоны чек-листов".into()))
}

impl Core {
    pub async fn checklist_templates(
        &self,
        _actor: &Actor,
    ) -> Result<ChecklistTemplates, CoreError> {
        load(&self.db).await
    }

    /// Один голос за действующий шаблон с каждого неудалённого заказа.
    /// Выдача и повторная запись результата не влияют на частоту и дату приёма.
    pub async fn checklist_template_usage(
        &self,
        actor: &Actor,
        device: &ChecklistDevice,
    ) -> Result<Vec<ChecklistTemplateUsage>, CoreError> {
        let [device_type, brand, model] = device.key("device")?;
        let saved = self
            .checklist_templates(actor)
            .await?
            .templates
            .into_iter()
            .map(|t| t.id)
            .collect();
        let rows = order::Entity::find()
            .select_only()
            .columns([order::Column::ReceivedAt, order::Column::Checklist])
            .filter(order::Column::DeletedAt.is_null())
            .filter(order::Column::Checklist.is_not_null())
            .filter(order::Column::DeviceTypeKey.eq(device_type))
            .filter(order::Column::BrandKey.eq(brand))
            .filter(order::Column::ModelKey.eq(model))
            .into_tuple::<(NaiveDateTime, String)>()
            .all(&self.db)
            .await?;
        let mut counts = HashMap::new();
        for (received_at, text) in rows {
            let Ok(snapshot) = parse(&text) else { continue };
            if let Some(id) = snapshot.checklist.used_template(&saved) {
                let (count, latest) = counts.entry(id).or_insert((0, received_at));
                *count += 1;
                *latest = (*latest).max(received_at);
            }
        }
        let mut sorted: Vec<_> = counts.into_iter().collect();
        sorted.sort_unstable_by(|(id_a, usage_a), (id_b, usage_b)| {
            usage_b.cmp(usage_a).then_with(|| id_a.cmp(id_b))
        });
        Ok(sorted
            .into_iter()
            .map(|(id, (count, _))| ChecklistTemplateUsage { id, count })
            .collect())
    }

    pub async fn save_checklist_templates(
        &self,
        actor: &Actor,
        mut data: ChecklistTemplates,
    ) -> Result<ChecklistTemplates, CoreError> {
        actor.require(Permission::SettingsManage)?;
        if data.templates.len() > 64 {
            return Err(invalid("templates", "Можно сохранить до 64 шаблонов"));
        }
        let mut ids = HashSet::new();
        for template in &data.templates {
            template.validate("templates")?;
            if !ids.insert(&template.id) {
                return Err(invalid(
                    "templates",
                    "Шаблоны должны иметь разные идентификаторы",
                ));
            }
        }
        let tx = self.begin_write().await?;
        let current = load(&tx).await?;
        if current.templates == data.templates {
            tx.commit().await?;
            return Ok(current);
        }
        if current.version != data.version {
            return Err(CoreError::Conflict {
                entity: "шаблоны чек-листов",
                id: 1,
                current_version: current.version,
            });
        }
        data.version += 1;
        crate::settings::put(&tx, TEMPLATES, &json!(data)).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "checklist_templates.updated",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: "Изменены шаблоны чек-листов".into(),
                details: Some(json!({"version":data.version,"count":data.templates.len()})),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{ClientRef, NewClient, NewOrder, SystemClock};
    use sea_orm::sea_query::Expr;
    use std::sync::Arc;

    #[tokio::test]
    async fn usage_recovers_with_orders_and_skips_corrupt_snapshots() -> Result<(), CoreError> {
        for (_, db) in mw_db::testing::all_backends().await {
            let core = Core::open(db, Arc::new(SystemClock), "UTC").await?;
            let who = Actor::unrestricted("Мастер");
            let device = ChecklistDevice {
                device_type: "Ноутбук".into(),
                brand: "Тест".into(),
                model: "X550".into(),
            };
            let data = json!({
                "template":{"id":"laptop","name":"Ноутбук","items":[
                    {"key":"screen","label":"Экран","group":"Корпус","icon":"display"}
                ]},
                "results":[],"photos":[],"note":"Проверить при выдаче"
            });
            let new = NewOrder {
                client: ClientRef::New(NewClient {
                    full_name: "Тест".into(),
                    ..Default::default()
                }),
                device_type: device.device_type.clone(),
                brand: device.brand.clone(),
                model: device.model.clone(),
                malfunction: "Экран".into(),
                checklist: Some(serde_json::from_value(data.clone()).unwrap()),
                ..Default::default()
            };
            let restored = core.create_order(&who, new.clone()).await?;
            core.delete_order(&who, restored.id, restored.version)
                .await?;
            assert!(
                core.checklist_template_usage(&who, &device)
                    .await?
                    .is_empty()
            );
            let mut broken = json!({"checklist":data,"stamp":restored.checklist_stamp});
            broken["checklist"]["results"] = json!([{"key":"lost","status":"ok","note":""}]);
            for text in ["{".to_owned(), broken.to_string()] {
                let damaged = core.create_order(&who, new.clone()).await?;
                let tx = core.begin_write().await?;
                order::Entity::update_many()
                    .col_expr(order::Column::Checklist, Expr::value(text))
                    .filter(order::Column::Id.eq(damaged.id))
                    .exec(&tx)
                    .await?;
                tx.commit().await?;
            }
            let tx = core.begin_write().await?;
            order::Entity::update_many()
                .col_expr(order::Column::DeletedAt, Expr::value(None::<NaiveDateTime>))
                .filter(order::Column::Id.eq(restored.id))
                .exec(&tx)
                .await?;
            tx.commit().await?;
            let usage = core.checklist_template_usage(&who, &device).await?;
            assert_eq!(json!(usage), json!([{"id":"laptop","count":1}]));
        }
        Ok(())
    }
}
