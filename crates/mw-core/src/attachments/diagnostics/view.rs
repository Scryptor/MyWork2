//! Из одной проверенной редакции формируем карточку без двоичного архива.
use super::{
    Actor, Core, CoreError, DiagnosticAttempt, DiagnosticDevice, DiagnosticHistory,
    DiagnosticLine as Line, DiagnosticProperty, DiagnosticReceipt, DiagnosticTone as Tone,
    DiagnosticView, comparison, damaged, events, read_snapshot, store,
};
use mw_db::entity::diagnostic;
use pcd::{
    Device, Driver, Period, Report, RunMode, Signature, Workload, ui::presentation as labels,
};
use sea_orm::ConnectionTrait;
use std::{collections::HashMap, io::Cursor};

pub(super) struct Snapshot {
    receipt: DiagnosticReceipt,
    bytes: Vec<u8>,
}

impl Snapshot {
    pub(super) async fn read(
        db: &impl ConnectionTrait,
        row: diagnostic::Model,
    ) -> Result<Self, CoreError> {
        let bytes = store::read(db, &row).await?;
        Ok(Self {
            receipt: row.try_into()?,
            bytes,
        })
    }

    pub(super) fn open(self) -> Result<(DiagnosticReceipt, Report), CoreError> {
        if store::digest(&self.bytes) != self.receipt.sha256 {
            return Err(damaged());
        }
        let report = pcd::report::decode(Cursor::new(self.bytes)).map_err(|_| damaged())?;
        if report.report_id.to_string() != self.receipt.report_id
            || report.revision != self.receipt.revision
        {
            return Err(damaged());
        }
        Ok((self.receipt, report))
    }
}

impl From<labels::Tone> for Tone {
    fn from(tone: labels::Tone) -> Self {
        match tone {
            labels::Tone::Muted => Self::Muted,
            labels::Tone::Info => Self::Info,
            labels::Tone::Good => Self::Good,
            labels::Tone::Warning => Self::Warning,
            labels::Tone::Problem => Self::Problem,
            labels::Tone::Neutral => Self::Neutral,
        }
    }
}

impl From<labels::Line> for Line {
    fn from(line: labels::Line) -> Self {
        Self {
            label: line.label,
            value: line.value,
            tone: line.tone.into(),
        }
    }
}
fn line(label: &str, value: impl Into<String>) -> Line {
    Line {
        label: label.to_owned(),
        value: value.into(),
        tone: Tone::Neutral,
    }
}

fn driver(core: &Core, rows: &mut Vec<Line>, title: &str, d: &Driver) {
    let mut signature = line(title, labels::signature(d.signature));
    if matches!(d.signature, Signature::Invalid | Signature::Unsigned) {
        signature.tone = Tone::Warning;
    }
    rows.push(signature);
    for (label, v) in [
        ("Поставщик", &d.provider),
        ("Версия", &d.version),
        ("Файл INF", &d.inf),
        ("Подписант", &d.signer),
    ] {
        if let Some(value) = v {
            rows.push(line(label, value));
        }
    }
    if let Some(date) = d.date {
        rows.push(line("Дата пакета INF", date.format("%d.%m.%Y").to_string()));
    }
    if let Some(at) = d.installed_at {
        rows.push(line(
            "Установлен",
            core.local_time(at).format("%d.%m.%Y %H:%M").to_string(),
        ));
    }
}

type Numbers<'a> = HashMap<&'a str, u32>;

fn device(
    core: &Core,
    r: &Report,
    d: &Device,
    number: u32,
    numbers: &Numbers<'_>,
) -> DiagnosticDevice {
    let (status, tone) = labels::device(r, d);
    let mut details = Vec::new();
    if let Some(location) = &d.location {
        details.push(line("Расположение", location));
    }
    if let Some(driver_data) = &d.driver {
        driver(core, &mut details, "Назначенный драйвер", driver_data);
    } else if d.origin == pcd::Origin::Detected {
        details.push(line(
            "Назначенный драйвер",
            if d.problem_code == Some(28) {
                "Нет драйвера"
            } else {
                "Нет сведений"
            },
        ));
    }
    for package in &d.local_packages {
        driver(core, &mut details, "Другой локальный пакет", package);
    }
    if let Some(service) = &d.service {
        details.push(line("Служба", service));
    }
    if let Some(bus) = &d.bus {
        details.push(line("Шина", bus));
    }
    if let Some(parent) = d.parent.as_ref().and_then(|id| numbers.get(id.as_str())) {
        details.push(line("Родительское устройство", format!("№{parent}")));
    }
    if let Some(started) = d.started {
        details.push(line(
            "Запуск",
            if started {
                "Запущено"
            } else {
                "Не запущено"
            },
        ));
    }
    details.extend(d.hardware_ids.iter().map(|id| line("ИД оборудования", id)));
    details.extend(d.compatible_ids.iter().map(|id| line("Совместимый ИД", id)));
    DiagnosticDevice {
        number,
        name: d.name.clone(),
        status,
        tone: tone.into(),
        has_driver: d.driver.is_some(),
        problem_code: d.problem_code,
        details,
    }
}

fn workload(parts: &[Workload]) -> String {
    if parts.is_empty() {
        return "Нет".into();
    }
    parts
        .iter()
        .map(|part| match part {
            Workload::Cpu => "CPU",
            Workload::Gpu => "GPU",
            Workload::Memory => "ОЗУ",
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn profile(r: &Report, numbers: &Numbers<'_>) -> Vec<Line> {
    let mode = match r.run.mode {
        RunMode::None => "Без прогона",
        RunMode::Monitor => "Наблюдение",
        RunMode::Stress => "Нагрузка",
    };
    let mut rows = vec![
        line("Режим", mode),
        line("Питание", labels::power(r.run.power)),
    ];
    if let Some(p) = &r.run.profile {
        rows.extend([
            line("Алгоритм", &p.algorithm),
            line("Выбрано", workload(&p.requested)),
            line("Запущено", workload(&p.started)),
            line("Потоки", p.threads.to_string()),
            line("Память", format!("{} байт", p.memory_bytes)),
            line(
                "Покой, нагрузка, остывание",
                format!("{} с · {} с · {} с", p.idle_s, p.load_s, p.cooldown_s),
            ),
        ]);
        for number in p.targets.iter().filter_map(|id| numbers.get(id.as_str())) {
            let d = &r.devices[*number as usize - 1];
            rows.push(line("Устройство", format!("№{number} · {}", d.name)));
        }
        for limit in &p.limits {
            let source = match limit.source {
                pcd::LimitSource::Simulator => "Учебный пример",
                pcd::LimitSource::ManufacturerSpec => "Данные производителя",
                pcd::LimitSource::Device => "Устройство",
            };
            rows.push(line(
                "Температурный предел",
                format!(
                    "{} · {} °C · {source} · {}",
                    limit.channel, limit.max_degc, limit.rule
                ),
            ));
        }
    }
    for phase in &r.run.phases {
        let finish = phase.end_ms.map_or("на момент снимка".into(), |end| {
            format!("{end} мс")
        });
        rows.push(line(
            labels::phase(phase.phase),
            format!("{} мс — {finish}", phase.start_ms),
        ));
    }
    rows
}

fn build(core: &Core, receipt: DiagnosticReceipt, r: Report) -> Result<DiagnosticView, CoreError> {
    let numbers: Numbers<'_> = r
        .devices
        .iter()
        .enumerate()
        .map(|(i, d)| (d.id.as_str(), i as u32 + 1))
        .collect();
    let devices = r
        .devices
        .iter()
        .enumerate()
        .map(|(i, d)| device(core, &r, d, i as u32 + 1, &numbers))
        .collect();
    let properties = r
        .inventory
        .iter()
        .map(|entry| {
            let (label, value) = labels::property(&r, entry);
            DiagnosticProperty {
                device_number: numbers.get(entry.scope.as_str()).copied(),
                label,
                value,
                source: labels::source(&entry.source).to_owned(),
                missing: entry.value.is_none(),
            }
        })
        .collect();
    let checks = r
        .checks
        .iter()
        .zip(labels::attempt_flags(&r))
        .map(|(c, (latest, confirmed))| {
            let info = labels::check(c);
            DiagnosticAttempt {
                title: info.label,
                device_number: c
                    .device
                    .as_ref()
                    .and_then(|id| numbers.get(id.as_str()).copied()),
                location: c.details.location.clone(),
                attempt: c.attempt,
                at_ms: c.at_ms,
                method: labels::method(c.method).into(),
                status: info.value,
                tone: info.tone.into(),
                latest,
                confirmed,
                details: labels::details(c).into_iter().map(Into::into).collect(),
                note: c.note.clone(),
            }
        })
        .collect();
    let history = r
        .history
        .iter()
        .map(|entry| DiagnosticHistory {
            prior: entry.period == Period::Prior,
            label: labels::history(entry.kind).into(),
            code: entry.code,
            count: entry.count,
            last_at: core.local_time(entry.last_at),
        })
        .collect();
    Ok(DiagnosticView {
        receipt,
        started_at: core.local_time(r.started_at),
        elapsed_ms: r.elapsed_ms,
        highlights: labels::highlights(&r).into_iter().map(Into::into).collect(),
        groups: r
            .collection
            .groups
            .iter()
            .map(|(&g, &s)| labels::group_result(g, s).into())
            .collect(),
        devices,
        properties,
        checks,
        history,
        run: labels::progress(&r).into(),
        profile: profile(&r, &numbers),
        events: events::events(&r),
        channels: comparison::channels(&r)?,
        note: r.note,
    })
}

impl Core {
    pub(super) async fn with_diagnostic<T: Send + 'static>(
        &self,
        actor: &Actor,
        id: i64,
        render: impl FnOnce(DiagnosticReceipt, Report) -> Result<T, CoreError> + Send + 'static,
    ) -> Result<T, CoreError> {
        self.check_diagnostics_access(actor)?;
        let _slot = self
            .diagnostic_reads
            .acquire()
            .await
            .map_err(|_| damaged())?;
        let tx = read_snapshot(&self.db).await?;
        let row = store::visible(self, &tx, id).await?;
        let snapshot = Snapshot::read(&tx, row).await?;
        tx.commit().await?;
        self.diagnostic_gate
            .run(move || {
                let (receipt, r) = snapshot.open()?;
                render(receipt, r)
            })
            .await?
    }

    pub async fn diagnostic_view(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<DiagnosticView, CoreError> {
        let core = self.clone();
        self.with_diagnostic(actor, id, move |receipt, r| build(&core, receipt, r))
            .await
    }
}
