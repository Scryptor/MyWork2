//! Типы самого HTTP-слоя.

use std::fmt;

use chrono::{NaiveDate, NaiveDateTime};
use mw_core::User;
use mw_domain::document_template::Template;
use mw_domain::permission::PermissionSet;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::{IntoParams, ToSchema};

/// Сведения о сервере; доступны без входа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct ServerInfo {
    /// Доступны журнал кассы и выбор точки платежа.
    #[serde(default)]
    #[schema(required = true)]
    pub cash_ledger: bool,
    /// Расшифровка остатка на начало периода.
    #[serde(default)]
    #[schema(required = true)]
    pub cash_opening: bool,
    /// Сверка предоплат после переноса из MyWork 2 и выбор их учёта при импорте.
    #[serde(default)]
    #[schema(required = true)]
    pub legacy_cash_review: bool,
    /// Скрытие и восстановление промежуточных переходов в карточке заказа.
    #[serde(default)]
    #[schema(required = true)]
    pub status_visibility: bool,
    /// Явный выбор IMEI или S/N при приёме и правке заказа.
    #[serde(default)]
    #[schema(required = true)]
    pub serial_kind: bool,
    /// Списание, возврат поставщику и закупка одной операцией вместе с кассой.
    #[serde(default)]
    #[schema(required = true)]
    pub stock_operations: bool,
    /// Доступны справочник поставщиков, импорт, создание копий и серий позиций.
    #[serde(default)]
    #[schema(required = true)]
    pub stock_catalog: bool,
    /// Постоянный идентификатор установки из мастера VPS.
    #[serde(default)]
    #[schema(required = true)]
    pub vps_id: Option<String>,
    /// Всегда `mw`.
    pub app: String,
    /// Версия сервера.
    pub version: String,
    /// Версия API (путь `/api/v{N}`).
    pub api_version: u32,
    /// Нужен ли вход: `false` только в режиме без входа на локальном адресе.
    pub auth_required: bool,
    /// Есть ли в базе активные пользователи.
    pub has_users: bool,
    /// Нужна ли начальная настройка: нет отметки «настроено» и в базе нет заказов, клиентов и импортов.
    pub setup_required: bool,
    /// Текущее время предприятия (местное, без смещения), как все даты API.
    pub server_time: String,
    // При создании позиции можно оплатить первую партию в той же команде.
    #[serde(default)]
    #[schema(required = true)]
    pub stock_entry_purchase: bool,
    // Возврат денег и уступка из гарантийного заказа.
    #[serde(default)]
    #[schema(required = true)]
    pub warranty_refund: bool,
    // Сервер поддерживает термопечать. Включение проверяется отдельно для мастерской.
    #[serde(default)]
    #[schema(required = true)]
    pub thermal_labels: bool,
    // Общий значок QR-кода для ссылки и его отключение в одном блоке.
    #[serde(default)]
    #[schema(required = true)]
    pub firm_link_icons: bool,
}

/// Вход в программу.
#[derive(Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    /// Логин; регистр и крайние пробелы не важны.
    pub login: String,
    /// Пароль.
    pub password: String,
    /// Название устройства для списка сеансов (например, «Касса»); может быть пустым.
    pub device_label: String,
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("login", &self.login)
            .field("password", &"***")
            .field("device_label", &self.device_label)
            .finish()
    }
}

/// Результат входа. Токен показывается только один раз.
#[derive(Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct LoginResponse {
    /// Токен для заголовка `Authorization: Bearer <токен>` (64 hex-символа).
    pub token: String,
    /// Пользователь.
    pub user: User,
    /// Права пользователя.
    pub permissions: PermissionSet,
}

impl fmt::Debug for LoginResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginResponse")
            .field("token", &"***")
            .field("user", &self.user)
            .field("permissions", &self.permissions)
            .finish()
    }
}

/// Кто делает запросы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct CurrentUser {
    /// Номер пользователя; пусто в режиме без входа.
    #[schema(required = true)]
    pub user_id: Option<i64>,
    /// Имя для показа и журнала действий.
    pub name: String,
    /// Права.
    pub permissions: PermissionSet,
    /// Работа без входа (сервер на локальном адресе, пользователей нет).
    pub open_mode: bool,
    /// Отчёт переноса, прерванного до установки файлов. Только для тех, кому доступен отчёт.
    #[schema(required = true)]
    pub interrupted_import: Option<mw_legacy::ImportJob>,
}

/// Смена собственного пароля.
#[derive(Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangePasswordRequest {
    /// Текущий пароль.
    pub current_password: String,
    /// Новый пароль (не короче 4 символов).
    pub new_password: String,
}

impl fmt::Debug for ChangePasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangePasswordRequest")
            .field("current_password", &"***")
            .field("new_password", &"***")
            .finish()
    }
}

/// Разовый выбор состава ручной резервной копии.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct BackupCreateQuery {
    /// Включить папки заказов только в эту копию. По умолчанию выключено.
    pub include_workfiles: Option<bool>,
}

/// Параметр списков с архивными записями.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct IncludeArchived {
    /// Показывать и архивные записи; по умолчанию `false`.
    pub include_archived: Option<bool>,
}

/// Выбор общей или личной истории ставок.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct MasterRatesQuery {
    /// Номер мастера. Без параметра запрос относится к общей ставке.
    #[serde(default, deserialize_with = "master_id")]
    pub master_user_id: Option<i64>,
}

// Пустой master_user_id= не должен переключать запись на общую ставку.
fn master_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    i64::deserialize(d).map(Some)
}

/// Параметр списка значений справочника.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct DictionaryListQuery {
    /// Показывать и архивные значения; по умолчанию `false`.
    pub archived: Option<bool>,
}

/// Сведения для окна «О программе».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct AboutInfo {
    /// Версия программы.
    pub version: String,
    /// СУБД: `SQLite` или `PostgreSQL`.
    pub database: String,
    /// Папка данных; пусто, если сервер её не задал.
    #[schema(required = true)]
    pub data_dir: Option<String>,
    /// Сколько заказов в базе (без удалённых).
    #[ts(type = "number")]
    pub orders: u64,
    /// Сколько клиентов в базе (без удалённых).
    #[ts(type = "number")]
    pub clients: u64,
}

/// Новый порядок записей: все их номера в нужной последовательности.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReorderRequest {
    /// Номера записей в новом порядке; должны совпадать с текущим набором.
    pub ordered_ids: Vec<i64>,
    /// Порядок, который видел экран (все номера); если его тем временем изменили, ошибка
    /// `ordered_ids: stale`, а чужое перемещение не теряется. Можно не передавать.
    #[serde(default)]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub seen_ids: Option<Vec<i64>>,
}

/// Значение справочника.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DictionaryValue {
    /// Текст значения; крайние пробелы убираются.
    pub value: String,
}

/// Новая точка обслуживания.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewServicePoint {
    /// Название точки.
    pub name: String,
}

/// Параметры списка и поиска клиентов.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct ClientListQuery {
    /// Поиск по имени, телефонам и пометкам, адресу, заметке, источнику и отметке «Чёрный список». Пусто — все клиенты.
    pub query: Option<String>,
    /// Поле сортировки; по умолчанию дата последнего заказа, новые сверху, без заказов в конце.
    pub sort: Option<mw_core::ClientSortField>,
    /// Обратный порядок; действует только вместе с `sort`, по умолчанию `false`.
    pub descending: Option<bool>,
    /// Только клиенты, у которых есть похожий (порядок по имени); по умолчанию `false`.
    pub duplicates: Option<bool>,
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

impl ClientListQuery {
    /// Условия списка для ядра.
    pub fn filter(&self) -> mw_core::ClientFilter {
        let sort = match self.sort {
            None => mw_core::ClientSort::default(),
            Some(field) => mw_core::ClientSort {
                field,
                descending: self.descending.unwrap_or(false),
            },
        };
        mw_core::ClientFilter {
            query: self.query.clone().unwrap_or_default(),
            duplicates: self.duplicates.unwrap_or(false),
            sort,
        }
    }
}

/// Параметры выгрузки клиентов: поиск и порядок списка клиентов, без страницы.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct ClientExportQuery {
    /// Поиск по имени, телефонам и пометкам, адресу, заметке, источнику и отметке «Чёрный список». Пусто — все клиенты.
    pub query: Option<String>,
    /// Поле сортировки; по умолчанию дата последнего заказа, новые сверху, без заказов в конце.
    pub sort: Option<mw_core::ClientSortField>,
    /// Обратный порядок; действует только вместе с `sort`, по умолчанию `false`.
    pub descending: Option<bool>,
    /// Только клиенты, у которых есть похожий (порядок по имени); по умолчанию `false`.
    pub duplicates: Option<bool>,
}

impl ClientExportQuery {
    /// Условия для ядра — те же, что строит список клиентов.
    pub fn filter(&self) -> mw_core::ClientFilter {
        ClientListQuery {
            query: self.query.clone(),
            sort: self.sort,
            descending: self.descending,
            duplicates: self.duplicates,
            limit: None,
            offset: None,
        }
        .filter()
    }
}

/// Условия выгрузки контактов: те же поля, что у `ClientExportQuery`, формат и дата добавления.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct ContactsExportQuery {
    /// Формат файла: `csv` (Google Контакты) или `vcard`.
    pub format: mw_core::ContactsFormat,
    /// Поиск по имени, телефонам и пометкам, адресу, заметке, источнику и отметке «Чёрный список». Пусто — все клиенты.
    pub query: Option<String>,
    /// Поле сортировки; по умолчанию дата последнего заказа, новые сверху, без заказов в конце.
    pub sort: Option<mw_core::ClientSortField>,
    /// Обратный порядок; действует только вместе с `sort`, по умолчанию `false`.
    pub descending: Option<bool>,
    /// Только клиенты, у которых есть похожий (порядок по имени); по умолчанию `false`.
    pub duplicates: Option<bool>,
    /// Только клиенты, добавленные с 00:00 этого дня (местное время), включительно.
    pub created_from: Option<NaiveDate>,
}

impl ContactsExportQuery {
    /// Условия для ядра — те же, что у выгрузки клиентов.
    pub fn filter(&self) -> mw_core::ClientFilter {
        ClientExportQuery {
            query: self.query.clone(),
            sort: self.sort,
            descending: self.descending,
            duplicates: self.duplicates,
        }
        .filter()
    }
}

/// Условия отчёта по заказам; пустые `device_type`, `brand` и `source` — без фильтра.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderReportQuery {
    /// Первый день периода по дате выдачи, включительно; без параметра — без нижней границы.
    pub from: Option<NaiveDate>,
    /// Последний день периода по дате выдачи, включительно; без параметра — без верхней границы.
    pub to: Option<NaiveDate>,
    /// Только эта точка обслуживания.
    pub service_point_id: Option<i64>,
    /// Только этот мастер (пользователь).
    pub master_user_id: Option<i64>,
    /// Только этот тип устройства (без учёта регистра).
    pub device_type: Option<String>,
    /// Только этот бренд (без учёта регистра).
    pub brand: Option<String>,
    /// Только этот источник клиентов (без учёта регистра).
    pub source: Option<String>,
    /// Разрез итогов; по умолчанию по мастерам.
    pub group_by: Option<mw_core::ReportGroupBy>,
}

impl OrderReportQuery {
    /// Условия отчёта для ядра.
    pub fn filter(&self) -> mw_core::ReportFilter {
        let text = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
        mw_core::ReportFilter {
            from: self.from,
            to: self.to,
            service_point_id: self.service_point_id,
            master_user_id: self.master_user_id,
            device_type: text(&self.device_type),
            brand: text(&self.brand),
            source: text(&self.source),
            group_by: self.group_by.unwrap_or_default(),
        }
    }
}

/// Приём и выдача за период по местному времени предприятия.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct HandoffReportQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub point_id: Option<i64>,
    pub device_type: Option<String>,
}

impl From<HandoffReportQuery> for mw_core::HandoffFilter {
    fn from(q: HandoffReportQuery) -> Self {
        Self {
            from: q.from,
            to: q.to,
            point_id: q.point_id,
            device_type: q.device_type,
        }
    }
}

/// Действия сотрудника с заказами.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct HandoffDetailsQuery {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub point_id: Option<i64>,
    pub device_type: Option<String>,
    /// Номер учётной записи или open для работы без входа.
    pub person: String,
    pub side: Option<mw_core::HandoffSide>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

fn handoff_actor(value: &str, field: &str) -> Result<mw_core::HandoffActor, mw_core::CoreError> {
    if value == "open" {
        return Ok(mw_core::HandoffActor::Open);
    }
    value
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == value)
        .map(mw_core::HandoffActor::User)
        .ok_or_else(|| {
            mw_core::CoreError::Validation(vec![mw_domain::validation::FieldError::new(
                field, "invalid",
            )])
        })
}

impl HandoffDetailsQuery {
    pub fn into_selection(self) -> Result<mw_core::HandoffSelection, mw_core::CoreError> {
        Ok(mw_core::HandoffSelection {
            filter: mw_core::HandoffFilter {
                from: self.from,
                to: self.to,
                point_id: self.point_id,
                device_type: self.device_type,
            },
            actor: handoff_actor(&self.person, "person")?,
            side: self.side,
        })
    }
}

/// Страница операций, включая общую численность выборки.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct HandoffPage {
    pub items: Vec<mw_core::HandoffRow>,
    pub total: u64,
}

/// Период поступления денег и точка приёма заказов.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct ReceiptsReportQuery {
    /// Первый день периода, включительно; без параметра — без нижней границы.
    pub from: Option<NaiveDate>,
    /// Последний день периода, включительно; без параметра — без верхней границы.
    pub to: Option<NaiveDate>,
    /// Только платежи по заказам, принятым в этой точке.
    pub service_point_id: Option<i64>,
}

/// Параметры отчёта о перемещениях заказов между точками.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct MovesReportQuery {
    /// Первый день периода, включительно; без параметра — без нижней границы.
    pub from: Option<NaiveDate>,
    /// Последний день периода, включительно; без параметра — без верхней границы.
    pub to: Option<NaiveDate>,
    /// Только перемещения из этой точки или в неё.
    pub service_point_id: Option<i64>,
}

impl MovesReportQuery {
    /// Условия отчёта для ядра.
    pub fn filter(&self) -> mw_core::MovesFilter {
        mw_core::MovesFilter {
            from: self.from,
            to: self.to,
            service_point_id: self.service_point_id,
        }
    }
}

/// Вкладка и фильтры списка поручений мастерской.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct AssignmentListQuery {
    /// Вкладка «Мне» (по умолчанию), «Я поручил» или «Все».
    pub scope: Option<mw_core::AssignmentScope>,
    /// Все сроки (по умолчанию), на сегодня или просроченные.
    pub period: Option<mw_core::AssignmentPeriod>,
    /// Только срочные поручения.
    pub urgent: Option<bool>,
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

/// Страница поручений с общим числом записей по заданному фильтру.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct AssignmentPage {
    pub items: Vec<mw_core::Assignment>,
    pub total: u64,
}

/// Подсказки бренда и модели со склада.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct StockDeviceValuesQuery {
    /// Часть названия без учёта регистра, лишних пробелов и различия «ё» и «е».
    pub query: Option<String>,
    /// Точный бренд для поиска моделей. Без бренда или с пустой строкой выдаются бренды.
    pub brand: Option<String>,
}

/// Параметры списка и поиска склада.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct StockListQuery {
    /// Номер точки, 0 — без точки. По умолчанию весь склад.
    pub service_point_id: Option<i64>,
    /// Ветка склада вместе с подкатегориями.
    pub category_id: Option<i64>,
    /// Только позиции без категории.
    pub uncategorized: Option<bool>,
    /// Хотя бы одна штука без ячейки.
    pub unplaced_only: Option<bool>,
    /// Только нулевые остатки.
    pub out_of_stock: Option<bool>,
    /// Слова поиска по наименованию и полям позиции (все должны найтись); без учёта регистра и
    /// «ё». Одно целое число находит ещё позицию с этим номером. Пусто — все позиции.
    pub query: Option<String>,
    /// Только удалённые позиции. Требуются права `stock_view` и `stock_delete`.
    pub deleted: Option<bool>,
    /// Точный бренд без учёта регистра, лишних пробелов и различия «ё» и «е».
    pub brand: Option<String>,
    /// Точная модель по тем же правилам, что и бренд.
    pub model: Option<String>,
    /// Только «Докупить»: остаток ниже порога «Докупить при»; по умолчанию `false`.
    pub restock: Option<bool>,
    /// Код шкафа или ячейки (`B`, `B-2-4`): только позиции оттуда, слова `query` действуют вместе
    /// с ним. Неизвестный код — 422 `place`/`no_such_place`.
    pub place: Option<String>,
    /// Не узнавать код места в `query`, искать его как слова; по умолчанию `false`. Без этого
    /// запрос, равный коду шкафа или ячейки (и с русской раскладки), показывает позиции оттуда.
    pub as_text: Option<bool>,
    /// Поле сортировки; по умолчанию наименование.
    pub sort: Option<mw_core::StockSortField>,
    /// Обратный порядок; по умолчанию `false`.
    pub descending: Option<bool>,
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

impl StockListQuery {
    /// Условия списка для ядра.
    pub fn filter(&self) -> mw_core::StockFilter {
        mw_core::StockFilter {
            service_point_id: self.service_point_id,
            category_id: self.category_id,
            uncategorized: self.uncategorized.unwrap_or(false),
            unplaced_only: self.unplaced_only.unwrap_or(false),
            out_of_stock: self.out_of_stock.unwrap_or(false),
            query: self.query.clone().unwrap_or_default(),
            deleted: self.deleted.unwrap_or(false),
            brand: self.brand.clone(),
            model: self.model.clone(),
            restock: self.restock.unwrap_or(false),
            place: self.place.clone(),
            as_text: self.as_text.unwrap_or(false),
            sort: mw_core::StockSort {
                field: self.sort.unwrap_or_default(),
                descending: self.descending.unwrap_or(false),
            },
        }
    }
}

/// Параметры карты склада: те же условия, что у поиска по складу.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct StockRackQuery {
    /// Номер точки, 0 — без точки. По умолчанию весь склад.
    pub service_point_id: Option<i64>,
    /// Подсветить ячейки с позициями выбранной ветки и её подкатегорий.
    pub category_id: Option<i64>,
    /// Только позиции без категории.
    pub uncategorized: Option<bool>,
    /// Слова поиска, как у списка склада; ячейки с подходящей позицией помечаются.
    pub query: Option<String>,
    /// Только «Докупить»; по умолчанию `false`.
    pub restock: Option<bool>,
    /// Не узнавать код места в `query`; по умолчанию `false`.
    pub as_text: Option<bool>,
}

impl StockRackQuery {
    /// Условия для ядра.
    pub fn filter(&self) -> mw_core::StockFilter {
        mw_core::StockFilter {
            service_point_id: self.service_point_id,
            category_id: self.category_id,
            uncategorized: self.uncategorized.unwrap_or(false),
            query: self.query.clone().unwrap_or_default(),
            restock: self.restock.unwrap_or(false),
            as_text: self.as_text.unwrap_or(false),
            ..Default::default()
        }
    }
}

/// Страница склада.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct StockPage {
    /// Позиции страницы.
    pub items: Vec<mw_core::StockItem>,
    /// Сколько позиций подходит всего.
    pub total: u64,
    /// Канонический код узнанного места (шкаф или ячейка), иначе `null`.
    #[schema(required = true)]
    pub place: Option<String>,
}

impl From<mw_core::StockListing> for StockPage {
    fn from(l: mw_core::StockListing) -> Self {
        Self {
            items: l.items,
            total: l.total,
            place: l.place,
        }
    }
}

/// Телефон для поиска клиентов; в любом написании.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct PhoneQuery {
    /// Телефон, например `8 921 123-45-67`.
    pub phone: String,
}

/// Подбор существующего клиента при приёме заказа.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ClientSuggestionsQuery {
    /// Искать по телефону или по ФИО.
    pub field: mw_core::ClientSuggestionField,
    /// Начало номера или часть ФИО. Явный «+» заменяет выбранный код.
    pub q: String,
    /// Регион для национального ввода или «none» для местного номера.
    #[ts(optional)]
    pub country: Option<String>,
}

/// Имя внутри рабочей папки заказа.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct WorkFileQuery {
    /// Относительное имя с подпапками через «/».
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct DownloadQuery {
    /// Билет, полученный в ответ на POST.
    pub ticket: String,
}

/// Имя загружаемого файла.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AttachmentNameQuery {
    /// Имя файла, как у пользователя: 1–255 знаков.
    pub name: String,
}

/// Правка подписи вложения.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionPatch {
    /// Новая подпись; пустая строка очищает.
    pub caption: String,
}

/// Версия записи, которую правит клиент.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct VersionParam {
    /// Версия записи, которую правит клиент.
    pub version: i64,
}

/// Удаление после проверки предупреждений в карточке заказа.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderDeleteQuery {
    /// Подтверждённая версия заказа.
    pub version: i64,
    /// Сумма оплаты в копейках, в том числе ноль. Включает сверку оплаты и списка списаний.
    pub expected_paid: Option<mw_domain::money::Money>,
    /// Номера строк списания (повторяемый параметр). При заданной сумме отсутствие означает пустой список.
    pub expected_part_ids: Option<Vec<i64>>,
}

/// Страница клиентов.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct ClientPage {
    /// Клиенты страницы.
    pub items: Vec<mw_core::ClientListItem>,
    /// Сколько клиентов подходит всего.
    pub total: u64,
}

impl From<mw_core::Page<mw_core::ClientListItem>> for ClientPage {
    fn from(p: mw_core::Page<mw_core::ClientListItem>) -> Self {
        Self {
            items: p.items,
            total: p.total,
        }
    }
}

/// Параметры выгрузки заказов: фильтры и сортировка списка заказов, без страницы.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderExportQuery {
    /// Приёмщик последнего обращения, ID пользователя или open.
    pub receiver: Option<String>,
    /// Кто выдал устройство после последнего приёма, ID пользователя или open.
    pub issuer: Option<String>,
    /// Выборка из отчёта, ID пользователя или open. Требуется reports_view.
    pub handoff_person: Option<String>,
    pub handoff_side: Option<mw_core::HandoffSide>,
    pub handoff_from: Option<NaiveDate>,
    pub handoff_to: Option<NaiveDate>,
    pub handoff_point_id: Option<i64>,
    pub handoff_device_type: Option<String>,
    /// Слова поиска по тексту заказа и клиента; все слова должны найтись. Пусто — без поиска.
    pub query: Option<String>,
    /// Только эти статусы (параметр можно повторять); пусто — любые.
    pub status_ids: Option<Vec<i64>>,
    /// Только эта точка обслуживания.
    pub service_point_id: Option<i64>,
    /// Только заказы этого клиента.
    pub client_id: Option<i64>,
    /// Нужно ли звонить клиенту; не указано — любые.
    pub need_call: Option<bool>,
    /// Нужны ли запчасти; не указано — любые.
    pub need_parts: Option<bool>,
    /// Выданные или находящиеся в сервисе; по умолчанию любые.
    pub issued: Option<mw_core::IssuedFilter>,
    /// Только с просроченной диагностикой; по умолчанию `false`.
    pub overdue_diagnostics: Option<bool>,
    /// Показывать и удалённые (право `orders_delete`); по умолчанию `false`.
    pub include_deleted: Option<bool>,
    /// Только этот тип устройства (без учёта регистра).
    pub device_type: Option<String>,
    /// Только этот бренд (без учёта регистра).
    pub brand: Option<String>,
    /// Только этот мастер — пользователь.
    pub master_user_id: Option<i64>,
    /// Только мастер с этим именем в заказе (без учёта регистра); для старых сохранённых видов
    /// списка — новый выбор идёт по `master_user_id`.
    pub master: Option<String>,
    /// Принят не раньше (включительно), местное время без смещения.
    pub received_from: Option<NaiveDateTime>,
    /// Принят не позже (включительно), местное время без смещения.
    pub received_to: Option<NaiveDateTime>,
    /// Выдан не раньше (включительно), местное время без смещения.
    pub issued_from: Option<NaiveDateTime>,
    /// Выдан не позже (включительно), местное время без смещения.
    pub issued_to: Option<NaiveDateTime>,
    /// Ручные расходы сервиса равны нулю, независимо от запчастей.
    pub zero_expenses: Option<bool>,
    /// Мастер не назначен.
    pub without_master: Option<bool>,
    /// Выполненные работы ещё не записаны.
    pub without_work: Option<bool>,
    /// Только «давно готовые»; по умолчанию `false`.
    pub stale_ready: Option<bool>,
    /// Поле сортировки; по умолчанию дата приёма, новые сверху.
    pub sort: Option<mw_core::OrderSortField>,
    /// Обратный порядок; действует только вместе с `sort`, по умолчанию `false`.
    pub descending: Option<bool>,
}

impl OrderExportQuery {
    /// Фильтр и порядок для ядра — те же, что строит список заказов.
    pub fn into_filter_and_sort(
        self,
    ) -> Result<(mw_core::OrderFilter, mw_core::OrderSort), mw_core::CoreError> {
        OrderListQuery {
            receiver: self.receiver,
            issuer: self.issuer,
            handoff_person: self.handoff_person,
            handoff_side: self.handoff_side,
            handoff_from: self.handoff_from,
            handoff_to: self.handoff_to,
            handoff_point_id: self.handoff_point_id,
            handoff_device_type: self.handoff_device_type,
            query: self.query,
            status_ids: self.status_ids,
            service_point_id: self.service_point_id,
            client_id: self.client_id,
            need_call: self.need_call,
            need_parts: self.need_parts,
            issued: self.issued,
            overdue_diagnostics: self.overdue_diagnostics,
            include_deleted: self.include_deleted,
            device_type: self.device_type,
            brand: self.brand,
            master_user_id: self.master_user_id,
            master: self.master,
            received_from: self.received_from,
            received_to: self.received_to,
            issued_from: self.issued_from,
            issued_to: self.issued_to,
            zero_expenses: self.zero_expenses,
            without_master: self.without_master,
            without_work: self.without_work,
            stale_ready: self.stale_ready,
            sort: self.sort,
            descending: self.descending,
            limit: None,
            offset: None,
        }
        .into_filter_and_sort()
    }
}

/// Параметры списка заказов: фильтры, сортировка и страница.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderListQuery {
    /// Приёмщик последнего обращения, ID пользователя или open.
    pub receiver: Option<String>,
    /// Кто выдал устройство после последнего приёма, ID пользователя или open.
    pub issuer: Option<String>,
    /// Выборка из отчёта, ID пользователя или open. Требуется reports_view.
    pub handoff_person: Option<String>,
    pub handoff_side: Option<mw_core::HandoffSide>,
    pub handoff_from: Option<NaiveDate>,
    pub handoff_to: Option<NaiveDate>,
    pub handoff_point_id: Option<i64>,
    pub handoff_device_type: Option<String>,
    /// Слова поиска по тексту заказа и клиента; все слова должны найтись. Пусто — без поиска.
    pub query: Option<String>,
    /// Только эти статусы (параметр можно повторять); пусто — любые.
    pub status_ids: Option<Vec<i64>>,
    /// Только эта точка обслуживания.
    pub service_point_id: Option<i64>,
    /// Только заказы этого клиента.
    pub client_id: Option<i64>,
    /// Нужно ли звонить клиенту; не указано — любые.
    pub need_call: Option<bool>,
    /// Нужны ли запчасти; не указано — любые.
    pub need_parts: Option<bool>,
    /// Выданные или находящиеся в сервисе; по умолчанию любые.
    pub issued: Option<mw_core::IssuedFilter>,
    /// Только с просроченной диагностикой; по умолчанию `false`.
    pub overdue_diagnostics: Option<bool>,
    /// Показывать и удалённые (право `orders_delete`); по умолчанию `false`.
    pub include_deleted: Option<bool>,
    /// Только этот тип устройства (без учёта регистра).
    pub device_type: Option<String>,
    /// Только этот бренд (без учёта регистра).
    pub brand: Option<String>,
    /// Только этот мастер — пользователь.
    pub master_user_id: Option<i64>,
    /// Только мастер с этим именем в заказе (без учёта регистра); для старых сохранённых видов
    /// списка — новый выбор идёт по `master_user_id`.
    pub master: Option<String>,
    /// Принят не раньше (включительно), местное время без смещения.
    pub received_from: Option<NaiveDateTime>,
    /// Принят не позже (включительно), местное время без смещения.
    pub received_to: Option<NaiveDateTime>,
    /// Выдан не раньше (включительно), местное время без смещения.
    pub issued_from: Option<NaiveDateTime>,
    /// Выдан не позже (включительно), местное время без смещения.
    pub issued_to: Option<NaiveDateTime>,
    /// Ручные расходы сервиса равны нулю, независимо от запчастей.
    pub zero_expenses: Option<bool>,
    /// Мастер не назначен.
    pub without_master: Option<bool>,
    /// Выполненные работы ещё не записаны.
    pub without_work: Option<bool>,
    /// Только «давно готовые»; по умолчанию `false`.
    pub stale_ready: Option<bool>,
    /// Поле сортировки; по умолчанию дата приёма, новые сверху.
    pub sort: Option<mw_core::OrderSortField>,
    /// Обратный порядок; действует только вместе с `sort`, по умолчанию `false`.
    pub descending: Option<bool>,
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

impl OrderListQuery {
    /// Фильтр и порядок для ядра.
    pub fn into_filter_and_sort(
        self,
    ) -> Result<(mw_core::OrderFilter, mw_core::OrderSort), mw_core::CoreError> {
        let sort = match self.sort {
            None => mw_core::OrderSort::default(),
            Some(field) => mw_core::OrderSort {
                field,
                descending: self.descending.unwrap_or(false),
            },
        };
        let handoff = match self.handoff_person {
            Some(person) => Some(mw_core::HandoffSelection {
                actor: handoff_actor(&person, "handoff_person")?,
                side: self.handoff_side,
                filter: mw_core::HandoffFilter {
                    from: self.handoff_from,
                    to: self.handoff_to,
                    point_id: self.handoff_point_id,
                    device_type: self.handoff_device_type,
                },
            }),
            None if self.handoff_side.is_some()
                || self.handoff_from.is_some()
                || self.handoff_to.is_some()
                || self.handoff_point_id.is_some()
                || self.handoff_device_type.is_some() =>
            {
                return Err(mw_core::CoreError::Validation(vec![
                    mw_domain::validation::FieldError::required("handoff_person"),
                ]));
            }
            None => None,
        };
        let filter = mw_core::OrderFilter {
            handoff,
            receiver: self
                .receiver
                .as_deref()
                .map(|s| handoff_actor(s, "receiver"))
                .transpose()?,
            issuer: self
                .issuer
                .as_deref()
                .map(|s| handoff_actor(s, "issuer"))
                .transpose()?,
            query: self.query.unwrap_or_default(),
            status_ids: self.status_ids.unwrap_or_default(),
            service_point_id: self.service_point_id,
            client_id: self.client_id,
            need_call: self.need_call,
            need_parts: self.need_parts,
            issued: self.issued.unwrap_or_default(),
            overdue_diagnostics: self.overdue_diagnostics.unwrap_or(false),
            include_deleted: self.include_deleted.unwrap_or(false),
            device_type: self.device_type,
            brand: self.brand,
            master: self.master,
            master_user_id: self.master_user_id,
            received_from: self.received_from,
            received_to: self.received_to,
            issued_from: self.issued_from,
            issued_to: self.issued_to,
            zero_expenses: self.zero_expenses.unwrap_or(false),
            without_master: self.without_master.unwrap_or(false),
            without_work: self.without_work.unwrap_or(false),
            stale_ready: self.stale_ready.unwrap_or(false),
        };
        Ok((filter, sort))
    }
}

/// Сводка заказов.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderSummaryQuery {
    /// Только эта точка обслуживания.
    pub service_point_id: Option<i64>,
}

/// Подсказки значений поля заказа.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderValuesQuery {
    /// Поле, значения которого нужны.
    pub field: mw_core::OrderValueField,
    /// Подстрока значения (без учёта регистра); пусто — все значения.
    pub query: Option<String>,
    /// Для моделей: только этого бренда.
    pub brand: Option<String>,
}

/// Штрихкод для поиска заказа.
#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct BarcodeQuery {
    /// Считанный штрихкод; ведущий ноль и перевод строки сканера допускаются.
    pub code: String,
}

pub use mw_core::StatusChange;

/// Страница списка: размер и смещение.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

/// Страница комментариев заказа, новые сверху.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct OrderCommentQuery {
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
    /// Только записи старше последней показанной. Общее число включает весь заказ.
    pub before_id: Option<i64>,
}

/// Страница истории заказа: размер, смещение или курсор.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
    /// Курсор: только записи после записи `(before_at, before_id)` в порядке показа. Оба поля
    /// вместе (время и номер последней полученной записи); не зависит от новых записей сверху.
    pub before_at: Option<NaiveDateTime>,
    /// Номер последней полученной записи; см. `before_at`.
    pub before_id: Option<i64>,
}

/// Следующий номер заказа.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NextOrderNumber {
    /// Номер, который получит следующий заказ; больше всех существующих.
    pub next: i64,
}

/// Выбор аппарата при приёме и в общем поиске.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct DeviceListQuery {
    pub q: Option<String>,
    pub client_id: Option<i64>,
    pub serial_only: Option<bool>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct DeviceHistoryQuery {
    /// Клиент, для которого оформляется новый приём. Ноль для нового клиента.
    pub client_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct DevicePage {
    pub items: Vec<mw_core::DeviceSummary>,
    pub total: u64,
}

/// Страница заказов.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct OrderPage {
    /// Заказы страницы.
    pub items: Vec<mw_core::OrderListItem>,
    /// Сколько заказов подходит всего.
    pub total: u64,
}

impl From<mw_core::Page<mw_core::OrderListItem>> for OrderPage {
    fn from(p: mw_core::Page<mw_core::OrderListItem>) -> Self {
        Self {
            items: p.items,
            total: p.total,
        }
    }
}

/// Новый пароль пользователя, который задаёт администратор.
#[derive(Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPasswordRequest {
    /// Новый пароль (не короче 4 символов).
    pub password: String,
}

impl fmt::Debug for SetPasswordRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetPasswordRequest")
            .field("password", &"***")
            .finish()
    }
}

/// Параметры чтения журнала: фильтры и страница. Время — местное, `ГГГГ-ММ-ДДTЧЧ:ММ:СС`.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct AuditListQuery {
    /// Только записи этого заказа.
    pub order_id: Option<i64>,
    /// Только записи этого клиента.
    pub client_id: Option<i64>,
    /// Только записи этой позиции склада.
    pub stock_item_id: Option<i64>,
    /// Только действия этого пользователя.
    pub user_id: Option<i64>,
    /// Только действия, код которых начинается с этой строки, например `order.`.
    pub action_prefix: Option<String>,
    /// Не раньше этого времени.
    pub from: Option<chrono::NaiveDateTime>,
    /// Не позже этого времени.
    pub to: Option<chrono::NaiveDateTime>,
    /// Размер страницы, 1..=500; по умолчанию 50.
    pub limit: Option<u64>,
    /// Сколько записей пропустить; по умолчанию 0.
    pub offset: Option<u64>,
}

impl From<AuditListQuery> for mw_core::AuditFilter {
    fn from(q: AuditListQuery) -> Self {
        Self {
            order_id: q.order_id,
            client_id: q.client_id,
            stock_item_id: q.stock_item_id,
            user_id: q.user_id,
            action_prefix: q.action_prefix,
            from: q.from,
            to: q.to,
        }
    }
}

/// Страница комментариев заказа, новые сверху.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct OrderCommentPage {
    pub items: Vec<mw_core::OrderComment>,
    pub total: u64,
}

/// Страница журнала.
#[derive(Debug, Clone, Serialize, Deserialize, TS, ToSchema)]
pub struct AuditPage {
    /// Записи страницы, новые сверху.
    pub items: Vec<mw_core::AuditEntry>,
    /// Сколько записей подходит всего.
    pub total: u64,
}

impl From<mw_core::Page<mw_core::AuditEntry>> for AuditPage {
    fn from(p: mw_core::Page<mw_core::AuditEntry>) -> Self {
        Self {
            items: p.items,
            total: p.total,
        }
    }
}

/// Проверка папки MyWork 2 перед переносом.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacyImportCheck {
    /// Полный путь к папке MyWork 2 (или к файлу `baza.sqlite` в ней) на компьютере сервера.
    pub path: String,
    /// Проверка для переноса с заменой: непустые папки вложений тогда не мешают. По умолчанию — нет.
    #[serde(default)]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub replace: Option<bool>,
}

/// Запуск переноса из MyWork 2.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacyImportStart {
    /// Полный путь к папке MyWork 2 (или к файлу `baza.sqlite` в ней) на компьютере сервера.
    pub path: String,
    /// Заменить данные непустой базы (только SQLite; перед этим снимается копия).
    pub replace: bool,
    /// Учитывать предоплаты в кассе. Если решение не передано, сверку предложат после импорта.
    #[serde(default)]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub include_prepayments_in_cash: Option<bool>,
}

/// Формат выгрузки документа.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DocumentFormat {
    /// Файл PDF (по умолчанию).
    #[default]
    Pdf,
    /// Страницы PNG в `DocumentPages`.
    Png,
}

/// Параметры выгрузки документа: формат, разрешение, размер наклейки, смещение и страницы.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct DocumentQuery {
    /// Только для чек-листов. Версия заказа из предпросмотра, при несовпадении — 409.
    pub checklist_version: Option<i64>,
    /// Только для акта приёма заказа. 1 — клиенту, 2 — клиенту и сервису.
    /// Без параметра действует раскладка сохранённого шаблона.
    #[param(minimum = 1, maximum = 2)]
    pub intake_copies: Option<u8>,
    /// `pdf` или `png`; по умолчанию `pdf`.
    pub format: Option<DocumentFormat>,
    /// Разрешение растра PNG, точек на дюйм (72–600); по умолчанию 110. Только для `png`.
    pub dpi: Option<u32>,
    /// Разрешение принтера, точек на дюйм (72–600): ширина штрихкода подгоняется под целое число
    /// точек принтера, без него модуль штрихкода 0,33 мм. Годится с обоими форматами.
    pub printer_dpi: Option<u32>,
    /// Ширина наклейки, мм (15–200); только вместе с `label_h_mm`.
    pub label_w_mm: Option<f32>,
    /// Высота наклейки, мм (15–200); только вместе с `label_w_mm`.
    pub label_h_mm: Option<f32>,
    /// Сдвиг содержимого вправо, мм (от −10 до 10); по умолчанию 0.
    pub offset_x_mm: Option<f32>,
    /// Сдвиг содержимого вниз, мм (от −10 до 10); по умолчанию 0.
    pub offset_y_mm: Option<f32>,
    /// Какие страницы выгрузить: номера и диапазоны через запятую, `1,3-4` (пробелы и «–»
    /// допускаются); без параметра или пусто — все. Неверная запись — 422 `pages`/`invalid`,
    /// страницы нет в документе — 422 `pages`/`out_of_range`. Годится с обоими форматами.
    pub pages: Option<String>,
}

/// Вид документа для списка полей подстановки.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct DocumentFieldsQuery {
    /// Вид документа; без него — поля актов.
    pub kind: Option<mw_domain::documents::DocumentKind>,
}

/// Документ одним PDF на несколько заказов: параметры отрисовки — как у `DocumentQuery`.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct DocumentBatch {
    /// Номера заказов (от 1 до 100); повторы убираются.
    pub order_ids: Vec<i64>,
    /// Разрешение принтера, точек на дюйм (72–600).
    #[serde(default)]
    pub printer_dpi: Option<u32>,
    /// Ширина наклейки, мм (15–200); только вместе с `label_h_mm`.
    #[serde(default)]
    pub label_w_mm: Option<f32>,
    /// Высота наклейки, мм (15–200); только вместе с `label_w_mm`.
    #[serde(default)]
    pub label_h_mm: Option<f32>,
    /// Сдвиг содержимого вправо, мм (от −10 до 10).
    #[serde(default)]
    pub offset_x_mm: Option<f32>,
    /// Сдвиг содержимого вниз, мм (от −10 до 10).
    #[serde(default)]
    pub offset_y_mm: Option<f32>,
}

/// Превью черновика шаблона в PNG с параметрами отрисовки из `DocumentQuery`.
/// По `include_regions` возвращаются области элементов на листах редактора.
/// `terms_draft` подменяет условия одной группы только для этого предпросмотра.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct TemplatePreview {
    /// Черновик шаблона; не сохраняется.
    pub template: Template,
    /// Заказ для данных; без него — образец (у пустого акта заказа нет).
    #[serde(default)]
    pub order_id: Option<i64>,
    /// Разрешение растра, точек на дюйм (72–600); по умолчанию 110.
    #[serde(default)]
    pub dpi: Option<u32>,
    /// Разрешение принтера, точек на дюйм (72–600).
    #[serde(default)]
    pub printer_dpi: Option<u32>,
    /// Ширина наклейки, мм (15–200); только вместе с `label_h_mm`.
    #[serde(default)]
    pub label_w_mm: Option<f32>,
    /// Высота наклейки, мм (15–200); только вместе с `label_w_mm`.
    #[serde(default)]
    pub label_h_mm: Option<f32>,
    /// Сдвиг содержимого вправо, мм (от −10 до 10).
    #[serde(default)]
    pub offset_x_mm: Option<f32>,
    /// Сдвиг содержимого вниз, мм (от −10 до 10).
    #[serde(default)]
    pub offset_y_mm: Option<f32>,
    #[serde(default)]
    #[schema(default = false)]
    #[ts(as = "Option<bool>", optional)]
    pub include_regions: bool,
    #[serde(default)]
    pub terms_draft: Option<mw_core::documents::TermsDraft>,
}

/// Документ как страницы PNG. Только по запросу редактора добавляются
/// области `editor_pages` в порядке изображений. Поле `split_acts` показывает,
/// сколько актов с двумя экземплярами рядом заняло больше листа до выбора страниц.
#[derive(Debug, Clone, PartialEq, Serialize, TS, ToSchema)]
pub struct DocumentPages {
    /// Версия заказа, по которой построен чек-лист. Для других документов — null.
    #[schema(required = true)]
    pub checklist_version: Option<i64>,
    /// Хотя бы один штрихкод не поместился, на его месте напечатан текст.
    pub barcode_text_only: bool,
    /// Рекомендуемая сторона QR-кода в мм, если на наклейке меньше трёх точек принтера на модуль.
    /// При неизвестном разрешении принтера или отсутствии предупреждения — null.
    #[schema(required = true)]
    pub qr_min_size_mm: Option<u16>,
    /// Документ построен по стандартному шаблону из-за ошибки сохранённого.
    pub standard_fallback: bool,
    /// Раскладка экземпляров в построенном документе.
    pub layout: mw_domain::document_template::Layout,
    /// Разрешение растра, точек на дюйм.
    pub dpi: u32,
    /// Ширина первой страницы, мм.
    pub width_mm: f32,
    /// Высота первой страницы, мм.
    pub height_mm: f32,
    /// Страницы: PNG в base64.
    pub pages: Vec<String>,
    pub split_acts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    #[ts(optional)]
    pub editor_pages: Option<Vec<mw_domain::document_regions::EditorPage>>,
}

/// Запрос кода блока: шаблон (возможно, несохранённый) и путь к блоку.
#[derive(Debug, Clone, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BlockCodeRequest {
    /// Шаблон, в котором лежит блок; не сохраняется.
    pub template: Template,
    /// Путь к блоку: `[i]`, внутри колонок `[i, колонка, j]`.
    pub path: Vec<usize>,
}

/// Typst-код, который печатает то же, что блок.
#[derive(Debug, Clone, Serialize, TS, ToSchema)]
pub struct BlockCode {
    /// Код для блока «Свой Typst-код».
    pub code: String,
}

/// Номера запросов для отчёта, не более ста.
#[derive(Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SupportQuery {
    #[schema(max_items = 100)]
    pub request_ids: Vec<String>,
}

/// Сохранённые причины сбоев запрошенных операций.
#[derive(Serialize, Deserialize, TS, ToSchema)]
pub struct SupportReport {
    pub entries: Vec<SupportDetail>,
}

/// Время сервера в миллисекундах Unix и описание этапа.
#[derive(Serialize, Deserialize, TS, ToSchema)]
pub struct SupportDetail {
    pub request_id: String,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub message: String,
}

/// Входящие диагностики или принятые отчёты заказа.
#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct DiagnosticListQuery {
    /// Без номера возвращаются все входящие. Для заказа отдельно выводятся подходящие входящие.
    pub order_id: Option<i64>,
    /// Размер страницы от 1 до 500. По умолчанию 50.
    pub limit: Option<u64>,
    /// Число пропускаемых записей.
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, Default, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in=Query)]
pub struct DiagnosticOrderQuery {
    /// Номер предложенного заказа. Для входящих без выбора можно опустить.
    pub order_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct DiagnosticSeriesQuery {
    /// Индекс канала в снимке, начиная с нуля.
    pub channel: u32,
}

#[derive(Debug, Clone, Deserialize, TS, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in=Query)]
pub struct DiagnosticCompareQuery {
    /// Номер заказа с принятым исходным снимком.
    pub order_id: i64,
    /// Номер второй квитанции, в том числе из входящих.
    pub after: i64,
}
