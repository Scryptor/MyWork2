//! Восстановление только в память. Имена рабочего каталога и его частей
//! вычисляются здесь, пути из метаданных или из отчёта никогда не открываются.
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, Read},
    path::Path,
    sync::Arc,
};

use super::{
    MAX_REPORT_BYTES, MAX_SAMPLES_BYTES, SaveError, SavedRevision, archive,
    checkpoint::{SAMPLES, STATE_HEADER, STATE_OVERHEAD, check_report, missing_worker_outcome},
    store::{Owner, digest, read_bounded, regular},
    validate,
};
use crate::{
    Baseline, CheckStatus, GroupState, InterruptReason, Report, ReportEvent, RunState, State,
    StopReason, Uuid,
};

#[derive(Debug)]
pub struct Recovery {
    pub report_id: Uuid,
    /// Наибольший известный номер исходного осмотра, включая неполные записи.
    pub reserved: u32,
    /// Исходные подтверждённые байты, пригодные для повтора без нового снимка.
    pub latest: Option<SavedRevision>,
    /// Восстановленные изменения. Для сохранения требуется явный экспорт.
    pub working: Option<RestoredCheckpoint>,
    pub damaged_generation: bool,
}

impl Recovery {
    fn new(report_id: Uuid) -> Self {
        Self {
            report_id,
            reserved: 0,
            latest: None,
            working: None,
            damaged_generation: false,
        }
    }
}

#[derive(Debug)]
pub struct RestoredCheckpoint {
    pub generation: u64,
    pub report: Arc<Report>,
}

struct Generation {
    number: u64,
    reserved: u32,
    length: u64,
    row_digest: [u8; 32],
    report: Report,
}

impl Generation {
    fn read(path: &Path, id: Uuid, slot: u64) -> Result<Self, SaveError> {
        let bytes = read_bounded(path, MAX_REPORT_BYTES + STATE_OVERHEAD)?;
        if bytes.len() < STATE_OVERHEAD {
            return Err(SaveError::Damaged);
        }
        let (data, hash) = bytes.split_at(bytes.len() - 32);
        if digest(data) != hash {
            return Err(SaveError::Damaged);
        }
        let number = u64::from_le_bytes(data[..8].try_into().unwrap());
        let reserved = u32::from_le_bytes(data[8..12].try_into().unwrap());
        let length = u64::from_le_bytes(data[12..20].try_into().unwrap());
        let row_digest = data[20..STATE_HEADER].try_into().unwrap();
        let report = archive::parse_report(&data[STATE_HEADER..])?;
        if number == 0
            || number % 2 != slot
            || report.report_id != id
            || reserved < report.revision
            || reserved > i32::MAX as u32
            || length > MAX_SAMPLES_BYTES as u64
        {
            return Err(SaveError::Damaged);
        }
        Ok(Self {
            number,
            reserved,
            length,
            row_digest,
            report,
        })
    }

    fn verify(mut self, owner: &Owner) -> Result<Self, SaveError> {
        let path = owner.dir.join(SAMPLES);
        regular(&path, false)?;
        let mut bytes = Vec::new();
        File::open(path)?
            .take(self.length)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 != self.length
            || digest(&bytes) != self.row_digest
            || !bytes.is_empty() && bytes.last() != Some(&b'\n')
        {
            return Err(SaveError::Damaged);
        }
        archive::read_samples(&bytes[..], self.length, &mut self.report)?;
        check_report(&mut self.report)?;
        Ok(self)
    }
}

fn generations(owner: &Owner, item: &mut Recovery) -> Result<Vec<Generation>, SaveError> {
    item.reserved = item.reserved.max(owner.largest_reservation()?);
    let mut generations = Vec::new();
    for slot in 0..=1 {
        let path = owner.dir.join(format!("state.{slot}"));
        match Generation::read(&path, item.report_id, slot) {
            Ok(state) => {
                item.reserved = item.reserved.max(state.reserved);
                generations.push(state);
            }
            Err(SaveError::Io(e)) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => item.damaged_generation = true,
        }
    }
    generations.sort_by_key(|s| s.number);
    Ok(generations)
}

fn recover_working(owner: &Owner, item: &mut Recovery) -> Result<(), SaveError> {
    let states = generations(owner, item)?;
    if states.is_empty() {
        return Ok(());
    }
    let saved = item
        .latest
        .as_ref()
        .map(SavedRevision::read_report)
        .transpose()?;
    let baseline = item.latest.as_ref().map(|saved| saved.key);
    for state in states.into_iter().rev() {
        let number = state.number;
        let Ok(state) = state.verify(owner) else {
            item.damaged_generation = true;
            continue;
        };
        // Неизменившийся открытый осмотр после аварии тоже нужно показать
        // как прерванный. Исходные байты публичной редакции остаются в latest.
        if let Some(saved) = &saved
            && (state.report.revision < saved.revision
                || state.report.elapsed_ms < saved.elapsed_ms
                || (saved.state != State::Running && state.report.state == State::Running)
                || (state.report.state != State::Running && state.report == *saved))
        {
            break;
        }
        // Старая программа могла принять точку, не оставив места под прерывание.
        // В этом случае остаётся доступным предыдущее целое поколение.
        match restore(state.report, Uuid::new_v4(), baseline) {
            Ok(report) => {
                item.working = Some(RestoredCheckpoint {
                    generation: number,
                    report: Arc::new(report),
                });
                break;
            }
            Err(_) => item.damaged_generation = true,
        }
    }
    Ok(())
}

pub(super) fn restore(
    mut report: Report,
    id: Uuid,
    baseline: Option<Baseline>,
) -> Result<Report, SaveError> {
    // Копию каталога на другом ПК нельзя надёжно отличить от исходного носителя.
    report.report_id = id;
    report.revision = 1;
    if baseline.is_some() {
        report.baseline = baseline;
    }
    if report.state == State::Running {
        let unconfirmed = missing_worker_outcome(&report);
        report.state = State::Interrupted;
        report.stop_reason = Some(InterruptReason::Crash);
        for state in report
            .collection
            .groups
            .values_mut()
            .filter(|s| s.waiting())
        {
            *state = GroupState::Interrupted;
        }
        for check in report.checks.iter_mut().filter(|c| c.status.unfinished()) {
            check.status = CheckStatus::Interrupted;
            check.at_ms = report.elapsed_ms;
        }
        let run = &mut report.run;
        if let Some(phase) = run.phases.last_mut() {
            let at = *phase.end_ms.get_or_insert(report.elapsed_ms);
            if run.state == RunState::Running {
                run.state = RunState::Interrupted;
                run.stop_reason = Some(StopReason::Crash);
                run.stopped_at_ms = Some(at);
            }
            if unconfirmed {
                report.events.push(ReportEvent {
                    at_ms: report.elapsed_ms,
                    kind: "stop_unconfirmed".into(),
                    target: None,
                    cause: Some("crash".into()),
                    value: None,
                    code: None,
                });
            }
        }
    }
    validate(&report)?;
    Ok(report)
}

fn newer(report: &Report, mut saved: Report) -> bool {
    if report.revision < saved.revision || report.elapsed_ms < saved.elapsed_ms {
        return false;
    }
    // Один Tick без новых данных сам по себе не изменяет редакцию.
    saved.elapsed_ms = report.elapsed_ms;
    saved.captured_at = report.captured_at;
    *report != saved
}

#[derive(Default)]
struct Candidates {
    work: bool,
    files: Vec<SavedRevision>,
}

pub fn recover(dir: &Path) -> Result<Vec<Recovery>, SaveError> {
    regular(dir, true)?;
    let mut groups = BTreeMap::<Uuid, Candidates>::new();
    let mut damaged = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mwdiag"))
        {
            match SavedRevision::open(&path) {
                Ok(saved) => groups
                    .entry(saved.key.report_id)
                    .or_default()
                    .files
                    .push(saved),
                Err(_) => damaged = true,
            }
        } else if let Some(name) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_prefix(".mwdiag-"))
            && let Ok(id) = Uuid::parse_str(name)
            && id.to_string() == name
        {
            if regular(&path, true).is_ok() {
                groups.entry(id).or_default().work = true;
            } else {
                damaged = true;
            }
        }
    }
    let mut recovered = Vec::new();
    for (id, group) in groups {
        let owner = match group.work.then(|| Owner::inspect(dir, id)).transpose() {
            Ok(owner) => owner,
            // Сбой мог произойти между созданием каталога и файла блокировки.
            Err(SaveError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                damaged = true;
                None
            }
            Err(e) => return Err(e),
        };
        let mut item = Recovery::new(id);
        let mut digests = HashMap::new();
        for saved in group.files {
            let n = saved.key.revision;
            if digests
                .insert(n, saved.sha256)
                .is_some_and(|hash| hash != saved.sha256)
            {
                return Err(SaveError::Conflict);
            }
            if let Some(owner) = &owner
                && !owner
                    .reservation(n)
                    .is_ok_and(|reservation| reservation.is_none_or(|r| r.sha256 == saved.sha256))
            {
                damaged = true;
                continue;
            }
            if item.latest.as_ref().is_none_or(|old| old.key.revision < n) {
                item.latest = Some(saved);
                item.reserved = n;
            }
        }
        if let Some(owner) = owner {
            recover_working(&owner, &mut item)?;
        }
        damaged |= item.damaged_generation;
        if item.latest.is_some() || item.working.is_some() {
            recovered.push(item);
        }
    }
    if recovered.is_empty() && damaged {
        return Err(SaveError::Damaged);
    }
    Ok(recovered)
}

/// Вызывать по отдельному подтверждению мастера. Не трогаем экспорт, записи
/// очереди, чужие имена или сведения о занятых номерах редакций.
pub fn cleanup_working_copy(
    dir: &Path,
    id: Uuid,
    confirmed: &SavedRevision,
) -> Result<(), SaveError> {
    let saved = confirmed.read_report()?;
    regular(dir, true)?;
    let owner = Owner::inspect(dir, id)?;
    let mut item = Recovery::new(id);
    let states = generations(&owner, &mut item)?;
    if item.damaged_generation {
        return Err(SaveError::Damaged);
    }
    // Для восстановления достаточно одной верной точки. Удалять можно только
    // те файлы, принадлежность которых проверена до начала очистки.
    let mut paths = Vec::new();
    let mut latest = None;
    for state in states {
        let generation = state.verify(&owner)?;
        paths.push(owner.dir.join(format!("state.{}", generation.number % 2)));
        latest = Some(generation);
    }
    let generation = latest.ok_or(SaveError::Damaged)?;
    let samples = owner.dir.join(SAMPLES);
    if fs::metadata(&samples)?.len() != generation.length {
        return Err(SaveError::Damaged);
    }
    paths.push(samples);
    if saved.report_id == id {
        if saved.revision < generation.report.revision
            || saved.elapsed_ms < generation.report.elapsed_ms
            || saved.started_at != generation.report.started_at
            || !saved.samples.starts_with(&generation.report.samples)
            || (saved.revision == generation.report.revision && newer(&generation.report, saved))
        {
            return Err(SaveError::Conflict);
        }
    } else if restore(generation.report, saved.report_id, saved.baseline)? != saved {
        return Err(SaveError::Conflict);
    }
    for path in paths {
        fs::remove_file(path)?;
    }
    Ok(())
}
