//! У рабочей копии один последовательный ряд и два сменных состояния.
//! При фиксации на носитель попадают только новые строки и заголовок без измерений.
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use super::{
    MAX_EVENTS, MAX_SAMPLE_ROWS, MAX_SAMPLES_BYTES, ReportError, SaveError, archive,
    store::{Owner, digest, read_bounded, regular, stage},
    validate,
};
use crate::{Baseline, Channel, Report, RunMode, RunState, State, Uuid};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckpointTrigger {
    Tick,
    Change,
    PhaseChanged,
    CheckFinished,
}

#[derive(Default)]
pub struct CheckpointSchedule {
    last_ms: u64,
    changed: bool,
}

impl CheckpointSchedule {
    /// При отказе записи снова передать Change и начать с подтверждённой строки.
    pub fn due(&mut self, elapsed_ms: u64, trigger: CheckpointTrigger) -> bool {
        self.changed |= trigger != CheckpointTrigger::Tick;
        let immediate = matches!(
            trigger,
            CheckpointTrigger::PhaseChanged | CheckpointTrigger::CheckFinished
        );
        if immediate || (self.changed && elapsed_ms.saturating_sub(self.last_ms) >= 10_000) {
            self.last_ms = elapsed_ms;
            self.changed = false;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckpointStatus {
    /// Строки перенесены в следующую точку. Подтверждения на носителе ещё нет.
    Coalesced,
    Stored {
        rows: usize,
        elapsed_ms: u64,
    },
}

pub struct CheckpointDelta {
    first_row: usize,
    report: Report,
}

impl CheckpointDelta {
    /// first_row — число ранее переданных строк. После сбоя можно повторно
    /// передать неподтверждённую часть с последней известной границы.
    pub fn from_report(r: &Report, first_row: usize) -> Result<Self, SaveError> {
        if r.samples.len() > MAX_SAMPLE_ROWS {
            return Err(ReportError::Limit("samples.rows").into());
        }
        let samples = r.samples.get(first_row..).ok_or(SaveError::Sequence)?;
        // Clone всего Report скопировал бы до четырёх часов старых измерений в потоке окна.
        let report = Report {
            format_version: r.format_version,
            app_version: r.app_version.clone(),
            report_id: r.report_id,
            revision: r.revision,
            baseline: r.baseline,
            stage: r.stage,
            order: r.order.clone(),
            started_at: r.started_at,
            captured_at: r.captured_at,
            elapsed_ms: r.elapsed_ms,
            state: r.state,
            stop_reason: r.stop_reason,
            collection: r.collection.clone(),
            history: r.history.clone(),
            machine: r.machine.clone(),
            inventory: r.inventory.clone(),
            devices: r.devices.clone(),
            checks: r.checks.clone(),
            run: r.run.clone(),
            channels: r.channels.clone(),
            events: r.events.clone(),
            note: r.note.clone(),
            samples: samples.to_vec(),
        };
        Ok(Self { first_row, report })
    }

    pub(crate) fn set_time(&mut self, utc: DateTime<Utc>, elapsed_ms: u64) {
        self.report.captured_at = utc;
        self.report.elapsed_ms = elapsed_ms;
    }

    pub(super) fn elapsed_ms(&self) -> u64 {
        self.report.elapsed_ms
    }

    pub(super) fn id(&self) -> Uuid {
        self.report.report_id
    }

    pub(super) fn prepend(&mut self, previous: &mut Self) -> Result<(), SaveError> {
        let start = self.first_row;
        let prev_start = previous.first_row;
        let prev_end = prev_start + previous.report.samples.len();
        if self.report.elapsed_ms < previous.report.elapsed_ms
            || self.report.revision < previous.report.revision
            || start > prev_end
            || start + self.report.samples.len() < prev_end
            || self.report.samples[prev_start.saturating_sub(start)..prev_end - start]
                != previous.report.samples[start.saturating_sub(prev_start)..]
        {
            return Err(SaveError::Sequence);
        }
        if start > prev_start {
            let rows = &mut previous.report.samples;
            rows.truncate(start - prev_start);
            rows.append(&mut self.report.samples);
            self.report.samples = std::mem::take(rows);
            self.first_row = prev_start;
        }
        Ok(())
    }
}

pub(super) const STATE_HEADER: usize = 8 + 4 + 8 + 32;
pub(super) const STATE_OVERHEAD: usize = STATE_HEADER + 32;
pub(super) const SAMPLES: &str = "samples.ndjson";

pub(super) fn missing_worker_outcome(report: &Report) -> bool {
    let run = &report.run;
    report.state == State::Running
        && run.mode == RunMode::Stress
        && matches!(
            run.state,
            RunState::Running | RunState::Stopped | RunState::Protected
        )
        && run.profile.as_ref().is_some_and(|p| !p.started.is_empty())
        && !report
            .events
            .iter()
            .any(|e| matches!(e.kind.as_str(), "workers_stopped" | "stop_unconfirmed"))
}

pub(super) fn check_report(report: &mut Report) -> Result<(), SaveError> {
    if report.events.len() >= MAX_EVENTS && missing_worker_outcome(report) {
        return Err(ReportError::Limit("events").into());
    }
    // Ноль допустим только внутри рабочей копии до первого снимка.
    let revision = report.revision;
    report.revision = revision.max(1);
    let result = validate::content(report);
    report.revision = revision;
    Ok(result?)
}

#[cfg(unix)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Fingerprint {
    device: u64,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

#[cfg(unix)]
impl From<&fs::Metadata> for Fingerprint {
    fn from(m: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: m.dev(),
            inode: m.ino(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        }
    }
}

pub struct CheckpointStore {
    #[cfg(unix)]
    fingerprint: Option<Fingerprint>,
    pub(super) owner: Owner,
    pub(super) id: Uuid,
    samples: Option<File>,
    generation: u64,
    length: u64,
    hash: Sha256,
    row_hashes: Vec<[u8; 32]>,
    channels: Vec<Channel>,
    recording_start: Option<u64>,
    last_sample: Option<u64>,
    elapsed_ms: u64,
    reserved: u32,
    uncertain: bool,
}

impl CheckpointStore {
    pub fn new(dir: &Path, id: Uuid) -> Result<Self, SaveError> {
        let owner = Owner::acquire(dir, id)?;
        for name in ["state.0", "state.1", SAMPLES] {
            match fs::symlink_metadata(owner.dir.join(name)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
                Ok(_) => return Err(SaveError::Existing),
            }
        }
        let reserved = owner.largest_reservation()?;
        Ok(Self {
            id,
            owner,
            samples: None,
            #[cfg(unix)]
            fingerprint: None,
            reserved,
            generation: 0,
            length: 0,
            hash: Sha256::new(),
            row_hashes: Vec::new(),
            channels: Vec::new(),
            recording_start: None,
            last_sample: None,
            elapsed_ms: 0,
            uncertain: false,
        })
    }

    pub fn rows(&self) -> usize {
        self.row_hashes.len()
    }

    pub fn append(&mut self, delta: CheckpointDelta) -> Result<(), SaveError> {
        if self.uncertain {
            return Err(SaveError::Uncertain);
        }
        regular(&self.owner.dir, true)?;
        let CheckpointDelta {
            first_row,
            mut report,
        } = delta;
        let start = report.run.phases.first().map(|p| p.start_ms);
        let end = report
            .run
            .phases
            .last()
            .and_then(|p| p.end_ms)
            .unwrap_or(report.elapsed_ms);
        if report.report_id != self.id
            || report.revision < self.reserved
            || report.elapsed_ms < self.elapsed_ms
            || first_row > self.rows()
            || first_row + report.samples.len() < self.rows()
            || self.last_sample.is_some_and(|last| {
                start != self.recording_start
                    || report.channels != self.channels
                    || last > end
                    || report
                        .samples
                        .get(self.rows() - first_row)
                        .is_some_and(|row| row.t_ms <= last)
            })
        {
            return Err(SaveError::Sequence);
        }
        check_report(&mut report)?;
        let mut data = Vec::new();
        archive::write_samples(&mut data, &report.samples)?;
        let mut lines = data.split_inclusive(|&byte| byte == b'\n');
        let mut offset = 0;
        for expected in &self.row_hashes[first_row..] {
            let line = lines.next().ok_or(SaveError::Sequence)?;
            if digest(line) != *expected {
                return Err(SaveError::Sequence);
            }
            offset += line.len();
        }
        let tail = &data[offset..];
        let length = self.length + tail.len() as u64;
        if length > MAX_SAMPLES_BYTES as u64 {
            return Err(ReportError::Limit(SAMPLES).into());
        }
        let mut hash = self.hash.clone();
        hash.update(tail);
        let generation = self.generation + 1;
        let reserved = self.reserved.max(report.revision);
        let mut bytes = generation.to_le_bytes().to_vec();
        bytes.extend(reserved.to_le_bytes());
        bytes.extend(length.to_le_bytes());
        bytes.extend(hash.clone().finalize());
        archive::write_report(&mut bytes, &report)?;
        bytes.extend(digest(&bytes));

        // Проверяем фактический будущий JSON, включая смену статусов всех
        // попыток и событие исполнителя. Ряд уже проверен и в JSON не входит.
        // Без местного экспорта останется исходная ссылка. Длина UUID одинакова,
        // поэтому для оценки выбираем ссылку с бо́льшим номером редакции.
        let last_sample = report.samples.last().map(|r| r.t_ms).or(self.last_sample);
        report.samples.clear();
        let baseline = match report.baseline {
            Some(original) if original.revision >= reserved => Some(original),
            _ if reserved > 0 => Some(Baseline {
                report_id: self.id,
                revision: reserved,
            }),
            _ => None,
        };
        let restored = super::recovery::restore(report, Uuid::new_v4(), baseline)?;
        if reserved > self.reserved {
            self.owner.hold(reserved)?;
        }
        let path = self.owner.dir.join(SAMPLES);
        if self.samples.is_none() {
            let mut options = File::options();
            options.create_new(true).read(true).write(true);
            // Windows защищает уже подтверждённую часть от чужой записи
            // и замены, пока жив владелец рабочего файла.
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
            }
            self.samples = Some(options.open(&path)?);
        }
        let file = self.samples.as_mut().unwrap();
        regular(&path, false)?;
        let metadata = file.metadata()?;
        let size = metadata.len();
        let actual = fs::metadata(&path)?;
        if size < self.length || actual.len() != size {
            return Err(SaveError::Damaged);
        }
        #[cfg(unix)]
        {
            let mark = Fingerprint::from(&metadata);
            if mark != Fingerprint::from(&actual) {
                return Err(SaveError::Damaged);
            }
            if self.length > 0 && self.fingerprint != Some(mark) {
                // Проверяем длинный префикс только после постороннего
                // изменения или неудачной попытки дописать хвост.
                file.rewind()?;
                let mut verify = Sha256::new();
                let mut prefix = (&mut *file).take(self.length);
                let mut buffer = [0; 16 * 1024];
                loop {
                    let n = prefix.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    verify.update(&buffer[..n]);
                }
                if verify.finalize() != self.hash.clone().finalize() {
                    return Err(SaveError::Damaged);
                }
            }
        }
        // После отказа при предыдущей записи обрезаем только неподтверждённый хвост.
        if size > self.length {
            file.set_len(self.length)?;
        }
        file.seek(SeekFrom::Start(self.length))?;
        file.write_all(tail)?;
        file.sync_all()?;
        // После переподключения носителя старый дескриптор ещё может быть
        // действителен. Проверяем путь, который будет читать восстановление.
        let mut reader = File::open(&path)?;
        if reader.metadata()?.len() != length {
            return Err(SaveError::Damaged);
        }
        reader.seek(SeekFrom::Start(self.length))?;
        let mut check = vec![0; tail.len()];
        reader.read_exact(&mut check)?;
        if check != tail {
            return Err(SaveError::Damaged);
        }

        #[cfg(unix)]
        {
            let mark = Fingerprint::from(&reader.metadata()?);
            if mark != Fingerprint::from(&file.metadata()?)
                || mark != Fingerprint::from(&fs::metadata(&path)?)
            {
                return Err(SaveError::Damaged);
            }
            self.fingerprint = Some(mark);
        }
        let slot = self.owner.dir.join(format!("state.{}", generation % 2));
        let temp = stage(&self.owner.dir, &bytes)?;
        self.uncertain = true;
        if generation <= 2 {
            temp.persist_noclobber(&slot)
        } else {
            temp.persist(&slot)
        }
        .map_err(|_| SaveError::Uncertain)?;
        if read_bounded(&slot, bytes.len()).map_err(|_| SaveError::Uncertain)? != bytes {
            return Err(SaveError::Uncertain);
        }
        self.uncertain = false;
        self.row_hashes.extend(lines.map(digest));
        self.hash = hash;
        self.generation = generation;
        self.length = length;
        self.reserved = reserved;
        self.elapsed_ms = restored.elapsed_ms;
        self.channels = restored.channels;
        self.recording_start = start;
        self.last_sample = last_sample;
        Ok(())
    }
}
