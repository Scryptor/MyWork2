//! Показания и разница максимумов берутся из общего алгоритма переносной программы.
use super::{
    Actor, Core, CoreError, DiagnosticChange, DiagnosticChannel, DiagnosticComparison,
    DiagnosticMetric, DiagnosticPhase, DiagnosticPoint, DiagnosticReceipt, DiagnosticSeries,
    damaged, invalid, read_snapshot, store, view::Snapshot,
};
use crate::orders::live_order;
use pcd::{
    Report,
    report::compare::{Coverage, aligned_series, interval},
    ui::presentation as labels,
};

fn description(
    r: &Report,
    index: usize,
    coverage: Coverage,
) -> Result<DiagnosticChannel, CoreError> {
    let c = r.channels.get(index).ok_or_else(damaged)?;
    let (n, d) = r
        .devices
        .iter()
        .enumerate()
        .find(|(_, d)| d.id == c.device)
        .ok_or_else(damaged)?;
    let metric = pcd::report::fields::channel_metric(c, &d.kind).ok_or_else(damaged)?;
    Ok(DiagnosticChannel {
        index: index as u32,
        device: format!("№{} · {}", n + 1, d.name),
        metric: c.metric.clone(),
        label: metric.label().into(),
        unit: labels::raw_unit(c.unit).to_owned(),
        source: labels::source(&c.source).to_owned(),
        start_ms: coverage.start_ms,
        duration_ms: coverage.duration_ms,
        valid: coverage.valid as u32,
        gaps: coverage.gaps as u32,
        min: coverage.min,
        mean: coverage.mean,
        max: coverage.max,
    })
}

fn channel(
    r: &Report,
    index: usize,
    s: &pcd::load::Series,
) -> Result<DiagnosticChannel, CoreError> {
    description(
        r,
        index,
        Coverage {
            start_ms: s.start_ms,
            duration_ms: s.duration_ms,
            valid: s.valid,
            gaps: s.gaps,
            min: s.min,
            mean: s.mean,
            max: s.max,
        },
    )
}

pub(super) fn channels(r: &Report) -> Result<Vec<DiagnosticChannel>, CoreError> {
    (0..r.channels.len())
        .map(|i| channel(r, i, &aligned_series(r, i)))
        .collect()
}

fn series(r: &Report, index: usize) -> Result<DiagnosticSeries, CoreError> {
    if index >= r.channels.len() {
        return Err(invalid(
            "channel",
            "not_found",
            "В отчёте нет такого канала",
        ));
    }
    let s = aligned_series(r, index);
    let channel = channel(r, index, &s)?;
    let (start, end) = interval(r).unwrap_or_default();
    let phases = r
        .run
        .phases
        .iter()
        .filter(|p| p.start_ms >= start)
        .map(|p| DiagnosticPhase {
            label: labels::phase(p.phase).to_owned(),
            start_ms: p.start_ms - start,
            end_ms: p.end_ms.unwrap_or(end).saturating_sub(start),
            completed: p.end_ms.is_some(),
        })
        .collect();
    // Граница между наблюдением и началом профиля может попасть между
    // секундами. Восстанавливаем сетку по первой фазе, включая пустые строки.
    let origin = r.run.phases.first().map_or(start, |p| p.start_ms);
    let shift = (1000 - (start - origin) % 1000) % 1000;
    let mut values = s.segments.into_iter().flatten().peekable();
    let points = (0..s.valid + s.gaps)
        .map(|i| {
            let ms = shift + (i as u64) * 1000;
            DiagnosticPoint {
                ms,
                value: values.next_if(|p| p.ms == ms).map(|p| p.value),
            }
        })
        .collect();
    Ok(DiagnosticSeries {
        channel,
        phases,
        points,
    })
}

fn changes(rows: Vec<labels::Change>) -> Vec<DiagnosticChange> {
    rows.into_iter()
        .map(|r| DiagnosticChange {
            title: r.title,
            before: r.before,
            after: r.after,
            note: r.note,
            tone: r.tone.into(),
        })
        .collect()
}

fn comparison(
    (before, a): (DiagnosticReceipt, Report),
    (after, b): (DiagnosticReceipt, Report),
) -> Result<DiagnosticComparison, CoreError> {
    let (result, tables) =
        labels::comparison(&a, &b).map_err(|e| invalid("after", "pair", e.to_string()))?;
    let metrics = result
        .metrics
        .iter()
        .map(|p| {
            Ok(DiagnosticMetric {
                before: p
                    .before
                    .zip(p.left)
                    .map(|(i, c)| description(&a, i, c))
                    .transpose()?,
                after: p
                    .after
                    .zip(p.right)
                    .map(|(i, c)| description(&b, i, c))
                    .transpose()?,
                delta: p.delta,
                reason: p.reason.map(|x| labels::reason(x).to_owned()),
            })
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(DiagnosticComparison {
        before,
        after,
        metrics,
        issues: result
            .issues
            .into_iter()
            .map(|x| labels::reason(x).to_owned())
            .collect(),
        needs_confirmation: result.needs_confirmation,
        conditions: changes(tables.conditions),
        devices: changes(tables.devices),
        checks: changes(tables.checks),
        smart: changes(tables.smart),
    })
}

impl Core {
    pub async fn diagnostic_series(
        &self,
        actor: &Actor,
        id: i64,
        channel: u32,
    ) -> Result<DiagnosticSeries, CoreError> {
        self.with_diagnostic(actor, id, move |_, r| series(&r, channel as usize))
            .await
    }

    pub async fn diagnostic_comparison(
        &self,
        actor: &Actor,
        before: i64,
        after: i64,
        order_id: i64,
    ) -> Result<DiagnosticComparison, CoreError> {
        self.check_diagnostics_access(actor)?;
        if before == after {
            return Err(invalid("after", "same", "Выберите две разные редакции"));
        }
        let _slots = self
            .diagnostic_reads
            .acquire_many(2)
            .await
            .map_err(|_| damaged())?;
        let tx = read_snapshot(&self.db).await?;
        live_order(&tx, order_id).await?;
        let a = store::visible(self, &tx, before).await?;
        let b = store::visible(self, &tx, after).await?;
        // Первый снимок уже принят. Вторым может быть входящий из окна сверки.
        if a.order_id != Some(order_id) || b.order_id.is_some_and(|id| id != order_id) {
            return Err(invalid(
                "order_id",
                "mismatch",
                "Выберите исходный снимок и повтор из одного заказа",
            ));
        }
        let a = Snapshot::read(&tx, a).await?;
        let b = Snapshot::read(&tx, b).await?;
        tx.commit().await?;
        self.diagnostic_gate
            .run(move || comparison(a.open()?, b.open()?))
            .await?
    }
}
