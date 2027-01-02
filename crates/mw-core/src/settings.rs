use std::collections::{BTreeMap, HashSet};

use chrono_tz::Tz;
use mw_db::entity::{service_point, setting};
use mw_domain::act_terms::TermsValue;
use mw_domain::dictionary::DictionaryKind;
use mw_domain::issue::IssueRequirement;
use mw_domain::links::{FirmLink, default_links, normalize_links};
use mw_domain::permission::Permission;
use mw_domain::search::normalize_search;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::core::begin_write_on;
use crate::master_rates::{GENERAL, Schedule};
use crate::{Actor, Core, CoreError, EditVia, NewAuditEntry, write_audit};

const CLIENT_PART_WARRANTY: &str =
    "На эту запчасть гарантия сервисного центра не распространяется.";

// Прежние серверы отклоняют весь список firm_links при неизвестном поле.
// Адреса и значки пишем в одной транзакции, снаружи это одно поле настроек.
const FIRM_LINK_ICONS: &str = "firm_link_icons";

/// Настройки предприятия. Хранятся по строке на поле в таблице `settings` (ключ — имя поля,
/// значение — JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct AppSettings {
    /// Знак валюты.
    pub currency_symbol: String,
    /// Процент мастера, 0–100.
    pub master_percent: u8,
    /// Через сколько суток диагностика считается просроченной.
    pub diagnostics_overdue_days: u16,
    /// Через сколько суток готовый, но не выданный заказ считается «давно готовым».
    pub ready_stale_days: u16,
    /// Гарантия по умолчанию — печатный текст («30 дней»).
    pub default_warranty: String,
    /// Требовать заполнения обязательных полей при приёме.
    pub intake_required_fields: bool,
    /// Показывать поле ввода номера заказа партнёра.
    pub show_partner_order_number: bool,
    /// Точка по умолчанию (неархивная); пусто — не выбрана.
    #[schema(required = true)]
    pub default_service_point_id: Option<i64>,
    /// Мастер по умолчанию — активный пользователь с отметкой «Мастер»; пусто — не выбран
    /// (отключённый или без отметки считается не выбранным).
    #[schema(required = true)]
    pub default_master_user_id: Option<i64>,
    /// Название фирмы для печатных форм.
    pub firm_name: String,
    /// Телефон фирмы.
    pub firm_phone: String,
    /// Данные фирмы (адрес, часы работы).
    pub firm_details: String,
    /// Реквизиты фирмы.
    pub firm_legal_details: String,
    /// Ссылки фирмы для QR-кодов: встроенные и свои, не больше 20.
    pub firm_links: Vec<FirmLink>,
    /// Сайт, на котором доступен /status. Пустая строка отключает показ статуса.
    pub status_url: String,
    /// Условия приёма (текст акта приёма).
    pub intake_terms: String,
    /// Общая нумерация, заголовок и приписка для условий приёма.
    #[serde(default)]
    #[schema(required = true)]
    pub intake_terms_formatted: bool,
    /// Условия выдачи (текст акта выдачи).
    pub issue_terms: String,
    /// Общая нумерация, заголовок и приписка для условий выдачи.
    #[serde(default)]
    #[schema(required = true)]
    pub issue_terms_formatted: bool,
    /// Оговорка в акте выдачи о запчасти, которую предоставил клиент.
    pub client_part_warranty: String,
    /// Часовой пояс предприятия (имя IANA).
    pub timezone: String,
    /// Код региона для новых телефонов клиента или «none» для ввода без префикса.
    pub phone_country: String,
    /// Что должно быть заполнено в заказе перед выдачей: весь набор требований, пусто — ничего.
    /// Набор, всегда в порядке перечисления `IssueRequirement`.
    pub issue_required: Vec<IssueRequirement>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            currency_symbol: "₽".to_owned(),
            master_percent: 50,
            diagnostics_overdue_days: 4,
            ready_stale_days: 30,
            default_warranty: "30 дней".to_owned(),
            intake_required_fields: true,
            show_partner_order_number: true,
            default_service_point_id: None,
            default_master_user_id: None,
            firm_name: String::new(),
            firm_phone: String::new(),
            firm_details: String::new(),
            firm_legal_details: String::new(),
            firm_links: default_links(),
            status_url: String::new(),
            intake_terms: String::new(),
            intake_terms_formatted: false,
            issue_terms: String::new(),
            issue_terms_formatted: false,
            client_part_warranty: CLIENT_PART_WARRANTY.into(),
            timezone: "UTC".to_owned(),
            phone_country: "RU".to_owned(),
            issue_required: vec![
                IssueRequirement::FinalPrice,
                IssueRequirement::WorkDone,
                IssueRequirement::Master,
            ],
        }
    }
}

/// Исходный договор и новое оформление. Вместе с проверкой всегда передают текст
/// договора, даже если изменилось только оформление.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TermsGuard {
    pub expected: TermsValue,
    pub formatted: bool,
}

/// Частичное изменение настроек. Непереданное поле не меняется. Для сброса точки по умолчанию передайте `null`.
/// Для изменения `intake_terms` передайте `intake_terms_guard`, для `issue_terms` — `issue_terms_guard`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct SettingsPatch {
    /// Знак валюты.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub currency_symbol: Option<String>,
    /// Процент мастера, 0–100.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub master_percent: Option<u8>,
    /// Через сколько суток диагностика считается просроченной.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub diagnostics_overdue_days: Option<u16>,
    /// Через сколько суток готовый, но не выданный заказ считается «давно готовым».
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub ready_stale_days: Option<u16>,
    /// Гарантия по умолчанию — печатный текст.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub default_warranty: Option<String>,
    /// Требовать заполнения обязательных полей при приёме.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub intake_required_fields: Option<bool>,
    /// Показывать поле ввода номера заказа партнёра.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub show_partner_order_number: Option<bool>,
    /// Точка по умолчанию; `null` — сбросить.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub default_service_point_id: Option<Option<i64>>,
    /// Мастер по умолчанию — активный пользователь с отметкой «Мастер»; `null` — сбросить.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub default_master_user_id: Option<Option<i64>>,
    /// Название фирмы для печатных форм.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub firm_name: Option<String>,
    /// Телефон фирмы.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub firm_phone: Option<String>,
    /// Данные фирмы (адрес, часы работы).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub firm_details: Option<String>,
    /// Реквизиты фирмы.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub firm_legal_details: Option<String>,
    /// Ссылки фирмы для QR-кодов; список заменяется целиком.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub firm_links: Option<Vec<FirmLink>>,
    /// Адрес сайта с https:// без пути или пустая строка для отключения.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub status_url: Option<String>,
    /// Условия приёма (текст акта приёма).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub intake_terms: Option<String>,
    /// Условия выдачи (текст акта выдачи).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub issue_terms: Option<String>,
    /// Оговорка о запчасти клиента. Пустая строка возвращает стандартный текст.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub client_part_warranty: Option<String>,
    /// Часовой пояс предприятия (имя IANA).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub timezone: Option<String>,
    /// Код региона для новых телефонов клиента или «none» для ввода без префикса.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub phone_country: Option<String>,
    /// Что должно быть заполнено в заказе перед выдачей (без повторов, порядок не важен).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub issue_required: Option<Vec<IssueRequirement>>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub intake_terms_guard: Option<TermsGuard>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub issue_terms_guard: Option<TermsGuard>,
}

/// Оставляет в правке только поля, значение которых отличается от текущего.
fn keep_differences(p: &mut SettingsPatch, c: &AppSettings) {
    fn keep<T: PartialEq>(v: &mut Option<T>, cur: &T) {
        if v.as_ref() == Some(cur) {
            *v = None;
        }
    }
    keep(&mut p.currency_symbol, &c.currency_symbol);
    keep(&mut p.master_percent, &c.master_percent);
    keep(&mut p.diagnostics_overdue_days, &c.diagnostics_overdue_days);
    keep(&mut p.ready_stale_days, &c.ready_stale_days);
    keep(&mut p.default_warranty, &c.default_warranty);
    keep(&mut p.intake_required_fields, &c.intake_required_fields);
    keep(
        &mut p.show_partner_order_number,
        &c.show_partner_order_number,
    );
    keep(&mut p.default_service_point_id, &c.default_service_point_id);
    keep(&mut p.default_master_user_id, &c.default_master_user_id);
    keep(&mut p.firm_name, &c.firm_name);
    keep(&mut p.firm_phone, &c.firm_phone);
    keep(&mut p.firm_details, &c.firm_details);
    keep(&mut p.firm_legal_details, &c.firm_legal_details);
    keep(&mut p.firm_links, &c.firm_links);
    keep(&mut p.status_url, &c.status_url);
    keep(&mut p.client_part_warranty, &c.client_part_warranty);
    keep(&mut p.timezone, &c.timezone);
    keep(&mut p.phone_country, &c.phone_country);
    keep(&mut p.issue_required, &c.issue_required);
}

/// Договор сравниваем целиком, не преобразуя переносы, разметку и пробелы.
/// Оба отказа возвращаем вместе, чтобы старый клиент мог повторить остальные поля.
fn check_terms(p: &mut SettingsPatch, current: &AppSettings) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    for (field, text, guard, saved, formatted) in [
        (
            "intake_terms",
            &mut p.intake_terms,
            &mut p.intake_terms_guard,
            &current.intake_terms,
            current.intake_terms_formatted,
        ),
        (
            "issue_terms",
            &mut p.issue_terms,
            &mut p.issue_terms_guard,
            &current.issue_terms,
            current.issue_terms_formatted,
        ),
    ] {
        let Some(next) = text.as_ref() else {
            if guard.is_some() {
                errors.push(FieldError::required(field));
            }
            continue;
        };
        // Повтор сохранённого значения допустим и из старого окна, и без проверки.
        if next == saved && guard.as_ref().is_none_or(|g| g.formatted == formatted) {
            *text = None;
            *guard = None;
            continue;
        }
        let Some(g) = guard else {
            errors.push(FieldError::with_message(
                field,
                "update_required",
                "Обновите программу на этом рабочем месте, чтобы изменить условия обслуживания",
            ));
            continue;
        };
        if g.expected.text != *saved || g.expected.formatted != formatted {
            return Err(CoreError::TermsConflict);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}

/// «Обязательно при выдаче» — набор: в порядке перечисления, так что тот же набор в другом
/// порядке равен сохранённому. Повторы остаются — их отклоняет проверка правки.
fn in_enum_order(mut list: Vec<IssueRequirement>) -> Vec<IssueRequirement> {
    list.sort_unstable();
    list
}

pub(crate) fn parse_timezone(name: &str) -> Tz {
    name.parse().unwrap_or(Tz::UTC)
}

fn get<T: serde::de::DeserializeOwned>(rows: &[setting::Model], key: &str) -> Option<T> {
    let row = rows.iter().find(|r| r.key == key)?;
    serde_json::from_str(&row.value).ok()
}

/// Адрес задаёт администратор. Заголовки входящего запроса не влияют на ссылку в QR.
fn status_origin(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Some(String::new());
    }
    let authority = raw.trim_end_matches('/').split_once("://")?.1;
    if raw.len() > 500
        || authority.contains(['/', '\\', '@', '?', '#'])
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let url = url::Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.has_host()).then(|| url.origin().ascii_serialization())
}

/// Базовые настройки без историй ставок. master_percent — исходное значение.
pub(crate) async fn load(conn: &impl ConnectionTrait) -> Result<AppSettings, CoreError> {
    let rows = setting::Entity::find()
        .filter(setting::Column::Key.not_like(format!("{GENERAL}%")))
        .filter(setting::Column::Key.not_like(format!("{}%", crate::context_menus::KEY_PREFIX)))
        .filter(setting::Column::Key.ne("order_finance"))
        .all(conn)
        .await?;
    let d = AppSettings::default();
    let mut loaded = AppSettings {
        currency_symbol: get(&rows, "currency_symbol").unwrap_or(d.currency_symbol),
        master_percent: get(&rows, "master_percent").unwrap_or(d.master_percent),
        diagnostics_overdue_days: get(&rows, "diagnostics_overdue_days")
            .unwrap_or(d.diagnostics_overdue_days),
        ready_stale_days: get(&rows, "ready_stale_days").unwrap_or(d.ready_stale_days),
        default_warranty: get(&rows, "default_warranty").unwrap_or(d.default_warranty),
        intake_required_fields: get(&rows, "intake_required_fields")
            .unwrap_or(d.intake_required_fields),
        show_partner_order_number: get(&rows, "show_partner_order_number")
            .unwrap_or(d.show_partner_order_number),
        default_service_point_id: get(&rows, "default_service_point_id")
            .unwrap_or(d.default_service_point_id),
        default_master_user_id: get(&rows, "default_master_user_id")
            .unwrap_or(d.default_master_user_id),
        firm_name: get(&rows, "firm_name").unwrap_or(d.firm_name),
        firm_phone: get(&rows, "firm_phone").unwrap_or(d.firm_phone),
        firm_details: get(&rows, "firm_details").unwrap_or(d.firm_details),
        firm_legal_details: get(&rows, "firm_legal_details").unwrap_or(d.firm_legal_details),
        firm_links: get(&rows, "firm_links").unwrap_or(d.firm_links),
        status_url: get::<String>(&rows, "status_url")
            .as_deref()
            .and_then(status_origin)
            .unwrap_or_default(),
        intake_terms: get(&rows, "intake_terms").unwrap_or(d.intake_terms),
        intake_terms_formatted: get(&rows, "intake_terms_formatted").unwrap_or_default(),
        issue_terms: get(&rows, "issue_terms").unwrap_or(d.issue_terms),
        issue_terms_formatted: get(&rows, "issue_terms_formatted").unwrap_or_default(),
        client_part_warranty: get(&rows, "client_part_warranty").unwrap_or(d.client_part_warranty),
        timezone: get(&rows, "timezone").unwrap_or(d.timezone),
        phone_country: get(&rows, "phone_country").unwrap_or(d.phone_country),
        // Записанное раньше в другом порядке или с повтором читается как набор.
        issue_required: get::<Vec<IssueRequirement>>(&rows, "issue_required")
            .map(|mut list| {
                list.sort_unstable();
                list.dedup();
                list
            })
            .unwrap_or(d.issue_required),
    };
    if let Some(mut icons) = get::<BTreeMap<String, String>>(&rows, FIRM_LINK_ICONS) {
        for link in &mut loaded.firm_links {
            link.qr_icon = icons.remove(&link.id);
        }
    }
    // Точка по умолчанию, которая в архиве или которой нет, считается не выбранной.
    if let Some(id) = loaded.default_service_point_id {
        let live = service_point::Entity::find_by_id(id)
            .filter(service_point::Column::Archived.eq(false))
            .one(conn)
            .await?
            .is_some();
        if !live {
            loaded.default_service_point_id = None;
        }
    }
    // Мастер по умолчанию, которого отключили, сняли отметку «Мастер» или которого нет, считается
    // не выбранным.
    if let Some(id) = loaded.default_master_user_id
        && crate::orders::available_master(conn, id).await?.is_none()
    {
        loaded.default_master_user_id = None;
    }
    Ok(loaded)
}

pub(crate) async fn put(
    conn: &impl ConnectionTrait,
    key: &str,
    value: &Value,
) -> Result<(), CoreError> {
    let row = setting::ActiveModel {
        key: Set(key.to_owned()),
        value: Set(value.to_string()),
    };
    setting::Entity::insert(row)
        .on_conflict(
            OnConflict::column(setting::Column::Key)
                .update_column(setting::Column::Value)
                .to_owned(),
        )
        .exec_without_returning(conn)
        .await?;
    Ok(())
}

/// Гарантия по умолчанию следует за значением справочника: при переименовании или объединении
/// настройка, совпадающая (по `normalize_search`) с одним из прежних значений `from`, получает
/// значение `to` — в той же транзакции, с записью журнала. Возвращает новые настройки для кэша
/// `Core` (его обновляют после фиксации) или `None`, если ничего не изменилось. Мастер по умолчанию
/// — пользователь, за справочником он не следует.
pub(crate) async fn follow_dictionary_value(
    tx: &DatabaseTransaction,
    core: &Core,
    actor: &Actor,
    kind: DictionaryKind,
    from: &HashSet<String>,
    to: &str,
) -> Result<Option<AppSettings>, CoreError> {
    let (key, label) = match kind {
        DictionaryKind::Warranty => ("default_warranty", "гарантия по умолчанию"),
        _ => return Ok(None),
    };
    let current = load(tx).await?;
    let value = &current.default_warranty;
    let key_of = normalize_search(value);
    if value == to || key_of.is_empty() || !from.contains(&key_of) {
        return Ok(None);
    }
    put(tx, key, &json!(to)).await?;
    let via = EditVia::Dictionary;
    write_audit(
        tx,
        core.now(),
        actor,
        NewAuditEntry {
            action: "settings.updated",
            order_id: None,
            client_id: None,
            stock_item_id: None,
            summary: format!("Изменены настройки: {label}{}", via.suffix_ru()),
            details: Some(json!({ key: to })),
        },
    )
    .await?;
    Ok(Some(load(tx).await?))
}

/// Общие настройки и расписание обновляются вместе. Будущие ставки становятся
/// действующими при чтении, без фоновых задач и перезапуска сервера.
pub(crate) struct CachedSettings {
    pub(crate) base: AppSettings,
    general: Schedule,
    pub(crate) support_scope: String,
}

impl CachedSettings {
    async fn new(tx: &DatabaseTransaction, base: AppSettings) -> Result<Self, CoreError> {
        Ok(Self {
            base,
            general: Schedule::load(tx, None).await?,
            support_scope: crate::support::ensure_scope(tx).await?,
        })
    }

    pub(crate) fn at(&self, now: chrono::NaiveDateTime) -> AppSettings {
        let mut current = self.base.clone();
        current.master_percent = self.general.percent(now, current.master_percent);
        current
    }
}

impl Core {
    /// Фиксирует транзакцию записи и кладёт в кэш настройки, прочитанные в ней (`None` — кэш не
    /// трогаем). Кэш обновляется, пока держится `settings_gate`, взятый ДО фиксации: следующий
    /// писатель, начавшийся сразу после фиксации, дойдёт до своего `commit_with_settings` только
    /// после того, как мы положим своё значение, поэтому кэш всегда равен последнему
    /// зафиксированному.
    pub(crate) async fn commit_with_settings(
        &self,
        tx: DatabaseTransaction,
        settings: Option<AppSettings>,
    ) -> Result<(), CoreError> {
        let Some(settings) = settings else {
            tx.commit().await?;
            return Ok(());
        };
        let settings = CachedSettings::new(&tx, settings).await?;
        let _gate = self.settings_gate.lock().await;
        tx.commit().await?;
        #[cfg(test)]
        tests::pause_after_commit(settings.at(self.now()).master_percent).await;
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = settings;
        Ok(())
    }
}

/// Загружает настройки; если пояса ещё нет в БД, сохраняет системный (неверный → UTC).
pub(crate) async fn ensure_timezone(
    db: &sea_orm::DatabaseConnection,
    system_timezone: &str,
) -> Result<CachedSettings, CoreError> {
    let tx = begin_write_on(db).await?;
    if setting::Entity::find_by_id("timezone")
        .one(&tx)
        .await?
        .is_none()
    {
        let name = if system_timezone.parse::<Tz>().is_ok() {
            system_timezone
        } else {
            "UTC"
        };
        put(&tx, "timezone", &json!(name)).await?;
    }
    let loaded = CachedSettings::new(&tx, load(&tx).await?).await?;
    tx.commit().await?;
    Ok(loaded)
}

/// `point_exists` — найдена ли неархивная точка, на которую указывает патч (если указывает);
/// `master_exists` — так же для мастера по умолчанию (активный пользователь с отметкой «Мастер»).
pub(crate) fn validate(
    p: &SettingsPatch,
    point_exists: bool,
    master_exists: bool,
) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    if let Some(c) = &p.currency_symbol {
        let n = c.chars().count();
        if n == 0 {
            errors.push(FieldError::required("currency_symbol"));
        } else if n > 8 {
            errors.push(FieldError::new("currency_symbol", "out_of_range"));
        }
    }
    if p.master_percent.is_some_and(|v| v > 100) {
        errors.push(FieldError::new("master_percent", "out_of_range"));
    }
    if p.diagnostics_overdue_days
        .is_some_and(|v| !(1..=365).contains(&v))
    {
        errors.push(FieldError::new("diagnostics_overdue_days", "out_of_range"));
    }
    if p.ready_stale_days.is_some_and(|v| !(1..=365).contains(&v)) {
        errors.push(FieldError::new("ready_stale_days", "out_of_range"));
    }
    if matches!(p.default_service_point_id, Some(Some(_))) && !point_exists {
        errors.push(FieldError::new("default_service_point_id", "invalid"));
    }
    if matches!(p.default_master_user_id, Some(Some(_))) && !master_exists {
        errors.push(crate::orders::master_unavailable("default_master_user_id"));
    }
    if p.phone_country
        .as_deref()
        .is_some_and(|code| code != "none" && mw_domain::phone::calling_code(code).is_none())
    {
        errors.push(FieldError::new("phone_country", "invalid"));
    }
    if p.timezone
        .as_deref()
        .is_some_and(|t| t.parse::<Tz>().is_err())
    {
        errors.push(FieldError::new("timezone", "invalid"));
    }
    if let Some(list) = &p.issue_required {
        let unique: HashSet<_> = list.iter().collect();
        if unique.len() != list.len() {
            errors.push(FieldError::new("issue_required", "invalid"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}

impl Core {
    pub async fn update_settings(
        &self,
        actor: &Actor,
        patch: SettingsPatch,
    ) -> Result<AppSettings, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let mut patch = patch;
        for text in [
            &mut patch.default_warranty,
            &mut patch.firm_name,
            &mut patch.firm_phone,
            &mut patch.firm_details,
            &mut patch.firm_legal_details,
            &mut patch.client_part_warranty,
        ]
        .into_iter()
        .flatten()
        {
            *text = text.trim().to_owned();
        }

        if patch.client_part_warranty.as_deref() == Some("") {
            patch.client_part_warranty = Some(CLIENT_PART_WARRANTY.into());
        }
        if let Some(raw) = &patch.status_url {
            patch.status_url = Some(status_origin(raw).ok_or_else(|| {
                CoreError::Validation(vec![FieldError::new("status_url", "invalid")])
            })?);
        }
        patch.issue_required = patch.issue_required.map(in_enum_order);
        if let Some(list) = patch.firm_links.take() {
            patch.firm_links = Some(normalize_links(list).map_err(CoreError::Validation)?);
        }

        let tx = self.begin_write().await?;
        let mut cached = CachedSettings::new(&tx, load(&tx).await?).await?;
        // Если одним запросом меняют пояс и процент, назначаем ставку по новым часам.
        let timezone = patch.timezone.as_deref().unwrap_or(&cached.base.timezone);
        let now = Self::in_timezone(self.now_utc(), timezone);
        let current = cached.at(now);
        // Правило «правка без изменений»: проверяем только то, что действительно отличается.
        check_terms(&mut patch, &current)?;
        keep_differences(&mut patch, &current);
        let point_exists = match patch.default_service_point_id {
            Some(Some(id)) => service_point::Entity::find_by_id(id)
                .filter(service_point::Column::Archived.eq(false))
                .one(&tx)
                .await?
                .is_some(),
            _ => true,
        };
        let master_exists = match patch.default_master_user_id {
            Some(Some(id)) => crate::orders::available_master(&tx, id).await?.is_some(),
            _ => true,
        };
        validate(&patch, point_exists, master_exists)?;
        let mut changes = serde_json::Map::new();
        let mut names = Vec::new();
        let mut apply = |key: &'static str, label: &'static str, differs: bool, value: Value| {
            if differs {
                names.push(label);
                changes.insert(key.to_owned(), value);
            }
        };
        if let Some(v) = &patch.currency_symbol {
            apply(
                "currency_symbol",
                "валюта",
                *v != current.currency_symbol,
                json!(v),
            );
        }
        if let Some(v) = patch.master_percent {
            apply(
                "master_percent",
                "процент мастера",
                v != current.master_percent,
                json!(v),
            );
        }
        if let Some(v) = patch.diagnostics_overdue_days {
            apply(
                "diagnostics_overdue_days",
                "срок диагностики",
                v != current.diagnostics_overdue_days,
                json!(v),
            );
        }
        if let Some(v) = patch.ready_stale_days {
            apply(
                "ready_stale_days",
                "срок «давно готов»",
                v != current.ready_stale_days,
                json!(v),
            );
        }
        if let Some(v) = &patch.default_warranty {
            apply(
                "default_warranty",
                "гарантия по умолчанию",
                *v != current.default_warranty,
                json!(v),
            );
        }
        if let Some(v) = patch.intake_required_fields {
            apply(
                "intake_required_fields",
                "обязательные поля приёма",
                v != current.intake_required_fields,
                json!(v),
            );
        }
        if let Some(v) = patch.show_partner_order_number {
            apply(
                "show_partner_order_number",
                "показ поля номера заказа партнёра",
                v != current.show_partner_order_number,
                json!(v),
            );
        }
        if let Some(v) = patch.default_service_point_id {
            apply(
                "default_service_point_id",
                "точка по умолчанию",
                v != current.default_service_point_id,
                json!(v),
            );
        }
        if let Some(v) = patch.default_master_user_id {
            apply(
                "default_master_user_id",
                "мастер по умолчанию",
                v != current.default_master_user_id,
                json!(v),
            );
        }
        if let Some(v) = &patch.firm_name {
            apply(
                "firm_name",
                "название фирмы",
                *v != current.firm_name,
                json!(v),
            );
        }
        if let Some(v) = &patch.firm_phone {
            apply(
                "firm_phone",
                "телефон фирмы",
                *v != current.firm_phone,
                json!(v),
            );
        }
        if let Some(v) = &patch.firm_details {
            apply(
                "firm_details",
                "данные фирмы",
                *v != current.firm_details,
                json!(v),
            );
        }
        if let Some(v) = &patch.firm_legal_details {
            apply(
                "firm_legal_details",
                "реквизиты",
                *v != current.firm_legal_details,
                json!(v),
            );
        }
        let mut link_icons = None;
        if let Some(links) = &mut patch.firm_links {
            // keep_differences уже сравнил список вместе со значками.
            let icons: BTreeMap<_, _> = links
                .iter_mut()
                .filter_map(|link| Some((link.id.clone(), link.qr_icon.take()?)))
                .collect();
            if !icons.is_empty() || current.firm_links.iter().any(|link| link.qr_icon.is_some()) {
                link_icons = Some(icons);
            }
            apply("firm_links", "ссылки для QR-кодов", true, json!(links));
        }
        if let Some(v) = &patch.status_url {
            apply(
                "status_url",
                "сайт для проверки статуса заказа",
                true,
                json!(v),
            );
        }
        if let Some(v) = &patch.intake_terms {
            apply(
                "intake_terms",
                "условия приёма",
                *v != current.intake_terms,
                json!(v),
            );
        }
        if let Some(v) = &patch.issue_terms {
            apply(
                "issue_terms",
                "условия выдачи",
                *v != current.issue_terms,
                json!(v),
            );
        }
        if let Some(g) = &patch.intake_terms_guard {
            apply(
                "intake_terms_formatted",
                "оформление условий приёма",
                g.formatted != current.intake_terms_formatted,
                json!(g.formatted),
            );
        }
        if let Some(g) = &patch.issue_terms_guard {
            apply(
                "issue_terms_formatted",
                "оформление условий выдачи",
                g.formatted != current.issue_terms_formatted,
                json!(g.formatted),
            );
        }
        if let Some(v) = &patch.client_part_warranty {
            apply(
                "client_part_warranty",
                "гарантия на запчасть клиента",
                true,
                json!(v),
            );
        }
        if let Some(v) = &patch.phone_country {
            apply(
                "phone_country",
                "телефонный код страны",
                *v != current.phone_country,
                json!(v),
            );
        }
        if let Some(v) = &patch.timezone {
            apply("timezone", "часовой пояс", *v != current.timezone, json!(v));
        }
        if let Some(v) = &patch.issue_required {
            apply(
                "issue_required",
                "обязательно при выдаче",
                *v != current.issue_required,
                json!(v),
            );
        }
        if changes.is_empty() {
            return Ok(current);
        }
        if let Some(percent) = patch.master_percent {
            cached
                .general
                .set_general(&tx, cached.base.master_percent, now, percent)
                .await?;
        }
        // Рисунки сохраняем отдельно, чтобы байты PNG не попадали в журнал.
        if let Some(icons) = link_icons {
            put(&tx, FIRM_LINK_ICONS, &json!(icons)).await?;
        }
        for (key, value) in &changes {
            if key != "master_percent" {
                put(&tx, key, value).await?;
            }
        }
        cached.base = load(&tx).await?;
        // В журнал попадают названия изменённых договоров, без самого текста.
        changes.remove("intake_terms");
        changes.remove("issue_terms");
        let rates_changed = changes.contains_key("master_percent");
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "settings.updated",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Изменены настройки: {}", names.join(", ")),
                details: Some(Value::Object(changes)),
            },
        )
        .await?;
        // Следующая правка в очереди сравнит договор с ответом именно этой записи.
        let result = cached.at(now);
        self.commit_with_settings(tx, Some(cached.base)).await?;
        if rates_changed {
            self.order_updates.send_replace(());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::sync::Notify;

    use crate::{Actor, Core, FixedClock, SettingsPatch};

    /// Запись с этим `master_percent` остановится после `commit`, до записи в кэш: сообщит
    /// `reached` и подождёт `release` (один раз).
    struct Pause {
        percent: u8,
        reached: Arc<Notify>,
        release: Arc<Notify>,
    }
    static PAUSE_AFTER_COMMIT: Mutex<Vec<Pause>> = Mutex::new(Vec::new());

    pub(super) async fn pause_after_commit(percent: u8) {
        let pause = {
            let mut guard = PAUSE_AFTER_COMMIT.lock().unwrap();
            let at = guard.iter().position(|p| p.percent == percent);
            at.map(|i| guard.remove(i))
        };
        if let Some(p) = pause {
            p.reached.notify_one();
            p.release.notified().await;
        }
    }

    async fn write(core: &Core, percent: u8) {
        core.update_settings(
            &Actor::unrestricted("Тест"),
            SettingsPatch {
                master_percent: Some(percent),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    /// Запись A зафиксирована, но ещё не положила значение в кэш; запись B начинается после
    /// её фиксации. Кэш после обеих равен последнему зафиксированному (B), то есть базе.
    #[tokio::test]
    async fn cache_equals_the_last_committed_write_even_if_an_earlier_one_is_slow() {
        for (label, db) in mw_db::testing::all_backends().await {
            let clock = Arc::new(FixedClock::new(chrono::Utc::now()));
            let core = Core::open(db.clone(), clock.clone(), "UTC").await.unwrap();
            let (a, b) = (61u8, 62u8);
            let reached = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            PAUSE_AFTER_COMMIT.lock().unwrap().push(Pause {
                percent: a,
                reached: reached.clone(),
                release: release.clone(),
            });
            let first = {
                let core = core.clone();
                tokio::spawn(async move { write(&core, a).await })
            };
            reached.notified().await;
            // A в базе, в кэше ещё нет. B берёт блокировку записи (свободна) и доходит до
            // фиксации: с `settings_gate` она ждёт A, без него — обгоняет и кладёт своё значение.
            let second = {
                let core = core.clone();
                tokio::spawn(async move { write(&core, b).await })
            };
            tokio::time::sleep(Duration::from_millis(300)).await;
            release.notify_one();
            first.await.unwrap();
            second.await.unwrap();
            let stored = Core::open(db, clock, "UTC").await.unwrap();
            assert_eq!(stored.settings().master_percent, b, "{label}");
            assert_eq!(core.settings().master_percent, b, "{label}: кэш устарел");
        }
    }
}
