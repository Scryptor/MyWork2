//! Исходник хранится неизменным, реквизиты привязки и решений находятся снаружи.
use super::{
    Core, CoreError, DiagnosticOrder, DiagnosticSource, DiagnosticStage, DiagnosticSummary,
    MAX_DIAGNOSTIC_BYTES, damaged, invalid, not_found,
};
use crate::orders::live_order;
use chrono::{Duration, NaiveDateTime, SubsecRound};
use mw_db::entity::{diagnostic as d, diagnostic_chunk as part, order};
use mw_domain::barcode::normalize_scanned;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect, Set,
};
use sha2::{Digest, Sha256};
use std::io::Cursor;

pub(super) const TTL: Duration = Duration::days(14);
pub(super) const KEEP_REJECTION: Duration = Duration::days(90);
const CHUNK: usize = 256 * 1024;
const MAX_PENDING: usize = 100;
const QUOTA: i64 = 512 * 1024 * 1024;

/// Сроки квитанций должны совпадать после переноса между СУБД.
pub(super) fn receipt_utc(core: &Core) -> NaiveDateTime {
    core.now_utc().naive_utc().trunc_subsecs(6)
}

pub(super) struct Incoming {
    pub report_id: String,
    pub revision: i64,
    pub sha256: String,
    pub summary: DiagnosticSummary,
    bytes: Vec<u8>,
}

pub(super) enum Origin {
    File(Option<i64>),
    Lan(DiagnosticOrder),
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) async fn check_file(core: &Core, bytes: Vec<u8>) -> Result<Incoming, CoreError> {
    if bytes.len() > MAX_DIAGNOSTIC_BYTES {
        return Err(invalid(
            "report",
            "too_large",
            "Размер отчёта превышает 64 МиБ",
        ));
    }
    let clock = core.clone();
    core.diagnostic_gate
        .run(move || {
            let report = pcd::report::decode(Cursor::new(&bytes)).map_err(|e| {
                let code = match e {
                    pcd::report::ReportError::UnknownVersion(_) => "unsupported",
                    pcd::report::ReportError::Limit(_) => "too_large",
                    _ => "invalid",
                };
                invalid("report", code, e.to_string())
            })?;
            let summary = DiagnosticSummary::from_report(&clock, &report)?;
            Ok(Incoming {
                report_id: report.report_id.to_string(),
                revision: report.revision.into(),
                sha256: digest(&bytes),
                summary,
                bytes,
            })
        })
        .await?
}

pub(super) async fn visible(
    core: &Core,
    db: &impl ConnectionTrait,
    id: i64,
) -> Result<d::Model, CoreError> {
    let row = d::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| not_found(id))?;
    match (row.state.as_str(), row.order_id) {
        ("pending", None) if row.received_utc > (core.now_utc() - TTL).naive_utc() => {}
        ("accepted", Some(order_id)) => {
            live_order(db, order_id).await?;
        }
        _ => return Err(not_found(id)),
    }
    Ok(row)
}

pub(super) async fn read(db: &impl ConnectionTrait, row: &d::Model) -> Result<Vec<u8>, CoreError> {
    let size = usize::try_from(row.size).map_err(|_| damaged())?;
    if !(1..=MAX_DIAGNOSTIC_BYTES).contains(&size) {
        return Err(damaged());
    }
    let mut body = Vec::with_capacity(size);
    let mut next = 0;
    loop {
        let chunks = part::Entity::find()
            .filter(part::Column::DiagnosticId.eq(row.id))
            .filter(part::Column::Part.gte(next))
            .order_by_asc(part::Column::Part)
            .limit(8)
            .all(db)
            .await?;
        let last = chunks.len() < 8;
        for chunk in chunks {
            if chunk.part != next || chunk.bytes.len() != CHUNK.min(size - body.len()) {
                return Err(damaged());
            }
            body.extend(chunk.bytes);
            next += 1;
        }
        if last {
            break;
        }
    }
    if body.len() != size {
        return Err(damaged());
    }
    Ok(body)
}

pub(super) async fn verified(
    core: &Core,
    body: Vec<u8>,
    expected: String,
) -> Result<Vec<u8>, CoreError> {
    core.diagnostic_gate
        .run(move || {
            if digest(&body) == expected {
                Ok(body)
            } else {
                Err(damaged())
            }
        })
        .await?
}

pub(super) fn target_hash(
    receipt: &str,
    target: Option<&DiagnosticOrder>,
    stage: DiagnosticStage,
) -> Result<String, CoreError> {
    // После отказа не остаётся ни номера, ни сводки с этапом. Проверку
    // полного набора реквизитов квитанции по-прежнему можно выполнить.
    let data = serde_json::to_vec(&(receipt, target, stage)).map_err(|_| damaged())?;
    Ok(digest(&data))
}

/// Для импорта из карточки сверяем штрихкод, который ранее указали при
/// отправке файла без номера. Сетевой путь к таблице заказов не обращается.
async fn same_card(
    db: &impl ConnectionTrait,
    old: &d::Model,
    card: Option<&order::Model>,
) -> Result<bool, CoreError> {
    let Some(card) = card else {
        return Ok(false);
    };
    if let Some(id) = old.order_id {
        return Ok(card.id == id);
    }
    let Some(value) = old.target.as_deref() else {
        return Ok(false);
    };
    let proposal: DiagnosticOrder = serde_json::from_str(value).map_err(|_| damaged())?;
    if !matches!(proposal, DiagnosticOrder::Barcode { .. }) || !proposal.matches(card) {
        return Ok(false);
    }
    let other = order::Entity::find()
        .select_only()
        .column(order::Column::Id)
        .filter(order::Column::Barcode.eq(&card.barcode))
        .filter(order::Column::DeletedAt.is_null())
        .filter(order::Column::Id.ne(card.id))
        .into_tuple::<i64>()
        .one(db)
        .await?;
    Ok(other.is_none())
}

async fn capacity(
    db: &impl ConnectionTrait,
    size: i64,
    source: DiagnosticSource,
) -> Result<(), CoreError> {
    let sizes = d::Entity::find()
        .select_only()
        .column(d::Column::Size)
        .filter(d::Column::State.eq("pending"))
        .limit(MAX_PENDING as u64)
        .into_tuple::<i64>()
        .all(db)
        .await?;
    let (slots, bytes) = match source {
        DiagnosticSource::File => (MAX_PENDING, QUOTA),
        DiagnosticSource::Lan => (MAX_PENDING - 10, QUOTA - MAX_DIAGNOSTIC_BYTES as i64),
    };
    if sizes.len() >= slots || sizes.iter().sum::<i64>() + size > bytes {
        return Err(invalid(
            "report",
            "no_room",
            "Входящие заполнены. Разберите полученные отчёты и повторите попытку",
        ));
    }
    Ok(())
}

pub(super) async fn save(
    core: &Core,
    incoming: Incoming,
    origin: Origin,
) -> Result<d::Model, CoreError> {
    let Incoming {
        report_id,
        revision,
        sha256,
        summary,
        bytes,
    } = incoming;
    let size = bytes.len() as i64;
    let tx = core.begin_write().await?;
    prune(core, &tx).await?;
    let (source, card, network) = match origin {
        Origin::File(id) => (
            DiagnosticSource::File,
            match id {
                Some(id) => Some(live_order(&tx, id).await?),
                None => None,
            },
            None,
        ),
        Origin::Lan(target) => (DiagnosticSource::Lan, None, Some(target)),
    };
    let number = card.as_ref().map(|o| DiagnosticOrder::Number { id: o.id });
    let target = match (card.as_ref(), summary.order.as_ref()) {
        // Импорт в карточку, открытую по тому же коду, сохраняет предложение
        // из архива. Неоднозначные старые коды всё равно требуют сверки.
        (Some(c), Some(DiagnosticOrder::Barcode { value }))
            if c.barcode == normalize_scanned(value) =>
        {
            summary.order.as_ref()
        }
        _ => network
            .as_ref()
            .or(number.as_ref())
            .or(summary.order.as_ref()),
    };
    if let Some(old) = d::Entity::find()
        .filter(d::Column::ReportId.eq(&report_id))
        .filter(d::Column::Revision.eq(revision))
        .one(&tx)
        .await?
    {
        if old.sha256 != sha256 {
            return Err(invalid(
                "report",
                "content_conflict",
                "У этой редакции уже есть другое содержимое. Сверьте исходный файл",
            ));
        }
        let lookup_only = source == DiagnosticSource::File && card.is_none();
        if !lookup_only
            && old.target_hash != target_hash(&old.receipt, target, summary.stage)?
            && !same_card(&tx, &old, card.as_ref()).await?
        {
            return Err(invalid(
                "order_id",
                "order_conflict",
                "Эта редакция уже поступила для другого заказа. Откройте её в MyWork для сверки",
            ));
        }
        if source == DiagnosticSource::File
            && let Some(id) = old.order_id
        {
            live_order(&tx, id).await?;
        }
        tx.commit().await?;
        return Ok(old);
    }

    capacity(&tx, size, source).await?;
    let receipt = uuid::Uuid::new_v4().to_string();
    let row = d::ActiveModel {
        target_hash: Set(target_hash(&receipt, target, summary.stage)?),
        receipt: Set(receipt),
        report_id: Set(report_id),
        revision: Set(revision),
        sha256: Set(sha256),
        source: Set(source.code().to_owned()),
        state: Set("pending".to_owned()),
        size: Set(size),
        summary: Set(Some(
            serde_json::to_string(&summary).map_err(|_| damaged())?,
        )),
        target: Set(target
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| damaged())?),
        received_at: Set(core.now()),
        received_utc: Set(receipt_utc(core)),
        ..Default::default()
    }
    .insert(&tx)
    .await?;
    for (n, chunk) in bytes.chunks(CHUNK).enumerate() {
        part::Entity::insert(part::ActiveModel {
            diagnostic_id: Set(row.id),
            part: Set(n as i32),
            bytes: Set(chunk.to_vec()),
        })
        .exec_without_returning(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(row)
}

pub(super) async fn reject(
    core: &Core,
    tx: &DatabaseTransaction,
    id: i64,
    version: i64,
) -> Result<d::Model, CoreError> {
    part::Entity::delete_many()
        .filter(part::Column::DiagnosticId.eq(id))
        .exec(tx)
        .await?;
    d::ActiveModel {
        id: Set(id),
        state: Set("rejected".to_owned()),
        size: Set(0),
        summary: Set(None),
        target: Set(None),
        note: Set(None),
        decided_at: Set(Some(core.now())),
        decided_utc: Set(Some(receipt_utc(core))),
        version: Set(version + 1),
        ..Default::default()
    }
    .update(tx)
    .await
    .map_err(Into::into)
}

fn deadlines(core: &Core) -> (Condition, Condition) {
    let now = core.now_utc();
    (
        Condition::all()
            .add(d::Column::State.eq("pending"))
            .add(d::Column::ReceivedUtc.lte((now - TTL).naive_utc())),
        Condition::all()
            .add(d::Column::State.eq("rejected"))
            .add(d::Column::DecidedUtc.lte((now - KEEP_REJECTION).naive_utc())),
    )
}

pub(super) async fn maintenance_due(core: &Core) -> Result<bool, CoreError> {
    let (pending, rejected) = deadlines(core);
    Ok(d::Entity::find()
        .select_only()
        .column(d::Column::Id)
        .filter(Condition::any().add(pending).add(rejected))
        .into_tuple::<i64>()
        .one(&core.db)
        .await?
        .is_some())
}

pub(super) async fn prune(core: &Core, tx: &DatabaseTransaction) -> Result<u64, CoreError> {
    let (pending, rejected) = deadlines(core);
    let expired = d::Entity::find()
        .select_only()
        .columns([d::Column::Id, d::Column::Version])
        .filter(pending)
        .into_tuple::<(i64, i64)>()
        .all(tx)
        .await?;
    for &(id, version) in &expired {
        reject(core, tx, id, version).await?;
    }
    let removed = d::Entity::delete_many().filter(rejected).exec(tx).await?;
    Ok(expired.len() as u64 + removed.rows_affected)
}
