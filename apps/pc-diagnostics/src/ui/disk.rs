//! Пробу запускает только отдельное подтверждение после выбора. Опрос
//! списка, смена папки и смена прав аннулируют прежнюю кнопку запуска.
use super::{scene::*, *};
use crate::{
    CheckDetails, CheckReason, CheckStatus, FoundDevice, Group, RunMode, RunState, Scalar, Uuid,
    checks::disk::{DiskCode, DiskError, DiskResult, DiskTarget, choose_disk},
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskAction {
    Refresh,
    Select(Uuid),
    Read(Uuid),
    Unavailable,
}

pub struct DiskList {
    targets: Vec<DiskTarget>,
    devices: Vec<(u32, FoundDevice)>,
    reports: Option<Vec<u32>>,
}

impl DiskList {
    pub fn new(
        targets: Vec<DiskTarget>,
        devices: Vec<(u32, FoundDevice)>,
        reports: Option<Vec<u32>>,
    ) -> Self {
        Self {
            targets,
            devices,
            reports,
        }
    }

    fn device(&self, view: &ViewState, id: Uuid) -> Result<&FoundDevice, DiskError> {
        let disk = choose_disk(
            &self.targets,
            id,
            self.reports.as_deref(),
            view.stress_busy(),
        )?;
        let mut candidates = self.devices.iter().filter(|(index, device)| {
            *index == disk.number
                || device
                    .witness
                    .as_ref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&disk.serial))
        });
        let (index, found) = candidates.next().ok_or(DiskError::Changed)?;
        if *index != disk.number
            || candidates.next().is_some()
            || found.device.kind != "disk"
            || found.witness.as_deref() != Some(&disk.serial)
            || found.device.present != Some(true)
            || found.device.problem_code.unwrap_or_default() != 0
        {
            return Err(DiskError::Changed);
        }
        let live = view.session().ok_or(DiskError::Changed)?;
        if let Some(id) = live.device_id(&found.key) {
            let report = live.view();
            if !report.devices.iter().any(|d| {
                d.id == *id
                    && d.kind == "disk"
                    && d.present == Some(true)
                    && d.problem_code.unwrap_or_default() == 0
            }) {
                return Err(DiskError::Changed);
            }
            const HEALTHY: &str = "Исправен по данным Windows";
            for field in report.inventory.iter().filter(|e| e.scope == id.as_str()) {
                match (field.key.as_str(), field.value.as_ref()) {
                    ("serial", Some(Scalar::Text(s))) if *s != disk.serial => {
                        return Err(DiskError::Changed);
                    }
                    ("critical_flags" | "media_errors", Some(Scalar::Unsigned(n))) if *n != 0 => {
                        return Err(DiskError::Health);
                    }
                    ("wear_percent", Some(Scalar::Unsigned(n))) if *n >= 100 => {
                        return Err(DiskError::Health);
                    }
                    ("health", Some(Scalar::Text(s))) if s != HEALTHY => {
                        return Err(DiskError::Health);
                    }
                    _ => (),
                }
            }
        }
        Ok(found)
    }
}

pub struct DiskJob {
    pub token: Uuid,
    pub id: Uuid,
    pub targets: Vec<DiskTarget>,
    pub folders: Vec<PathBuf>,
    pub cancel: Arc<AtomicBool>,
}

struct Reading {
    token: Uuid,
    id: Uuid,
    index: usize,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct DiskState {
    listing: Option<Uuid>,
    list: Option<DiskList>,
    selected: Option<Uuid>,
    running: Option<Reading>,
    pub unconfirmed: Option<Uuid>,
}
impl DiskState {
    pub fn cancel(&self) {
        if let Some(job) = &self.running {
            job.cancel.store(true, Ordering::Release);
        }
    }

    pub fn reading(&self) -> bool {
        self.running.is_some()
    }

    pub fn invalidate(&mut self) {
        self.listing = None;
        self.list = None;
        self.selected = None;
    }
}

impl ViewState {
    pub(super) fn stress_busy(&self) -> bool {
        self.running()
            && self
                .report()
                .is_some_and(|r| r.run.mode == RunMode::Stress && r.run.state == RunState::Running)
            || self
                .charts
                .signals
                .as_ref()
                .and_then(|s| s.worker_progress())
                .is_some_and(|p| p.phase != crate::load::WorkerPhase::Stopped)
    }

    pub(super) fn disk_busy(&self) -> bool {
        self.disk.unconfirmed.is_some() || self.disk.reading()
    }

    pub(super) fn sync_disk(&mut self) {
        if self.page != Page::Test(CheckId::StorageRead) || self.active_check.is_none() {
            self.disk.cancel();
            self.disk.invalidate();
        }
    }

    pub(super) fn disk_list(
        &mut self,
        token: Uuid,
        reply: Result<DiskList, DiskError>,
    ) -> Result<(), String> {
        if self.disk.listing != Some(token) {
            return Ok(());
        }
        self.disk.listing = None;
        match reply {
            Ok(rows) => self.disk.list = Some(rows),
            Err(e) => {
                if e == DiskError::Disconnected {
                    self.access = Access::Unavailable;
                }
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    pub(super) fn disk_action(
        &mut self,
        action: DiskAction,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        let Some(index) = self.active_check else {
            return Ok(());
        };
        if self.page != Page::Test(CheckId::StorageRead)
            || self.disk_busy()
            || self.stress_busy()
            || !self.running()
            || self.panel.is_some()
        {
            return Ok(());
        }
        if action == DiskAction::Unavailable {
            let denied = self.access == Access::Declined;
            let (status, reason) = if denied {
                (CheckStatus::Denied, CheckReason::Denied)
            } else {
                (CheckStatus::Unavailable, CheckReason::Unsupported)
            };
            self.set_outcome(
                index,
                status,
                CheckDetails {
                    reason: Some(reason),
                    ..Default::default()
                },
            )?;
            self.check_finished(index, effects);
            return Ok(());
        }
        if self.access != Access::Ready || self.disk.listing.is_some() {
            return Ok(());
        }
        match action {
            DiskAction::Refresh => {
                self.disk.invalidate();
                self.page_number = 0;
                let token = Uuid::new_v4();
                self.disk.listing = Some(token);
                effects.push(Effect::ListDisks(token, self.files.folders.clone()));
            }
            DiskAction::Select(id) | DiskAction::Read(id) => {
                let Some(list) = &self.disk.list else {
                    return Ok(());
                };
                if matches!(action, DiskAction::Read(_)) && self.disk.selected != Some(id) {
                    return Ok(());
                }
                let device = list.device(self, id).map_err(|e| e.to_string())?;
                if matches!(action, DiskAction::Select(_)) {
                    self.disk.selected = Some(id);
                    return Ok(());
                }
                let session = self.live.as_mut().unwrap();
                let target = session
                    .register_instance(device.clone())
                    .map_err(|e| e.to_string())?;
                session
                    .bind_check(index, target)
                    .map_err(|e| e.to_string())?;
                session.selected_source(Group::Storage);
                let token = Uuid::new_v4();
                let cancel = Arc::new(AtomicBool::new(false));
                self.disk.running = Some(Reading {
                    token,
                    id,
                    index,
                    cancel: cancel.clone(),
                });
                effects.push(Effect::ReadDisk(Box::new(DiskJob {
                    token,
                    id,
                    cancel,
                    targets: list.targets.clone(),
                    folders: self.files.folders.clone(),
                })));
            }
            DiskAction::Unavailable => unreachable!(),
        }
        Ok(())
    }

    pub(super) fn disk_closed(&mut self, token: Uuid) {
        if self.disk.unconfirmed != Some(token) {
            return;
        }
        self.disk.unconfirmed = None;
        if self.error.as_deref() == Some(&DiskError::Unconfirmed.to_string()) {
            self.error = None;
        }
        self.notice = Some("Чтение остановлено. Повторите запрос доступа к сборщику.".into());
    }

    pub(super) fn disk_finished(
        &mut self,
        token: Uuid,
        reply: Result<DiskResult, DiskError>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        let Some(job) = self.disk.running.as_ref().filter(|j| j.token == token) else {
            return Ok(());
        };
        let index = job.index;
        let mut details = self.report().unwrap().checks[index].details.clone();
        let (status, reason) = match reply {
            Ok(r) => {
                if r.id != job.id {
                    return Ok(());
                }
                details.tested_bytes = Some(r.bytes);
                details.duration_ms = Some(r.duration_ms);
                details.errors = Some(u64::from(r.code == DiskCode::Error));
                match r.code {
                    DiskCode::Running => {
                        return self.set_outcome(index, CheckStatus::Running, details);
                    }
                    DiskCode::Complete => (CheckStatus::Observed, None),
                    DiskCode::Changed => (CheckStatus::Interrupted, Some(CheckReason::DeviceLost)),
                    DiskCode::Cancelled => (CheckStatus::Interrupted, None),
                    DiskCode::Denied => (CheckStatus::Denied, Some(CheckReason::Denied)),
                    DiskCode::Error => (CheckStatus::Error, Some(CheckReason::Error)),
                    DiskCode::Timeout => (CheckStatus::Unavailable, Some(CheckReason::Timeout)),
                }
            }
            Err(error) => {
                self.disk.unconfirmed = (error == DiskError::Unconfirmed).then_some(token);
                if matches!(error, DiskError::Disconnected | DiskError::Unconfirmed) {
                    self.access = Access::Unavailable;
                }
                self.error = Some(error.to_string());
                match error {
                    DiskError::Changed => (CheckStatus::Interrupted, Some(CheckReason::DeviceLost)),
                    DiskError::Medium | DiskError::Health => {
                        (CheckStatus::Unavailable, Some(CheckReason::Unsupported))
                    }
                    DiskError::InUse | DiskError::Busy => (CheckStatus::Busy, None),
                    _ => (CheckStatus::Error, Some(CheckReason::Error)),
                }
            }
        };
        self.disk.running = None;
        if self.active_check == Some(index) && self.running() {
            details.reason = reason;
            self.set_outcome(index, status, details)?;
            self.check_finished(index, effects);
        }
        Ok(())
    }
}

pub(super) fn draw(s: &mut Scene, v: &ViewState) {
    let b = s.body;
    let foot = b.row(b.h - 40, 38);
    let at = |i| foot.column(i, 4, 8);
    let area = b.row(78, b.h - 126);
    let label =
        |s: &mut Scene, rect, text, color| s.label(rect, text, 15, color, false, Align::Left);
    label(
        s,
        b.row(43, 29),
        "Только чтение первых 16 МиБ · до 5 с · результат относится лишь к этой области".into(),
        SOFT,
    );
    s.button(at(0), "Замечание мастера", Action::CheckNote, Style::Normal);
    if let Some(job) = &v.disk.running {
        let c = &v.report().unwrap().checks[job.index];
        let stopped = job.cancel.load(Ordering::Acquire);
        let text = if stopped {
            "Ждём подтверждения остановки"
        } else {
            "Проверяем цель и читаем диск"
        };
        let caption = v
            .disk
            .list
            .as_ref()
            .and_then(|list| list.targets.iter().find(|row| row.id == job.id))
            .map_or_else(
                || text.into(),
                |d| format!("№{} · {} · {text}", d.number, d.serial),
            );
        label(
            s,
            area.row(0, 39),
            caption,
            if stopped { AMBER } else { AQUA },
        );
        if let Some(bytes) = c.details.tested_bytes {
            label(
                s,
                area.row(40, 34),
                format!(
                    "Прочитано {bytes} байт · {} мс",
                    c.details.duration_ms.unwrap_or_default()
                ),
                LIGHT,
            );
        }
        return;
    }
    let loading = v.disk.listing.is_some();
    let access = v.access == Access::Ready;
    s.button(
        at(1),
        "Обновить список",
        Action::Disk(DiskAction::Refresh),
        if access && !loading {
            Style::Normal
        } else {
            Style::Disabled
        },
    );
    s.button(at(2), "Пропустить", Action::Skip, Style::Normal);
    let list = v.disk.list.as_ref();
    let usable = list.is_some_and(|l| l.targets.iter().any(|d| l.device(v, d.id).is_ok()));
    if !usable && !loading {
        s.button(
            at(3),
            "Нет возможности",
            Action::Disk(DiskAction::Unavailable),
            Style::Normal,
        );
    } else if let Some(id) = v.disk.selected {
        let allowed = list.is_some_and(|l| l.device(v, id).is_ok());
        s.button(
            at(3),
            "Начать чтение",
            Action::Disk(DiskAction::Read(id)),
            if allowed {
                Style::Primary
            } else {
                Style::Disabled
            },
        );
    }
    let Some(list) = list.filter(|l| !l.targets.is_empty()) else {
        let text = if loading {
            "Проверяем состояние накопителей и расположение отчётов…"
        } else if v.access == Access::Trial {
            "В пробной сборке проверка чтения диска недоступна."
        } else if !access {
            "Нет доступа к сборщику. После подключения обновите список."
        } else if list.is_none() {
            "Обновите список для выбора накопителя."
        } else {
            "Сборщик не нашёл доступных накопителей."
        };
        label(s, area, text.into(), AMBER);
        return;
    };
    for (i, row) in charts::pages(s, v, area, list.targets.len()) {
        let d = &list.targets[i];
        let selected = v.disk.selected == Some(d.id);
        let device = list.device(v, d.id);
        let valid = device.is_ok();
        let message = match device {
            Ok(_) if selected => "Выбран",
            Ok(_) => "Выбрать",
            Err(DiskError::Medium) => "Программа или отчёты",
            Err(DiskError::Health) => "Проверьте SMART",
            Err(_) => "Цель не подтверждена",
        };
        let name = device.ok().map_or("", |f| &f.device.name);
        let caption = format!("№{}   {}   {}", d.number, d.serial, name);
        s.block(
            row,
            if selected { RAISED } else { CARD },
            if selected { TEAL } else { BORDER },
            6,
        );
        s.register(row, Action::Disk(DiskAction::Select(d.id)), valid);
        let r = row.part(10, row.w - 20);
        label(
            s,
            r.part(0, r.w - 214),
            caption,
            if valid { LIGHT } else { MUTED },
        );
        s.label(
            r.part(r.w - 210, 210),
            message,
            15,
            if valid { AQUA } else { AMBER },
            true,
            Align::Right,
        );
    }
}
