//! Единственный фоновый владелец Store. Очередь команд и счётчик ожидающих
//! результатов у окна ограничены. Запись завершается до освобождения блокировки.
use super::{Effect, Opened, QueueJob, UiEvent, ViewState, send::Dispatch};
use crate::{
    Baseline, Report, State, Uuid,
    report::{
        self, CheckpointDelta, CheckpointSchedule, CheckpointStatus, CheckpointTrigger, SaveError,
        SavedRevision, Store,
    },
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

// Сеанс выпускает по одному снимку при сборе сведений, остановке и завершении.
// Даже когда очередь заполнена ручными запросами, оставляем место этим трём
// снимкам и соответствующим рабочим копиям.
const MANUAL_LIMIT: usize = 8;
const WITH_MILESTONES: usize = MANUAL_LIMIT + 3 * 2;

pub enum SaveSource {
    Snapshot(Arc<Report>),
    Original(SavedRevision),
}

pub enum FileOp {
    Read(PathBuf),
    Recover(PathBuf),
    Save(PathBuf, SaveSource),
    Checkpoint(PathBuf, Box<CheckpointDelta>),
    Cleanup(PathBuf, Uuid, SavedRevision),
    Queue(Box<QueueJob>),
    Release,
}

#[derive(Default)]
pub struct Files {
    store: Option<(PathBuf, Store)>,
}

impl Files {
    fn store(&mut self, dir: PathBuf) -> Result<&Store, SaveError> {
        if self.store.as_ref().is_none_or(|(path, _)| path != &dir) {
            if !dir.try_exists()? {
                std::fs::create_dir(&dir)?;
            }
            let store = Store::new(&dir)?;
            self.finish()?;
            self.store = Some((dir, store));
        }
        Ok(&self.store.as_ref().unwrap().1)
    }

    pub fn finish(&mut self) -> Result<(), SaveError> {
        if let Some((_, store)) = self.store.take() {
            store.finish()?;
        }
        Ok(())
    }

    fn save(&mut self, dir: PathBuf, source: SaveSource) -> Result<SavedRevision, SaveError> {
        let store = self.store(dir)?;
        match source {
            SaveSource::Snapshot(r) => store.submit(r)?,
            SaveSource::Original(file) => store.submit_copy(file)?,
        }
        .recv()
        .map_err(|_| SaveError::Closed)?
    }

    fn checkpoint(
        &mut self,
        dir: PathBuf,
        point: CheckpointDelta,
    ) -> Result<CheckpointStatus, SaveError> {
        self.store(dir)?
            .submit_checkpoint(point)?
            .recv()
            .map_err(|_| SaveError::Closed)?
    }

    /// Вызывать только в выделенном потоке ввода-вывода.
    pub fn execute(&mut self, job: FileOp) -> UiEvent {
        match job {
            FileOp::Queue(job) => job.execute(),
            FileOp::Read(path) => UiEvent::Opened(
                std::path::absolute(path)
                    .map_err(SaveError::from)
                    .and_then(|path| SavedRevision::open_report(&path))
                    .map(|(file, report)| Opened {
                        file: Some(file),
                        report: Arc::new(report),
                    })
                    .map_err(|e| e.to_string()),
            ),
            FileOp::Recover(dir) => {
                let result = self.finish().and_then(|_| report::recover(&dir));
                UiEvent::Recovered(dir, result)
            }
            FileOp::Save(dir, source) => UiEvent::Saved(self.save(dir, source)),
            FileOp::Checkpoint(dir, point) => UiEvent::Checkpoint(self.checkpoint(dir, *point)),
            FileOp::Cleanup(dir, id, saved) => UiEvent::Cleaned(
                self.finish()
                    .and_then(|_| report::cleanup_working_copy(&dir, id, &saved)),
            ),
            FileOp::Release => UiEvent::Released(self.finish()),
        }
    }
}

// Экспорт неизменённой редакции может только прочитать готовый файл.
// Запись подтверждает следующая фактически сохранённая рабочая точка.
#[derive(Default, Eq, PartialEq)]
enum WriteProof {
    #[default]
    Missing,
    ExportFound,
    Stored,
}

#[derive(Default)]
pub(super) struct SaveState {
    pub folder: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub saved: Option<SavedRevision>,
    proof: WriteProof,
    before_failure: usize,
    pub saved_at: Option<chrono::DateTime<chrono::Utc>>,
    pub pending: usize,
    pub exports: std::collections::VecDeque<(Baseline, Dispatch)>,
    pub point_ms: Option<u64>,
    pub cleaned: bool,
    submitted: usize,
    confirmed: usize,
    schedule: CheckpointSchedule,
}

impl SaveState {
    pub(super) fn select(&mut self, folder: &Path) {
        if self.folder.as_deref() != Some(folder) {
            self.proof = WriteProof::Missing;
            self.before_failure = 0;
            self.submitted = 0;
            self.confirmed = 0;
            self.point_ms = None;
            self.schedule = CheckpointSchedule::default();
            self.folder = Some(folder.into());
            if !self.folders.iter().any(|f| f == folder) {
                self.folders.push(folder.into());
            }
        }
    }

    pub(super) fn verified_export(&self) -> bool {
        self.proof == WriteProof::Stored
    }

    pub(super) fn complete_request(&mut self) -> bool {
        self.pending -= 1;
        // Единственная очередь Files сохраняет порядок ответов. Папку
        // и осмотр можно сменить только после её опустошения. Работы,
        // поставленные до ошибки, не подтверждают её устранение.
        if self.before_failure == 0 {
            true
        } else {
            self.before_failure -= 1;
            false
        }
    }

    pub(super) fn confirm_export(
        &mut self,
        result: Result<SavedRevision, SaveError>,
        expected: Option<Baseline>,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), String> {
        let fresh = self.complete_request();
        let saved = result.map_err(|e| e.to_string())?;
        if self.folder.is_none()
            || saved.path.parent() != self.folder.as_deref()
            || expected != Some(saved.key)
        {
            return Err("Полученная копия относится к другой папке или осмотру.".into());
        }
        if fresh && self.proof == WriteProof::Missing {
            self.proof = WriteProof::ExportFound;
        }
        if self.saved.as_ref() != Some(&saved) {
            self.saved_at = Some(at);
            self.saved = Some(saved);
        }
        Ok(())
    }

    pub(super) fn confirmed(
        &mut self,
        result: Result<CheckpointStatus, SaveError>,
    ) -> Result<(), SaveError> {
        let fresh = self.complete_request();
        match result {
            Ok(CheckpointStatus::Stored { rows, elapsed_ms }) => {
                if fresh && self.proof == WriteProof::ExportFound {
                    self.proof = WriteProof::Stored;
                }
                self.confirmed = rows;
                self.submitted = self.submitted.max(rows);
                self.point_ms = Some(elapsed_ms);
                self.cleaned = false;
            }
            Ok(CheckpointStatus::Coalesced) => (),
            Err(e) => {
                self.submitted = self.confirmed;
                return Err(e);
            }
        }
        Ok(())
    }
}

impl ViewState {
    pub(super) fn write_failed(&mut self) {
        self.files.proof = WriteProof::Missing;
        self.files.before_failure = self.files.pending;
        // Отзываем и видимое подтверждение, и уже начатую проверку.
        // Повторная ошибка требует нового решения даже после отказа.
        if self.charts.review.is_some() {
            self.refuse_load(crate::load::Refusal::ReportWrite);
        }
    }

    pub(super) fn checkpoint(&mut self, trigger: CheckpointTrigger, effects: &mut Vec<Effect>) {
        let (Some(folder), Some(live)) = (&self.files.folder, &self.live) else {
            return;
        };
        if !self.files.schedule.due(live.elapsed_ms(), trigger) {
            return;
        }
        let limit = if trigger == CheckpointTrigger::PhaseChanged {
            WITH_MILESTONES
        } else {
            MANUAL_LIMIT
        };
        if self.files.pending >= limit {
            self.files
                .schedule
                .due(live.elapsed_ms(), CheckpointTrigger::Change);
            self.write_failed();
            self.error = Some(SaveError::QueueFull.to_string());
            return;
        }
        match live.checkpoint(self.files.submitted) {
            Ok(delta) => {
                self.files.submitted = live.view().samples.len();
                self.files.pending += 1;
                effects.push(Effect::File(FileOp::Checkpoint(
                    folder.clone(),
                    Box::new(delta),
                )));
            }
            Err(e) => {
                self.write_failed();
                self.error = Some(e.to_string());
            }
        }
    }

    fn export(
        &mut self,
        source: SaveSource,
        dispatch: Dispatch,
        limit: usize,
        effects: &mut Vec<Effect>,
    ) {
        let Some(folder) = self.files.folder.as_ref() else {
            return;
        };
        let key = match &source {
            SaveSource::Snapshot(r) => Baseline {
                report_id: r.report_id,
                revision: r.revision,
            },
            SaveSource::Original(file) => file.key,
        };
        if let Dispatch::To(target, _) = &dispatch
            && (self
                .files
                .exports
                .iter()
                .any(|(k, request)| *k == key && request.same_recipient(target))
                || self.delivery.preparing(key, target))
        {
            return;
        }
        if self.files.pending >= limit {
            self.write_failed();
            self.error = Some(SaveError::QueueFull.to_string());
            return;
        }
        self.files.pending += 1;
        self.files.exports.push_back((key, dispatch));
        effects.push(Effect::File(FileOp::Save(folder.clone(), source)));
    }

    pub(super) fn milestones(&mut self, effects: &mut Vec<Effect>) {
        while let Some((_kind, snapshot, request)) = self
            .live
            .as_mut()
            .and_then(crate::Session::take_milestone_with_request)
        {
            if self.files.folder.is_some() {
                let dispatch = self.delivery.at_event(&snapshot, request);
                self.export(
                    SaveSource::Snapshot(snapshot),
                    dispatch,
                    WITH_MILESTONES,
                    effects,
                );
                self.checkpoint(CheckpointTrigger::PhaseChanged, effects);
            }
        }
    }

    pub(super) fn save(&mut self, effects: &mut Vec<Effect>) {
        self.save_for(Dispatch::Save, effects);
    }

    pub(super) fn save_for(&mut self, dispatch: Dispatch, effects: &mut Vec<Effect>) {
        let source = if let Some(live) = &mut self.live {
            SaveSource::Snapshot(live.snapshot(self.now))
        } else if let Some(opened) = &self.opened {
            match &opened.file {
                Some(file) => SaveSource::Original(file.clone()),
                None => SaveSource::Snapshot(opened.report.clone()),
            }
        } else {
            return;
        };
        self.export(source, dispatch, MANUAL_LIMIT, effects);
        if self
            .live
            .as_ref()
            .is_some_and(|s| s.view().state == State::Running && !self.files.verified_export())
        {
            self.checkpoint(CheckpointTrigger::CheckFinished, effects);
        }
    }
}
