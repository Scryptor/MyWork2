use chrono::{NaiveDateTime, NaiveTime};
use mw_db::entity::order;
use mw_domain::money::{Money, PriceAdjustment};
use mw_domain::payment::PaymentMethod;
use mw_domain::serial::SerialKind;
use mw_domain::warranty::{WarrantyTerm, WarrantyUnit, parse_warranty_term};
use serde::{Deserialize, Serialize};

use crate::{Checklist, ChecklistStamp, NewClient, StockCellRef};

/// Клиент заказа: существующий или новый (создаётся в той же транзакции).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ClientRef {
    /// Существующий клиент: его номер.
    Existing(i64),
    /// Новый клиент: данные для создания.
    New(NewClient),
}

impl Default for ClientRef {
    fn default() -> Self {
        Self::New(NewClient::default())
    }
}

/// Фикстура прежнего приёма в том же заказе для проверки старых баз.
#[cfg(feature = "testing")]
#[derive(Debug, Clone)]
pub struct LegacyWarrantyCase {
    pub complaint: String,
    pub at: Option<NaiveDateTime>,
}

/// Новое обращение на основании выданного заказа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct NewWarrantyCase {
    /// Ключ одной попытки. Старый клиент без ключа не должен открыть прежний заказ в работу.
    pub request_key: String,
    pub device_id: String,
    pub device_version: i64,
    pub confirm_open: bool,
    /// Жалоба клиента; не пустая.
    pub complaint: String,
    /// Когда клиент обратился. Без даты используется текущее время предприятия.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub at: Option<NaiveDateTime>,
}

/// Результат выдачи без ремонта. Сумма заменяет цену ремонта, скидку и срочность.
#[derive(Clone, PartialEq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WithoutRepair {
    pub outcome: mw_domain::issue::NoRepairOutcome,
    /// Причина отказа, результат диагностики или причина невозможности ремонта для акта.
    pub reason: String,
    /// Стоимость диагностики в копейках, ноль для бесплатной выдачи.
    pub diagnostic_price: Money,
    /// Мастер обязателен, кроме бесплатного отказа клиента. Права на смену те же, что при правке заказа.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
}

impl std::fmt::Debug for WithoutRepair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WithoutRepair")
            .field("outcome", &self.outcome)
            .field("diagnostic_price", &self.diagnostic_price)
            .field("master_user_id", &self.master_user_id)
            .finish_non_exhaustive()
    }
}

/// Смена статуса заказа.
#[derive(Debug, Clone, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    /// Номер нового статуса.
    pub status_id: i64,
    /// Ставить ли дату выдачи при переходе в вид «выдан»; по умолчанию да.
    #[serde(default = "default_true")]
    #[schema(default = true)]
    #[ts(as = "Option<bool>", optional)]
    pub stamp_issued_at: bool,
    /// Итоговая версия отменяемой выдачи. Обычная смена статуса её не отменяет.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub undo_issue_version: Option<i64>,
}

fn default_true() -> bool {
    true
}

/// Выдача заказа: необязательный выдающий статус и оплата в той же транзакции.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct IssueRequest {
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub settlement: Option<super::IssueSettlement>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub buyout: Option<super::BuyoutRequest>,
    /// Возврат без ремонта. Если поле отсутствует, действуют обычные правила выдачи.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub without_repair: Option<WithoutRepair>,
    /// Статус вида «выдан»; не передан — первый неархивный такой.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub status_id: Option<i64>,
    /// Принятая при выдаче сумма, в копейках: 1…99 999 999 999.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub payment: Option<Money>,
    /// При массовой выдаче можно оставить дату выдачи пустой. По умолчанию ставится текущая.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub stamp_issued_at: Option<bool>,
    /// Способ оплаты.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_method: Option<PaymentMethod>,
    /// Фактическое время платежа по местным часам предприятия, ЧЧ:ММ:00.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_time: Option<NaiveTime>,
    /// Точка оплаты, 0 — без точки. По умолчанию берётся из заказа.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_point_id: Option<i64>,
    /// Сколько уже внесено к моменту подтверждения выдачи, в копейках. Сервер сверяет эту
    /// сумму с платежами заказа и при выдаче без нового платежа.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub expected_paid: Option<Money>,
}

/// Данные приёма устройства. Чек-лист необязателен. Фото в нём должны принадлежать этому черновику.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewOrder {
    /// Явный выбор ранее принятого аппарата. Без него создаётся новая карточка.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub device: Option<super::DeviceSelection>,
    /// Фактическое время приёма. Когда опущено, используется время сохранения заказа.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub received_at: Option<NaiveDateTime>,
    /// Клиент заказа: существующий или новый.
    pub client: ClientRef,
    /// Номер заказа у сервиса, передавшего устройство.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub partner_order_number: Option<String>,
    /// Номер точки обслуживания; пусто — не указана.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Номер статуса; пусто — статус по умолчанию.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub status_id: Option<i64>,
    /// Тип устройства.
    pub device_type: String,
    /// Бренд.
    pub brand: String,
    /// Модель.
    pub model: String,
    /// Серийный номер.
    pub serial: String,
    /// Без явного типа применяется автоматическое распознавание.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub serial_kind: Option<SerialKind>,
    /// Цвет.
    pub color: String,
    /// Пароль устройства.
    pub device_password: String,
    /// Графический ключ по строкам слева направо, от 4 разных точек. Для 3×3 — цифры 1–9
    /// подряд («1596»), для 4×4 и 5×5 — размер и номера через запятую («4:1,6,11,16»,
    /// «5:1,7,13,19,25»). Пустая строка означает отсутствие ключа.
    pub device_pattern: String,
    /// Комплектность.
    pub completeness: String,
    /// Внешнее состояние устройства.
    pub device_condition: String,
    /// Запчасть клиента. Пустая строка — клиент принёс деталь без уточнения, null — не приносил.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub client_part: Option<String>,
    /// Неисправность со слов клиента.
    pub malfunction: String,
    /// Внутренний комментарий.
    pub internal_comment: String,
    /// Мастер — активный пользователь с отметкой «Мастер»; пусто — не выбран. Имя мастера
    /// записывается в заказ сервером. Без права `order_master_assign` можно назначить только себя.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
    /// Оценка стоимости: нижняя граница, в копейках.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub estimate_from: Option<Money>,
    /// Оценка стоимости: верхняя граница, в копейках.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub estimate_to: Option<Money>,
    /// Предоплата, в копейках.
    pub prepayment: Money,
    /// Способ оплаты.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_method: Option<PaymentMethod>,
    /// Фактическое время платежа по местным часам предприятия, ЧЧ:ММ:00.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_time: Option<NaiveTime>,
    /// Точка оплаты, 0 — без точки. По умолчанию берётся из заказа.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_point_id: Option<i64>,
    /// Гарантия: текст, как он печатается в акте (например, «30 дней»).
    pub warranty: String,
    /// Нужно позвонить клиенту.
    pub need_call: bool,
    /// Нужны запчасти.
    pub need_parts: bool,
    /// Ключ черновика с фото: его вложения становятся вложениями заказа.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub attachment_draft: Option<String>,
    /// Ключ попытки приёма обязателен при предоплате или обращении по гарантии.
    /// Повтор с тем же ключом возвращает уже созданный заказ.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub request_key: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub checklist: Option<Checklist>,
}

/// Фактическое время одного перехода. Номер указывает на неизменяемую запись журнала.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StatusDatePatch {
    pub audit_id: i64,
    pub at: NaiveDateTime,
}

/// Скрытие или восстановление промежуточного перехода в списке статусов.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StatusVisibilityPatch {
    pub audit_id: i64,
    pub hidden: bool,
}

/// Название и этап передачи меняются вместе, в том числе при одновременной правке.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ClientPartInfo {
    /// Название запчасти, пустая строка — без уточнения.
    pub name: String,
    /// Клиент заказал деталь, но ещё не передал её в сервис.
    pub pending: bool,
}

/// Частичная правка заказа. Не переданное поле не меняется, `null` очищает необязательное поле.
/// Проверки при приёме (`checklist`) и перед выдачей (`outgoing_checklist`) меняются независимо.
#[derive(Clone, Default, PartialEq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct OrderPatch {
    /// Номер клиента.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub client_id: Option<i64>,
    /// Номер заказа партнёра. Явное `null` удаляет номер.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub partner_order_number: Option<Option<String>>,
    /// Номер точки обслуживания; пусто — не указана.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub service_point_id: Option<Option<i64>>,
    /// Точка выдачи. Пусто — по месту приёма.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub pickup_point_id: Option<Option<i64>>,
    /// Место устройства в шкафу. Пусто — снять с хранения.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub storage_cell: Option<Option<StockCellRef>>,
    /// Когда принят (местное время предприятия).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub received_at: Option<NaiveDateTime>,
    /// Когда выдан (местное время предприятия); пусто, если не выдан.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub issued_at: Option<Option<NaiveDateTime>>,
    /// Исправить время одного перехода без повторной смены статуса.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub status_date: Option<StatusDatePatch>,
    /// Передавать отдельно от других правок заказа.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub status_visibility: Option<StatusVisibilityPatch>,
    /// Тип устройства.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_type: Option<String>,
    /// Бренд.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub brand: Option<String>,
    /// Модель.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub model: Option<String>,
    /// Серийный номер.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub serial: Option<String>,
    /// Пропуск сохраняет выбор, null возвращает автоматический режим.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub serial_kind: Option<Option<SerialKind>>,
    /// Цвет.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub color: Option<String>,
    /// Пароль устройства.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_password: Option<String>,
    /// Графический ключ по строкам слева направо, от 4 разных точек. Для 3×3 — цифры 1–9
    /// подряд («1596»), для 4×4 и 5×5 — размер и номера через запятую («4:1,6,11,16»,
    /// «5:1,7,13,19,25»). Пустая строка означает отсутствие ключа.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_pattern: Option<String>,
    /// Комплектность.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub completeness: Option<String>,
    /// Внешнее состояние устройства.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_condition: Option<String>,
    /// Запчасть клиента. Пустая строка — деталь без уточнения, null — снять отметку.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub client_part: Option<Option<String>>,
    /// Сведения о запчасти клиента. null снимает отметку. Не передавать вместе с client_part.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub client_part_info: Option<Option<ClientPartInfo>>,
    /// Неисправность со слов клиента.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub malfunction: Option<String>,
    /// Выполненные работы.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub work_done: Option<String>,
    /// Внутренний комментарий.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub internal_comment: Option<String>,
    /// Мастер — активный пользователь с отметкой «Мастер»; `null` — снять. Имя мастера сервер
    /// записывает в заказ сам; прежний мастер, которого отключили, остаётся, пока его не сменят.
    /// Без права `order_master_assign` можно только взять свободный заказ на себя.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub master_user_id: Option<Option<i64>>,
    /// Оценка стоимости: нижняя граница, в копейках.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub estimate_from: Option<Option<Money>>,
    /// Оценка стоимости: верхняя граница, в копейках.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub estimate_to: Option<Option<Money>>,
    /// Итоговая цена, в копейках.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub final_price: Option<Option<Money>>,
    /// Дополнительные расходы, в копейках.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub extra_costs: Option<Money>,
    /// Скидка, в копейках.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub discount: Option<Money>,
    /// Скидка суммой или процентом. Не передавать одновременно с discount.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub discount_rule: Option<PriceAdjustment>,
    /// Наценка за срочность суммой или процентом.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub urgency_rule: Option<PriceAdjustment>,
    /// Гарантия: текст, как он печатается в акте.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub warranty: Option<String>,
    /// Нужно позвонить клиенту.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub need_call: Option<bool>,
    /// Нужны запчасти.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub need_parts: Option<bool>,
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub checklist: Option<Option<Checklist>>,
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub outgoing_checklist: Option<Option<Checklist>>,
}

/// Номер заказа — `id`. Снимки проверок при приёме (`checklist`) и перед выдачей
/// (`outgoing_checklist`) сопровождаются отметкой об авторе и времени последней правки.
#[derive(Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct Order {
    #[serde(default)]
    #[schema(required = true)]
    pub device: Option<super::DeviceReference>,
    #[schema(required = true)]
    pub paid: Money,
    #[schema(required = true)]
    pub settlement: Option<super::OrderSettlement>,
    /// Номер заказа (он же номер квитанции).
    pub id: i64,
    /// Номер клиента.
    pub client_id: i64,
    /// Номер заказа у сервиса, передавшего устройство.
    #[schema(required = true)]
    pub partner_order_number: Option<String>,
    /// Номер точки обслуживания; пусто — не указана.
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Точка выдачи. Пусто — по месту приёма.
    #[schema(required = true)]
    pub pickup_point_id: Option<i64>,
    /// Где хранится устройство до выдачи.
    #[schema(required = true)]
    pub storage_cell: Option<StockCellRef>,
    /// Номер статуса.
    pub status_id: i64,
    /// Когда принят (местное время предприятия).
    pub received_at: NaiveDateTime,
    /// Когда выдан (местное время предприятия); пусто, если не выдан.
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    /// Даты переходов, для которых задано фактическое время. Для остальных берётся время записи.
    #[serde(default)]
    #[schema(required = true)]
    pub status_dates: Vec<StatusDatePatch>,
    /// Номера скрытых записей журнала. Полная история заказа не изменяется.
    #[serde(default)]
    #[schema(required = true)]
    pub hidden_status_ids: Vec<i64>,
    /// Кто принял устройство при последнем обращении.
    #[schema(required = true)]
    pub received_by: Option<crate::HandoffStamp>,
    /// Последняя подтверждённая выдача с момента этого приёма.
    #[schema(required = true)]
    pub issued_by: Option<crate::HandoffStamp>,
    /// Тип устройства.
    pub device_type: String,
    /// Бренд.
    pub brand: String,
    /// Модель.
    pub model: String,
    /// Серийный номер.
    pub serial: String,
    #[serde(default)]
    #[schema(required = true)]
    pub serial_kind: Option<SerialKind>,
    /// Цвет.
    pub color: String,
    /// Пароль устройства.
    pub device_password: String,
    /// Графический ключ по строкам слева направо, от 4 разных точек. Для 3×3 — цифры 1–9
    /// подряд («1596»), для 4×4 и 5×5 — размер и номера через запятую («4:1,6,11,16»,
    /// «5:1,7,13,19,25»). Пустая строка означает отсутствие ключа.
    pub device_pattern: String,
    /// Комплектность.
    pub completeness: String,
    /// Внешнее состояние устройства.
    pub device_condition: String,
    /// Запчасть клиента. Пустая строка — клиент принёс деталь без уточнения, null — не приносил.
    #[schema(required = true)]
    pub client_part: Option<String>,
    /// Заказанная или уже переданная запчасть клиента. null — отметки нет.
    #[schema(required = true)]
    pub client_part_info: Option<ClientPartInfo>,
    /// Неисправность со слов клиента.
    pub malfunction: String,
    /// Выполненные работы.
    pub work_done: String,
    /// Внутренний комментарий.
    pub internal_comment: String,
    /// Имя мастера: каким оно было при выборе (у заказов, перенесённых из MyWork 2, — как было
    /// записано); переименование пользователя его не меняет.
    pub master: String,
    /// Мастер — пользователь с отметкой «Мастер»; пусто — не выбран.
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
    /// Штрихкод заказа.
    pub barcode: String,
    /// Оценка стоимости: нижняя граница, в копейках.
    #[schema(required = true)]
    pub estimate_from: Option<Money>,
    /// Оценка стоимости: верхняя граница, в копейках.
    #[schema(required = true)]
    pub estimate_to: Option<Money>,
    /// Итоговая цена, в копейках.
    #[schema(required = true)]
    pub final_price: Option<Money>,
    /// Предоплата, в копейках.
    pub prepayment: Money,
    /// Дополнительные расходы, в копейках.
    pub extra_costs: Money,
    /// Скидка, в копейках.
    pub discount: Money,
    /// Способ расчёта скидки от исходного итога.
    pub discount_rule: PriceAdjustment,
    /// Начисленная сумма за срочность, в копейках.
    pub urgency_fee: Money,
    /// Способ расчёта наценки от исходного итога.
    pub urgency_rule: PriceAdjustment,
    /// Гарантия: текст, как он печатается в акте.
    pub warranty: String,
    /// Срок гарантии, выведенный из текста; пусто, если по тексту срок не определить.
    #[schema(required = true)]
    pub warranty_term: Option<WarrantyTerm>,
    /// Нужно позвонить клиенту.
    pub need_call: bool,
    /// Нужны запчасти.
    pub need_parts: bool,
    /// Когда создано (местное время предприятия).
    pub created_at: NaiveDateTime,
    /// Когда изменено (местное время предприятия).
    pub updated_at: NaiveDateTime,
    /// Когда удалено (местное время предприятия); пусто, если не удалено.
    #[schema(required = true)]
    pub deleted_at: Option<NaiveDateTime>,
    /// Версия записи для проверки конфликтов правок.
    pub version: i64,
    #[schema(required = true)]
    pub checklist: Option<Checklist>,
    #[schema(required = true)]
    pub checklist_stamp: Option<ChecklistStamp>,
    #[schema(required = true)]
    pub outgoing_checklist: Option<Checklist>,
    #[schema(required = true)]
    pub outgoing_checklist_stamp: Option<ChecklistStamp>,
}

pub(super) fn serial_kind(value: Option<&str>) -> Option<SerialKind> {
    value.and_then(|code| code.parse().ok())
}

pub(super) fn serial_kind_code(kind: Option<SerialKind>) -> Option<String> {
    kind.map(|k| k.as_str().to_owned())
}

pub(super) fn storage_cell(m: &order::Model) -> Option<StockCellRef> {
    Some(StockCellRef {
        rack_id: m.storage_rack_id?,
        shelf: m.storage_shelf?,
        cell: m.storage_cell?,
    })
}

impl From<order::Model> for Order {
    fn from(m: order::Model) -> Self {
        let money = |v: i64| Money::from_kopecks(v);
        let term = warranty_term(&m);
        let (checklist, checklist_stamp) = crate::checklists::read(m.checklist.as_deref());
        let (outgoing_checklist, outgoing_checklist_stamp) =
            crate::checklists::read(m.outgoing_checklist.as_deref());
        Self {
            device: None,
            checklist,
            checklist_stamp,
            outgoing_checklist,
            outgoing_checklist_stamp,
            settlement: (m.settlement_kind != "open").then(|| super::OrderSettlement::read(&m)),
            paid: money(m.prepayment),
            id: m.id,
            client_id: m.client_id,
            service_point_id: m.service_point_id,
            pickup_point_id: m.pickup_point_id,
            storage_cell: storage_cell(&m),
            partner_order_number: m.partner_order_number,
            status_id: m.status_id,
            received_at: m.received_at,
            issued_at: m.issued_at,
            status_dates: Vec::new(),
            hidden_status_ids: Vec::new(),
            received_by: None,
            issued_by: None,
            device_type: m.device_type,
            brand: m.brand,
            model: m.model,
            serial: m.serial,
            serial_kind: serial_kind(m.serial_kind.as_deref()),
            color: m.color,
            device_password: m.device_password,
            device_pattern: m.device_pattern,
            completeness: m.completeness,
            device_condition: m.device_condition,
            // Прежние клиенты API считают любую непустую отметку уже принятой деталью.
            client_part: m.client_part.clone().filter(|_| !m.client_part_pending),
            client_part_info: m.client_part.map(|name| ClientPartInfo {
                name,
                pending: m.client_part_pending,
            }),
            malfunction: m.malfunction,
            work_done: m.work_done,
            internal_comment: m.internal_comment,
            master: m.master,
            master_user_id: m.master_user_id,
            barcode: m.barcode,
            estimate_from: m.estimate_from.map(money),
            estimate_to: m.estimate_to.map(money),
            final_price: m.final_price.map(money),
            prepayment: money(m.prepayment),
            extra_costs: money(m.extra_costs),
            discount: money(m.discount),
            discount_rule: PriceAdjustment::from_parts(money(m.discount), m.discount_bps),
            urgency_fee: money(m.urgency_fee),
            urgency_rule: PriceAdjustment::from_parts(money(m.urgency_fee), m.urgency_bps),
            warranty_term: term,
            warranty: m.warranty_text,
            need_call: m.need_call,
            need_parts: m.need_parts,
            created_at: m.created_at,
            updated_at: m.updated_at,
            deleted_at: m.deleted_at,
            version: m.version,
        }
    }
}

/// Пароль устройства и графический ключ в логи не попадают.
impl std::fmt::Debug for NewOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewOrder")
            .field("client", &self.client)
            .field("service_point_id", &self.service_point_id)
            .field("status_id", &self.status_id)
            .field("device_type", &self.device_type)
            .field("brand", &self.brand)
            .field("model", &self.model)
            .field("serial", &self.serial)
            .field("serial_kind", &self.serial_kind)
            .field("color", &self.color)
            .field("device_password", &"***")
            .field("device_pattern", &"***")
            .field("completeness", &self.completeness)
            .field("device_condition", &self.device_condition)
            .field("client_part", &self.client_part)
            .field("malfunction", &self.malfunction)
            .field("internal_comment", &self.internal_comment)
            .field("master_user_id", &self.master_user_id)
            .field("estimate_from", &self.estimate_from)
            .field("estimate_to", &self.estimate_to)
            .field("prepayment", &self.prepayment)
            .field("warranty", &self.warranty)
            .field("need_call", &self.need_call)
            .field("need_parts", &self.need_parts)
            .finish()
    }
}

/// Пароль устройства и графический ключ в логи не попадают.
impl std::fmt::Debug for OrderPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrderPatch")
            .field("client_id", &self.client_id)
            .field("service_point_id", &self.service_point_id)
            .field("received_at", &self.received_at)
            .field("issued_at", &self.issued_at)
            .field("status_date", &self.status_date)
            .field("status_visibility", &self.status_visibility)
            .field("device_type", &self.device_type)
            .field("brand", &self.brand)
            .field("model", &self.model)
            .field("serial", &self.serial)
            .field("serial_kind", &self.serial_kind)
            .field("color", &self.color)
            .field(
                "device_password",
                &self.device_password.as_ref().map(|_| "***"),
            )
            .field(
                "device_pattern",
                &self.device_pattern.as_ref().map(|_| "***"),
            )
            .field("completeness", &self.completeness)
            .field("device_condition", &self.device_condition)
            .field("client_part", &self.client_part)
            .field("malfunction", &self.malfunction)
            .field("work_done", &self.work_done)
            .field("client_part_info", &self.client_part_info)
            .field("internal_comment", &self.internal_comment)
            .field("master_user_id", &self.master_user_id)
            .field("estimate_from", &self.estimate_from)
            .field("estimate_to", &self.estimate_to)
            .field("final_price", &self.final_price)
            .field("extra_costs", &self.extra_costs)
            .field("discount", &self.discount)
            .field("discount_rule", &self.discount_rule)
            .field("urgency_rule", &self.urgency_rule)
            .field("warranty", &self.warranty)
            .field("need_call", &self.need_call)
            .field("need_parts", &self.need_parts)
            .finish()
    }
}

/// Пароль устройства и графический ключ в логи не попадают.
impl std::fmt::Debug for Order {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Order")
            .field("id", &self.id)
            .field("client_id", &self.client_id)
            .field("service_point_id", &self.service_point_id)
            .field("status_id", &self.status_id)
            .field("received_at", &self.received_at)
            .field("issued_at", &self.issued_at)
            .field("status_dates", &self.status_dates)
            .field("hidden_status_ids", &self.hidden_status_ids)
            .field("device_type", &self.device_type)
            .field("brand", &self.brand)
            .field("model", &self.model)
            .field("serial", &self.serial)
            .field("serial_kind", &self.serial_kind)
            .field("color", &self.color)
            .field("device_password", &"***")
            .field("device_pattern", &"***")
            .field("completeness", &self.completeness)
            .field("device_condition", &self.device_condition)
            .field("client_part", &self.client_part)
            .field("malfunction", &self.malfunction)
            .field("work_done", &self.work_done)
            .field("client_part_info", &self.client_part_info)
            .field("internal_comment", &self.internal_comment)
            .field("master", &self.master)
            .field("master_user_id", &self.master_user_id)
            .field("barcode", &self.barcode)
            .field("estimate_from", &self.estimate_from)
            .field("estimate_to", &self.estimate_to)
            .field("final_price", &self.final_price)
            .field("prepayment", &self.prepayment)
            .field("extra_costs", &self.extra_costs)
            .field("discount", &self.discount)
            .field("discount_rule", &self.discount_rule)
            .field("urgency_rule", &self.urgency_rule)
            .field("warranty", &self.warranty)
            .field("warranty_term", &self.warranty_term)
            .field("need_call", &self.need_call)
            .field("need_parts", &self.need_parts)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .field("deleted_at", &self.deleted_at)
            .field("version", &self.version)
            .finish()
    }
}

/// Срок гарантии из колонок: в сутках, в месяцах или не определён.
fn warranty_term(m: &order::Model) -> Option<WarrantyTerm> {
    let value = |v: i32| u16::try_from(v).ok();
    match (m.warranty_days, m.warranty_months) {
        (Some(d), _) => value(d).map(WarrantyTerm::days),
        (None, Some(n)) => value(n).map(WarrantyTerm::months),
        (None, None) => None,
    }
}

/// Колонки гарантии по тексту: текст без пробелов по краям, сутки, месяцы.
pub(crate) fn warranty_columns(text: &str) -> (String, Option<i32>, Option<i32>) {
    let text = text.trim().to_owned();
    match parse_warranty_term(&text) {
        Some(WarrantyTerm {
            unit: WarrantyUnit::Days,
            value,
        }) => (text, Some(i32::from(value)), None),
        Some(WarrantyTerm {
            unit: WarrantyUnit::Months,
            value,
        }) => (text, None, Some(i32::from(value))),
        None => (text, None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "s3cr3t-pass-9137";

    /// Заказ «Nokia» с этими паролем и ключом.
    fn order_with(password: &str, pattern: &str) -> Order {
        Order::from(order::Model {
            id: 1,
            client_id: 1,
            partner_order_number: None,
            partner_order_number_key: String::new(),
            service_point_id: None,
            pickup_point_id: None,
            storage_rack_id: None,
            storage_shelf: None,
            storage_cell: None,
            status_id: 1,
            status_token: None,
            received_at: NaiveDateTime::default(),
            issued_at: None,
            prepaid_at: None,
            legacy_issue: false,
            settlement_kind: "open".into(),
            settlement_waiver: 0,
            settlement_debt: 0,
            settlement_paid: 0,
            settlement_payment_id: 0,
            settlement_buyout: 0,
            settlement_reason: String::new(),
            settlement_decision_id: None,
            settlement_history: false,
            settlement_snapshot: None,
            device_type: String::new(),
            brand: "Nokia".into(),
            model: String::new(),
            serial: String::new(),
            serial_kind: None,
            color: String::new(),
            device_password: password.into(),
            device_pattern: pattern.into(),
            completeness: String::new(),
            device_condition: String::new(),
            client_part: None,
            client_part_pending: false,
            checklist: None,
            outgoing_checklist: None,
            malfunction: String::new(),
            work_done: String::new(),
            internal_comment: String::new(),
            master: String::new(),
            barcode: String::new(),
            estimate_from: None,
            estimate_to: None,
            final_price: None,
            prepayment: 0,
            extra_costs: 0,
            discount: 0,
            discount_bps: None,
            urgency_fee: 0,
            urgency_bps: None,
            warranty_days: None,
            warranty_text: String::new(),
            warranty_months: None,
            need_call: false,
            need_parts: false,
            created_at: NaiveDateTime::default(),
            updated_at: NaiveDateTime::default(),
            deleted_at: None,
            version: 1,
            search_text: String::new(),
            status_changed_at: None,
            device_type_key: String::new(),
            brand_key: String::new(),
            model_key: String::new(),
            master_key: String::new(),
            request_key: None,
            master_user_id: None,
        })
    }

    #[test]
    fn debug_output_masks_device_password() {
        let new = NewOrder {
            device_password: SECRET.into(),
            brand: "Samsung".into(),
            ..Default::default()
        };
        let patch = OrderPatch {
            device_password: Some(SECRET.into()),
            brand: Some("Apple".into()),
            ..Default::default()
        };
        let order = order_with(SECRET, "");
        for (text, brand) in [
            (format!("{new:?}"), "Samsung"),
            (format!("{patch:?}"), "Apple"),
            (format!("{order:?}"), "Nokia"),
        ] {
            assert!(!text.contains(SECRET), "пароль попал в Debug: {text}");
            assert!(text.contains("\"***\""), "{text}");
            assert!(text.contains(brand), "{text}");
        }
    }

    #[test]
    fn debug_output_masks_device_pattern() {
        const PATTERN: &str = "75319";
        let new = NewOrder {
            device_pattern: PATTERN.into(),
            brand: "Samsung".into(),
            ..Default::default()
        };
        let patch = OrderPatch {
            device_pattern: Some(PATTERN.into()),
            brand: Some("Apple".into()),
            ..Default::default()
        };
        let order = order_with("", PATTERN);
        for (text, brand, mask) in [
            (format!("{new:?}"), "Samsung", "device_pattern: \"***\""),
            (
                format!("{patch:?}"),
                "Apple",
                "device_pattern: Some(\"***\")",
            ),
            (format!("{order:?}"), "Nokia", "device_pattern: \"***\""),
        ] {
            assert!(!text.contains(PATTERN), "ключ попал в Debug: {text}");
            assert!(text.contains(mask), "{text}");
            assert!(text.contains(brand), "{text}");
        }
    }
}
