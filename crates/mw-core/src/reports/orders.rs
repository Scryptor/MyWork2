//! Отчёт по выданным заказам: итоги, разрезы и шкала времени.
//!
//! В отчёт входят заказы, выданные сейчас (вид текущего статуса «выдан»), не удалённые, с датой
//! выдачи в периоде. Суммы считаются в Rust с проверкой переполнения: `SUM` на PostgreSQL отдаёт
//! `numeric`, а строк на одну выборку немного.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{Datelike, Days, NaiveDate, NaiveDateTime};
use mw_db::entity::{
    client, client_phone, order, order_device, order_part, order_rate_source, service_point,
    status, user,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::report::{is_without_repair, master_pay};
use mw_domain::search::normalize_search;
use mw_domain::settlement::{SettlementInput, calculate_settlement};
use mw_domain::status::StatusKind;
use mw_domain::stock::part_sum;
use mw_domain::validation::FieldError;
use mw_domain::warranty::WarrantyState;
use sea_orm::sea_query::{Condition, Expr, ExprTrait, Order, Query};
use sea_orm::{ConnectionTrait, EntityTrait, StatementBuilder};
use serde::{Deserialize, Serialize};

use super::{FinanceChange, OrderFinance, check_period, finance, period_bounds, point_title};
use crate::core::read_snapshot;
use crate::master_rates::ReportRates;
use crate::orders::device_line;
use crate::{Actor, Core, CoreError};

/// Самый длинный период, который рисуется по дням; дальше — по месяцам.
const MAX_DAY_STEPS: i64 = 62;

/// Сколько точек шкалы отдаётся самое большее (при шаге «месяц»).
const MAX_TIMELINE_POINTS: u32 = 600;

/// Подпись группы без значения в разрезе (кроме мастера и точки).
const UNSPECIFIED: &str = "Не указан";

/// Разрез отчёта.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ReportGroupBy {
    /// По мастерам.
    #[default]
    Master,
    /// По точкам обслуживания.
    ServicePoint,
    /// По типам устройств.
    DeviceType,
    /// По брендам.
    Brand,
    /// По источникам: откуда клиент узнал о сервисе.
    Source,
}

/// Шаг шкалы времени.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ReportStep {
    /// Точка — день.
    Day,
    /// Точка — месяц (первое число).
    Month,
}

/// Условия отчёта по заказам.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ReportFilter {
    /// Первый день периода по дате выдачи, включительно; пусто — без нижней границы.
    pub from: Option<NaiveDate>,
    /// Последний день периода по дате выдачи, включительно; пусто — без верхней границы.
    pub to: Option<NaiveDate>,
    /// Только эта точка обслуживания.
    pub service_point_id: Option<i64>,
    /// Только этот мастер (пользователь).
    pub master_user_id: Option<i64>,
    /// Тип устройства; сравнение без учёта регистра.
    pub device_type: Option<String>,
    /// Бренд; сравнение без учёта регистра.
    pub brand: Option<String>,
    /// Источник клиента; сравнение без учёта регистра.
    pub source: Option<String>,
    /// Разрез: по чему делить итоги на группы; по умолчанию — по мастерам.
    #[serde(default)]
    pub group_by: ReportGroupBy,
}

/// Итоги по набору заказов.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct ReportTotals {
    /// Сколько заказов.
    pub orders: u64,
    /// Из них закрыто без ремонта.
    pub without_repair: u64,
    /// Повторы неисправности вне проверки гарантии.
    pub repeat_defects: u64,
    pub warranty_cases: u64,
    /// Подтверждённая гарантия, включая согласованные допработы.
    pub warranty_covered: u64,
    pub warranty_rejected: u64,
    pub warranty_no_fault: u64,
    /// Затраты обращений с подтверждённой гарантией. Уже входят в общие затраты.
    pub warranty_costs: Money,
    /// Выручка по согласованным допработам. Уже входит в общую выручку.
    pub warranty_extras: Money,
    /// Выручка за услуги с учётом срочности, скидок и уступок.
    pub revenue: Money,
    /// Уступка по соглашению с клиентом, отдельно от скидки.
    pub waiver: Money,
    /// Согласовано к выплате за выкуп. Не входит в выручку или затраты.
    pub buyout: Money,
    /// Скидки.
    pub discounts: Money,
    /// Затраты: расходы и запчасти.
    pub costs: Money,
    /// Прибыль: выручка минус затраты.
    pub profit: Money,
    /// Оплата мастерам.
    pub master_pay: Money,
    /// Остаток по заказам после начислений, до общих расходов.
    pub workshop: Money,
}

/// Группа разреза.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderReportGroup {
    /// Ключ группы (для фильтра и сравнения).
    pub key: String,
    /// Подпись для человека.
    pub label: String,
    /// Итоги группы.
    pub totals: ReportTotals,
}

/// Точка шкалы времени.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ReportPoint {
    /// День или первое число месяца.
    pub start: NaiveDate,
    /// Итоги за этот день или месяц.
    pub totals: ReportTotals,
}

/// Отчёт по выданным заказам.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderReport {
    /// Итоги по всем заказам отчёта.
    pub totals: ReportTotals,
    /// Группы выбранного разреза: большая выручка сверху.
    pub groups: Vec<OrderReportGroup>,
    /// Шаг шкалы времени.
    pub step: ReportStep,
    /// Шкала времени; пустые дни и месяцы — нули.
    pub timeline: Vec<ReportPoint>,
    /// Для старых клиентов — единственная применённая ставка или текущая общая.
    pub master_percent: u8,
    /// Применённые ставки по возрастанию без повторов. Пусто, если ставок нет.
    pub master_percents: Vec<u8>,
    /// По всей мастерской или точке, только с правом просмотра кассы.
    #[schema(required = true)]
    pub finance: Option<OrderFinance>,
}

/// Заказ в расшифровке столбика отчёта.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ReportDetailRow {
    #[schema(required = true)]
    pub related_order_id: Option<i64>,
    #[schema(required = true)]
    pub warranty_state: Option<WarrantyState>,
    /// Номер заказа.
    pub id: i64,
    /// Дата и время выдачи по местному времени предприятия.
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    /// Имя клиента в заказе.
    pub client_name: String,
    /// Тип, бренд и модель устройства.
    pub device: String,
    /// Имя мастера.
    pub master: String,
    /// Выполненные работы.
    pub work_done: String,
    /// Скидка на заказ.
    pub discount: Money,
    /// Наценка за срочность в копейках.
    pub urgency_fee: Money,
    /// Выручка за услуги с учётом срочности, скидки и уступки.
    pub revenue: Money,
    /// Уступка по соглашению с клиентом, отдельно от скидки.
    pub waiver: Money,
    /// Согласовано к выплате за выкуп. Не входит в выручку или затраты.
    pub buyout: Money,
    /// Расходы и запчасти.
    pub costs: Money,
    /// Прибыль до оплаты мастеру.
    pub profit: Money,
    /// Применённая ставка. Без мастера и при выкупе без выручки — null.
    #[schema(required = true)]
    pub master_percent: Option<u8>,
    /// Остаток по заказу после начисления мастеру.
    pub workshop: Money,
    /// Начислено мастеру за заказ в копейках.
    pub master_pay: Money,
}

/// Выданные заказы за выбранный день или часть календарного месяца.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderReportDetails {
    /// Заказы по возрастанию времени выдачи, затем номера.
    pub rows: Vec<ReportDetailRow>,
    /// Итоги по всем строкам списка.
    pub totals: ReportTotals,
}

/// Заказ отчёта со всем, что нужно листу «Заказы» в Excel.
#[derive(Debug, Clone)]
pub(crate) struct ReportOrderRow {
    pub related_order_id: Option<i64>,
    pub warranty_state: Option<WarrantyState>,
    pub id: i64,
    pub received_at: NaiveDateTime,
    /// `None` — выдан без даты выдачи (в шкалу времени не попадает).
    pub issued_at: Option<NaiveDateTime>,
    pub client_name: String,
    /// Основной телефон клиента (первый); пусто, если телефонов нет.
    pub phone: String,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub malfunction: String,
    pub work_done: String,
    /// Имя мастера: пользователя, а у старых заказов — как записано текстом.
    pub master: String,
    pub master_user_id: Option<i64>,
    pub master_key: String,
    pub service_point_id: Option<i64>,
    /// Название точки; пусто, если точки нет.
    pub service_point: String,
    /// Точка в архиве.
    pub service_point_archived: bool,
    pub source: String,
    /// Источник без регистра и лишних пробелов.
    pub source_key: String,
    pub device_type_key: String,
    pub brand_key: String,
    /// Итог до применения скидки и наценки.
    pub price: Money,
    pub discount: Money,
    /// Наценка за срочность в копейках.
    pub urgency_fee: Money,
    /// Выручка за услуги с учётом срочности, скидки и уступки.
    pub revenue: Money,
    /// Уступка по соглашению с клиентом, отдельно от скидки.
    pub waiver: Money,
    /// Согласовано к выплате за выкуп. Не входит в выручку или затраты.
    pub buyout: Money,
    /// Расходы и запчасти.
    pub costs: Money,
    pub profit: Money,
    pub master_percent: Option<u8>,
    pub master_pay: Money,
    pub workshop: Money,
    pub without_repair: bool,
}

fn overflow() -> CoreError {
    CoreError::Internal("сумма отчёта не помещается в число".into())
}

pub(super) fn add(a: Money, b: Money) -> Result<Money, CoreError> {
    a.checked_add(b).ok_or_else(overflow)
}

pub(super) fn sub(a: Money, b: Money) -> Result<Money, CoreError> {
    a.checked_sub(b).ok_or_else(overflow)
}

pub(crate) struct IssuedAmounts {
    pub discount: Money,
    pub revenue: Money,
    pub profit: Money,
    pub master_percent: Option<u8>,
    pub master_pay: Money,
}

/// Один расчёт для списка и отчёта. Уступка уменьшает выручку, доплата и сверка — только остаток.
pub(crate) fn issued_amounts(
    mut input: SettlementInput,
    costs: Money,
    buyout: Money,
    warranty_state: Option<WarrantyState>,
    rate: Option<u8>,
) -> Result<IssuedAmounts, CoreError> {
    // Фиксированная надбавка входит в выручку и до указания цены.
    input.price = Some(input.price.unwrap_or_default());
    let totals = calculate_settlement(input).map_err(|_| overflow())?;
    let revenue = totals.service_revenue.unwrap_or_default();
    let profit = sub(revenue, costs)?;
    let master_percent = rate.filter(|_| buyout == Money::ZERO || revenue > Money::ZERO);
    let covered = matches!(
        warranty_state,
        Some(WarrantyState::Covered | WarrantyState::Extras)
    );
    let base = if covered {
        profit.max(Money::ZERO)
    } else {
        profit
    };
    Ok(IssuedAmounts {
        discount: totals.discount,
        revenue,
        profit,
        master_percent,
        master_pay: master_percent.map_or(Money::ZERO, |percent| master_pay(base, percent)),
    })
}

impl ReportTotals {
    fn add_row(&mut self, row: &ReportOrderRow) -> Result<(), CoreError> {
        self.orders += 1;
        if let Some(state) = row.warranty_state {
            self.warranty_cases += 1;
            match state {
                WarrantyState::Covered | WarrantyState::Extras => {
                    self.warranty_covered += 1;
                    self.warranty_costs = add(self.warranty_costs, row.costs)?;
                    if state == WarrantyState::Extras {
                        self.warranty_extras = add(self.warranty_extras, row.revenue)?;
                    }
                }
                WarrantyState::Rejected => self.warranty_rejected += 1,
                WarrantyState::NoFault => self.warranty_no_fault += 1,
                WarrantyState::Pending => {}
            }
        } else if row.related_order_id.is_some() {
            self.repeat_defects += 1;
        }
        self.without_repair += u64::from(row.without_repair);
        self.revenue = add(self.revenue, row.revenue)?;
        self.discounts = add(self.discounts, row.discount)?;
        self.waiver = add(self.waiver, row.waiver)?;
        self.buyout = add(self.buyout, row.buyout)?;
        self.costs = add(self.costs, row.costs)?;
        self.profit = add(self.profit, row.profit)?;
        debug_assert!(row.master_percent.is_some() || row.master_pay == Money::ZERO);
        self.master_pay = add(self.master_pay, row.master_pay)?;
        self.workshop = sub(self.profit, self.master_pay)?;
        Ok(())
    }
}

/// Самое частое написание на каждый ключ; при равенстве — меньшее по порядку символов.
#[derive(Default)]
struct Spellings(HashMap<String, HashMap<String, u64>>);

impl Spellings {
    fn add(&mut self, key: &str, raw: &str) {
        let raw = raw.trim();
        if !raw.is_empty() {
            *self
                .0
                .entry(key.to_owned())
                .or_default()
                .entry(raw.to_owned())
                .or_default() += 1;
        }
    }

    fn best(&self, key: &str) -> Option<String> {
        let spellings = self.0.get(key)?;
        spellings
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(raw, _)| raw.clone())
    }
}

/// Условия, общие для заказов и запчастей: выдан сейчас, не удалён, период, точка, мастер, ключи.
pub(super) fn base_condition(filter: &ReportFilter) -> Condition {
    let o = |c: order::Column| Expr::col((order::Entity, c));
    let mut cond = Condition::all()
        .add(Expr::col((status::Entity, status::Column::Kind)).eq(StatusKind::Issued.as_str()))
        .add(o(order::Column::DeletedAt).is_null());
    let (not_before, before) = period_bounds(filter.from, filter.to);
    if let Some(at) = not_before {
        cond = cond.add(o(order::Column::IssuedAt).gte(at));
    }
    if let Some(at) = before {
        cond = cond.add(o(order::Column::IssuedAt).lt(at));
    }
    if let Some(id) = filter.service_point_id {
        cond = cond.add(o(order::Column::ServicePointId).eq(id));
    }
    if let Some(id) = filter.master_user_id {
        cond = cond.add(o(order::Column::MasterUserId).eq(id));
    }
    for (value, column) in [
        (&filter.device_type, order::Column::DeviceTypeKey),
        (&filter.brand, order::Column::BrandKey),
    ] {
        let key = value.as_deref().map(normalize_search).unwrap_or_default();
        if !key.is_empty() {
            cond = cond.add(o(column).eq(key));
        }
    }
    cond
}

pub(super) fn order_status_join(
    q: &mut sea_orm::sea_query::SelectStatement,
) -> &mut sea_orm::sea_query::SelectStatement {
    q.inner_join(
        status::Entity,
        Expr::col((order::Entity, order::Column::StatusId))
            .equals((status::Entity, status::Column::Id)),
    )
}

/// Подписи для Excel берём из того же снимка, даже если у точки или мастера не было заказов.
pub(crate) struct ReportRows {
    pub(crate) rows: Vec<ReportOrderRow>,
    points: HashMap<i64, service_point::Model>,
    pub(crate) filter_master: Option<String>,
}

impl ReportRows {
    pub(crate) fn point_label(&self, id: i64) -> Option<String> {
        self.points
            .get(&id)
            .map(|p| point_title(&p.name, p.archived))
    }
}

impl Core {
    /// Заказы отчёта по возрастанию даты выдачи, затем номера, с посчитанными суммами.
    async fn report_rows(
        tx: &sea_orm::DatabaseTransaction,
        filter: &ReportFilter,
        details: bool,
    ) -> Result<ReportRows, CoreError> {
        let backend = tx.get_database_backend();

        let o = |c: order::Column| (order::Entity, c);
        let mut q = Query::select();
        q.columns([
            o(order::Column::Id),
            o(order::Column::ReceivedAt),
            o(order::Column::IssuedAt),
            o(order::Column::DeviceType),
            o(order::Column::Brand),
            o(order::Column::Model),
        ]);
        if details {
            q.column(o(order::Column::Malfunction));
        } else {
            q.expr(Expr::cust("''"));
        }
        q.columns([
            o(order::Column::WorkDone),
            o(order::Column::Master),
            o(order::Column::MasterUserId),
            o(order::Column::MasterKey),
            o(order::Column::ServicePointId),
            o(order::Column::FinalPrice),
            o(order::Column::Discount),
            o(order::Column::ExtraCosts),
            o(order::Column::DeviceTypeKey),
            o(order::Column::BrandKey),
        ]);
        if details {
            q.column((client::Entity, client::Column::FullName))
                .column((client::Entity, client::Column::Source))
                .column((client_phone::Entity, client_phone::Column::Phone));
        } else {
            q.expr(Expr::cust("''"))
                .column((client::Entity, client::Column::Source))
                .expr(Expr::cust("''"));
        }
        q.column(o(order::Column::UrgencyFee))
            .column(o(order::Column::SettlementWaiver))
            .column(o(order::Column::SettlementBuyout))
            .column((order_device::Entity, order_device::Column::RelatedOrderId))
            .column((order_device::Entity, order_device::Column::WarrantyState))
            .column((
                order_rate_source::Entity,
                order_rate_source::Column::RateKey,
            ))
            .from(order::Entity)
            .left_join(
                order_rate_source::Entity,
                Expr::col(o(order::Column::Id)).equals((
                    order_rate_source::Entity,
                    order_rate_source::Column::OrderId,
                )),
            )
            .left_join(
                order_device::Entity,
                Expr::col(o(order::Column::Id))
                    .equals((order_device::Entity, order_device::Column::OrderId)),
            );
        order_status_join(&mut q).inner_join(
            client::Entity,
            Expr::col((order::Entity, order::Column::ClientId))
                .equals((client::Entity, client::Column::Id)),
        );
        if details {
            q.column((client_phone::Entity, client_phone::Column::Country))
                .left_join(
                    client_phone::Entity,
                    Condition::all()
                        .add(
                            Expr::col((client_phone::Entity, client_phone::Column::ClientId))
                                .equals((order::Entity, order::Column::ClientId)),
                        )
                        .add(
                            Expr::col((client_phone::Entity, client_phone::Column::Position)).eq(0),
                        ),
                );
        }
        q.cond_where(base_condition(filter))
            .order_by((order::Entity, order::Column::IssuedAt), Order::Asc)
            .order_by((order::Entity, order::Column::Id), Order::Asc);

        let source_key = filter
            .source
            .as_deref()
            .map(normalize_search)
            .unwrap_or_default();
        let raw_rows = tx
            .query_all_raw(StatementBuilder::build(&q, &backend))
            .await?;

        // Названия точек и имена мастеров-пользователей.
        let points: HashMap<i64, service_point::Model> = service_point::Entity::find()
            .all(tx)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
        let mut users: HashMap<i64, String> = user::Entity::find()
            .all(tx)
            .await?
            .into_iter()
            .map(|u| (u.id, crate::auth::shown_name(&u).to_owned()))
            .collect();
        let parts = Self::report_parts_cost(tx, filter).await?;
        let rates = ReportRates::load(tx).await?;

        let mut rows = Vec::with_capacity(raw_rows.len());
        for r in &raw_rows {
            let source: String = r.try_get_by_index(18)?;
            if !source_key.is_empty() && normalize_search(&source) != source_key {
                continue;
            }
            let id: i64 = r.try_get_by_index(0)?;
            let issued_at: Option<NaiveDateTime> = r.try_get_by_index(2)?;
            let work_done: String = r.try_get_by_index(7)?;
            let master_text: String = r.try_get_by_index(8)?;
            let master_user_id: Option<i64> = r.try_get_by_index(9)?;
            let master_key: String = r.try_get_by_index(10)?;
            let service_point_id: Option<i64> = r.try_get_by_index(11)?;
            let price = r
                .try_get_by_index::<Option<i64>>(12)?
                .map(Money::from_kopecks);
            let discount = Money::from_kopecks(r.try_get_by_index(13)?);
            let extra_costs = Money::from_kopecks(r.try_get_by_index(14)?);

            let urgency_fee = Money::from_kopecks(r.try_get_by_index(20)?);
            let waiver = Money::from_kopecks(r.try_get_by_index(21)?);
            let buyout = Money::from_kopecks(r.try_get_by_index(22)?);
            let costs = add(extra_costs, parts.get(&id).copied().unwrap_or_default())?;
            let has_master = master_user_id.is_some() || !master_key.is_empty();
            let warranty_state = crate::orders::devices::state(
                &r.try_get::<Option<String>>("", "warranty_state")?
                    .unwrap_or_default(),
            )?;
            let rate_key: Option<String> = r.try_get("", "rate_key")?;
            let IssuedAmounts {
                discount,
                revenue,
                profit,
                master_percent,
                master_pay,
            } = issued_amounts(
                SettlementInput {
                    price,
                    urgency_fee,
                    discount,
                    waiver,
                    ..Default::default()
                },
                costs,
                buyout,
                warranty_state,
                has_master.then(|| rates.percent(master_user_id, issued_at, rate_key.as_deref())),
            )?;
            rows.push(ReportOrderRow {
                id,
                related_order_id: r.try_get("", "related_order_id")?,
                warranty_state,
                received_at: r.try_get_by_index(1)?,
                issued_at,
                client_name: r.try_get_by_index(17)?,
                phone: if details {
                    mw_domain::phone::display(
                        &r.try_get_by_index::<Option<String>>(19)?
                            .unwrap_or_default(),
                        r.try_get::<Option<String>>("", "country")?.as_deref(),
                    )
                } else {
                    String::new()
                },
                device_type: r.try_get_by_index(3)?,
                brand: r.try_get_by_index(4)?,
                model: r.try_get_by_index(5)?,
                malfunction: r.try_get_by_index(6)?,
                without_repair: is_without_repair(&work_done),
                work_done,
                master: master_user_id
                    .and_then(|u| users.get(&u).cloned())
                    .unwrap_or(master_text),
                master_user_id,
                master_key,
                service_point: service_point_id
                    .and_then(|p| points.get(&p))
                    .map(|p| p.name.clone())
                    .unwrap_or_default(),
                service_point_archived: service_point_id
                    .and_then(|p| points.get(&p))
                    .is_some_and(|p| p.archived),
                service_point_id,
                source_key: normalize_search(&source),
                source,
                device_type_key: r.try_get_by_index(15)?,
                brand_key: r.try_get_by_index(16)?,
                price: price.unwrap_or_default(),
                waiver,
                buyout,
                discount,
                urgency_fee,
                revenue,
                costs,
                profit,
                master_percent,
                master_pay,
                workshop: sub(profit, master_pay)?,
            });
        }
        Ok(ReportRows {
            rows,
            points,
            filter_master: filter.master_user_id.and_then(|id| users.remove(&id)),
        })
    }

    /// Стоимость запчастей по заказам отчёта.
    async fn report_parts_cost(
        tx: &impl ConnectionTrait,
        filter: &ReportFilter,
    ) -> Result<HashMap<i64, Money>, CoreError> {
        let backend = tx.get_database_backend();
        let mut q = Query::select();
        q.columns([
            (order_part::Entity, order_part::Column::OrderId),
            (order_part::Entity, order_part::Column::Price),
            (order_part::Entity, order_part::Column::Quantity),
        ])
        .from(order_part::Entity)
        .inner_join(
            order::Entity,
            Expr::col((order_part::Entity, order_part::Column::OrderId))
                .equals((order::Entity, order::Column::Id)),
        );
        order_status_join(&mut q).cond_where(base_condition(filter));
        let mut sums: HashMap<i64, Money> = HashMap::new();
        for r in tx
            .query_all_raw(StatementBuilder::build(&q, &backend))
            .await?
        {
            let order_id: i64 = r.try_get_by_index(0)?;
            let price: i64 = r.try_get_by_index(1)?;
            let quantity: i64 = r.try_get_by_index(2)?;
            let line = part_sum(Money::from_kopecks(price), quantity).ok_or_else(overflow)?;
            let sum = sums.entry(order_id).or_default();
            *sum = sum.checked_add(line).ok_or_else(overflow)?;
        }
        Ok(sums)
    }

    /// Отчёт по выданным заказам; нужно право «Отчёты».
    pub async fn order_report(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
    ) -> Result<OrderReport, CoreError> {
        Ok(self.report_with_rows(actor, filter, false).await?.0)
    }

    /// Строки и суммы одного столбика; нужны право «Отчёты» и обе даты в одном месяце.
    pub async fn order_report_details(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
    ) -> Result<OrderReportDetails, CoreError> {
        actor.require(Permission::ReportsView)?;
        check_period(filter.from, filter.to)?;
        let required = |field| CoreError::Validation(vec![FieldError::new(field, "required")]);
        let from = filter.from.ok_or_else(|| required("from"))?;
        let to = filter.to.ok_or_else(|| required("to"))?;
        if month_start(from) != month_start(to) {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "to",
                "out_of_range",
                "Выберите дни в пределах одного календарного месяца",
            )]));
        }
        let tx = read_snapshot(&self.db).await?;
        let orders = Self::report_rows(&tx, filter, true).await?.rows;
        tx.commit().await?;
        let mut totals = ReportTotals::default();
        let mut rows = Vec::with_capacity(orders.len());
        for order in orders {
            totals.add_row(&order)?;
            rows.push(ReportDetailRow {
                id: order.id,
                related_order_id: order.related_order_id,
                warranty_state: order.warranty_state,
                issued_at: order.issued_at,
                client_name: order.client_name,
                device: device_line(&order.device_type, &order.brand, &order.model),
                master: order.master,
                work_done: order.work_done,
                discount: order.discount,
                waiver: order.waiver,
                buyout: order.buyout,
                urgency_fee: order.urgency_fee,
                revenue: order.revenue,
                costs: order.costs,
                profit: order.profit,
                master_percent: order.master_percent,
                master_pay: order.master_pay,
                workshop: order.workshop,
            });
        }
        Ok(OrderReportDetails { rows, totals })
    }

    /// Отчёт и заказы, по которым он посчитан (одна выборка): для файла Excel.
    pub(crate) async fn report_with_rows(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
        details: bool,
    ) -> Result<(OrderReport, ReportRows), CoreError> {
        self.report_snapshot(actor, filter, details, None).await
    }

    /// Проверка изменений в отчёте без сохранения.
    pub async fn preview_order_finance(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
        change: FinanceChange,
    ) -> Result<OrderReport, CoreError> {
        finance::require_edit(actor)?;
        Ok(self
            .report_snapshot(actor, filter, false, Some(change))
            .await?
            .0)
    }

    async fn report_snapshot(
        &self,
        actor: &Actor,
        filter: &ReportFilter,
        details: bool,
        preview: Option<FinanceChange>,
    ) -> Result<(OrderReport, ReportRows), CoreError> {
        actor.require(Permission::ReportsView)?;
        check_period(filter.from, filter.to)?;
        let tx = read_snapshot(&self.db).await?;
        let data = Self::report_rows(&tx, filter, details).await?;
        let rows = &data.rows;
        let finance =
            finance::finance(&tx, actor, filter, rows, self.now().date(), preview).await?;
        tx.commit().await?;
        let mut totals = ReportTotals::default();
        let mut rates = BTreeSet::new();
        for row in rows {
            totals.add_row(row)?;
            if let Some(percent) = row.master_percent {
                rates.insert(percent);
            }
        }
        let master_percents: Vec<_> = rates.into_iter().collect();
        let (step, timeline) = timeline(filter, rows)?;
        let report = OrderReport {
            totals,
            groups: groups(filter.group_by, rows)?,
            step,
            timeline,
            master_percent: match master_percents.as_slice() {
                [percent] => *percent,
                _ => self.settings().master_percent,
            },
            master_percents,
            finance,
        };
        Ok((report, data))
    }
}

/// Ключ группы строки в этом разрезе.
fn group_key(by: ReportGroupBy, row: &ReportOrderRow) -> String {
    match by {
        ReportGroupBy::Master => match row.master_user_id {
            Some(id) => format!("user:{id}"),
            None if row.master_key.is_empty() => String::new(),
            None => format!("name:{}", row.master_key),
        },
        ReportGroupBy::ServicePoint => row
            .service_point_id
            .map(|id| id.to_string())
            .unwrap_or_default(),
        ReportGroupBy::DeviceType => row.device_type_key.clone(),
        ReportGroupBy::Brand => row.brand_key.clone(),
        ReportGroupBy::Source => row.source_key.clone(),
    }
}

pub(crate) fn groups(
    by: ReportGroupBy,
    rows: &[ReportOrderRow],
) -> Result<Vec<OrderReportGroup>, CoreError> {
    let mut spellings = Spellings::default();
    let mut totals: BTreeMap<String, ReportTotals> = BTreeMap::new();
    // Подписи точек и пользователей берутся из строк: они уже подставлены в заказы отчёта.
    let mut fixed: HashMap<String, String> = HashMap::new();
    for row in rows {
        let key = group_key(by, row);
        totals.entry(key.clone()).or_default().add_row(row)?;
        match by {
            ReportGroupBy::Master if row.master_user_id.is_some() => {
                fixed.insert(key, row.master.clone());
            }
            ReportGroupBy::Master => spellings.add(&key, &row.master),
            ReportGroupBy::ServicePoint => {
                fixed.insert(
                    key,
                    point_title(&row.service_point, row.service_point_archived),
                );
            }
            ReportGroupBy::DeviceType => spellings.add(&key, &row.device_type),
            ReportGroupBy::Brand => spellings.add(&key, &row.brand),
            ReportGroupBy::Source => spellings.add(&key, &row.source),
        }
    }
    let mut list: Vec<OrderReportGroup> = totals
        .into_iter()
        .map(|(key, totals)| {
            let label = if key.is_empty() {
                match by {
                    ReportGroupBy::Master => "Без мастера",
                    ReportGroupBy::ServicePoint => "Без точки",
                    _ => UNSPECIFIED,
                }
                .to_owned()
            } else {
                fixed
                    .get(&key)
                    .cloned()
                    .or_else(|| spellings.best(&key))
                    .unwrap_or_else(|| key.clone())
            };
            OrderReportGroup { key, label, totals }
        })
        .collect();
    // Большая выручка сверху; при равенстве группа «без значения» — последней, затем по подписи.
    list.sort_by(|a, b| {
        b.totals
            .revenue
            .cmp(&a.totals.revenue)
            .then_with(|| a.key.is_empty().cmp(&b.key.is_empty()))
            .then_with(|| a.label.cmp(&b.label))
    });
    Ok(list)
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap_or(date)
}

fn next_month(date: NaiveDate) -> Option<NaiveDate> {
    date.checked_add_months(chrono::Months::new(1))
}

/// Шаг и точки шкалы: по дням, если в периоде не больше 62 дней, иначе по месяцам. Без обеих
/// границ («всё время») — по месяцам от первой до последней выдачи. Нехватающая граница берётся из
/// данных; без данных шкала пуста.
fn timeline(
    filter: &ReportFilter,
    rows: &[ReportOrderRow],
) -> Result<(ReportStep, Vec<ReportPoint>), CoreError> {
    // Заказы без даты выдачи (в «всё время») на шкалу не попадают; сортировка БД ставит их
    // в начало или в конец, поэтому границы — по заказам с датой.
    let first = rows.iter().find_map(|r| r.issued_at).map(|d| d.date());
    let last = rows
        .iter()
        .rev()
        .find_map(|r| r.issued_at)
        .map(|d| d.date());
    let all_time = filter.from.is_none() && filter.to.is_none();
    let (Some(mut start), Some(mut end)) = (filter.from.or(first), filter.to.or(last)) else {
        return Ok((ReportStep::Month, Vec::new()));
    };
    let step = if !all_time && (end - start).num_days() < MAX_DAY_STEPS {
        ReportStep::Day
    } else {
        ReportStep::Month
    };

    if step == ReportStep::Month {
        // Слишком длинный период: сначала только месяцы с выдачами, потом последние месяцы.
        let months = |a: NaiveDate, b: NaiveDate| {
            (b.year() - a.year()) * 12 + b.month() as i32 - a.month() as i32 + 1
        };
        let limit = MAX_TIMELINE_POINTS as i32;
        if months(start, end) > limit
            && let (Some(first), Some(last)) = (first, last)
        {
            start = Ord::max(start, first);
            end = Ord::min(end, last);
        }
        if months(start, end) > limit
            && let Some(clipped) =
                month_start(end).checked_sub_months(chrono::Months::new(MAX_TIMELINE_POINTS - 1))
        {
            start = clipped;
        }
    }

    let mut points: Vec<ReportPoint> = Vec::new();
    let mut cursor = match step {
        ReportStep::Day => start,
        ReportStep::Month => month_start(start),
    };
    while cursor <= end {
        points.push(ReportPoint {
            start: cursor,
            totals: ReportTotals::default(),
        });
        let next = match step {
            ReportStep::Day => cursor.checked_add_days(Days::new(1)),
            ReportStep::Month => next_month(cursor),
        };
        match next {
            Some(n) => cursor = n,
            None => break,
        }
    }
    // Строки идут по возрастанию даты, точки тоже: один проход.
    let mut index = 0;
    for row in rows {
        let Some(issued) = row.issued_at else {
            continue;
        };
        let at = match step {
            ReportStep::Day => issued.date(),
            ReportStep::Month => month_start(issued.date()),
        };
        while index < points.len() && points[index].start < at {
            index += 1;
        }
        if let Some(point) = points.get_mut(index).filter(|p| p.start == at) {
            point.totals.add_row(row)?;
        }
    }
    Ok((step, points))
}
