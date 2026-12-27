use sea_orm::entity::prelude::*;

#[derive(Clone, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "orders")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub client_id: i64,
    pub partner_order_number: Option<String>,
    pub partner_order_number_key: String,
    pub service_point_id: Option<i64>,
    pub pickup_point_id: Option<i64>,
    pub storage_rack_id: Option<i64>,
    pub storage_shelf: Option<i32>,
    pub storage_cell: Option<i32>,
    pub status_id: i64,
    /// Ключ доступа к статусу. В карточку, поиск и журнал не попадает.
    pub status_token: Option<String>,
    pub received_at: DateTime,
    pub issued_at: Option<DateTime>,
    /// Отметка первой миграции. Текущий расчёт определяется `settlement_kind`.
    pub legacy_issue: bool,
    pub settlement_kind: String,
    pub settlement_waiver: i64,
    pub settlement_debt: i64,
    pub settlement_paid: i64,
    pub settlement_payment_id: i64,
    pub settlement_buyout: i64,
    pub settlement_reason: String,
    pub settlement_decision_id: Option<i64>,
    /// У этой выдачи ещё можно сверить расчёт по старой программе.
    pub settlement_history: bool,
    /// Данные расчёта до возврата в работу для проверки при отмене возврата.
    pub settlement_snapshot: Option<String>,
    pub prepaid_at: Option<DateTime>,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub serial: String,
    pub serial_kind: Option<String>,
    pub color: String,
    pub device_password: String,
    pub completeness: String,
    pub device_condition: String,
    pub client_part: Option<String>,
    pub client_part_pending: bool,
    /// Снимки проверок вместе с автором и временем в JSON.
    pub checklist: Option<String>,
    pub outgoing_checklist: Option<String>,
    pub malfunction: String,
    pub work_done: String,
    pub internal_comment: String,
    pub master: String,
    pub barcode: String,
    pub estimate_from: Option<i64>,
    pub estimate_to: Option<i64>,
    pub final_price: Option<i64>,
    pub prepayment: i64,
    pub extra_costs: i64,
    pub discount: i64,
    pub discount_bps: Option<i32>,
    pub urgency_fee: i64,
    pub urgency_bps: Option<i32>,
    pub warranty_days: Option<i32>,
    pub warranty_text: String,
    pub warranty_months: Option<i32>,
    pub need_call: bool,
    pub need_parts: bool,
    pub created_at: DateTime,
    pub updated_at: DateTime,
    pub deleted_at: Option<DateTime>,
    pub version: i64,
    pub search_text: String,
    pub status_changed_at: Option<DateTime>,
    pub device_type_key: String,
    pub brand_key: String,
    pub model_key: String,
    pub master_key: String,
    pub request_key: Option<String>,
    /// Мастер заказа — пользователь с отметкой «Мастер»; имя текстом — в `master` (снимок на
    /// момент выбора, у старых заказов — как было записано).
    pub master_user_id: Option<i64>,
    /// Графический ключ в формате `mw_domain::pattern` для сеток 3×3, 4×4 и 5×5.
    /// Пустая строка означает отсутствие ключа.
    pub device_pattern: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Order")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
