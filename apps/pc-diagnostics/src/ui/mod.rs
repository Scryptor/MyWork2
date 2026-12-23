//! Состояние окна и маршруты без обращения к Windows, диску или сети.
//! Сеанс принадлежит потоку окна. Исполнители получают только данные своих команд.
mod actions;
mod charts;
mod checks;
mod compare;
mod disk;
mod display;
mod files;
mod keyboard;
mod ports;
mod scene;
mod send;
mod start;
mod summary;
#[cfg(windows)]
mod window;

use std::{ffi::OsString, path::PathBuf, sync::Arc};

use crate::{
    CheckId, Report, Session, Stage, State, Timestamp,
    report::{Recovery, SavedRevision},
};

pub use actions::{Action, Effect, Picker, UiEvent, reduce};
pub use charts::{ChartAction, ChartFrame, CheckedLoad, LoadPlan, SensorGroup};
pub use checks::Control;
pub use compare::{CompareJob, CompareTab, ComparisonView};
pub use disk::{DiskAction, DiskJob, DiskList};
pub use display::Fill;
pub use files::{FileOp, Files, SaveSource};
pub use keyboard::KeyboardAction;
pub use ports::{ManualAction, PointerButton, PointerEvent};
pub use scene::{Button, Rect, Scene, compose};
pub use send::{NetworkAction, NetworkJob, QueueJob, SendAction};
pub use summary::presentation;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LaunchMode {
    Inspect,
    View(Option<PathBuf>),
}

impl LaunchMode {
    pub fn parse(args: impl IntoIterator<Item = impl Into<OsString>>) -> Result<Self, AppError> {
        let mut args = args.into_iter().map(Into::into);
        match (args.next(), args.next(), args.next()) {
            (None, None, None) => Ok(Self::Inspect),
            (Some(flag), path, None)
                if flag == "--view" && !path.as_ref().is_some_and(|p| p.is_empty()) =>
            {
                Ok(Self::View(path.map(PathBuf::from)))
            }
            _ => Err(AppError::Arguments),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(
        "Для осмотра запустите программу без параметров. Для просмотра укажите --view и при необходимости путь к отчёту."
    )]
    Arguments,
    #[error("Для работы с окном требуется Windows 10 или Windows 11 x64.")]
    Unsupported,
    #[error(
        "Запустите программу обычным способом из Проводника. Повышенные права нужны только сборщику."
    )]
    Elevated,
    #[error("Не удалось открыть окно диагностики.")]
    Window,
    #[error("Не удалось запустить фоновую запись отчётов.")]
    Worker,
}

pub fn launch(mode: LaunchMode) -> Result<(), AppError> {
    #[cfg(windows)]
    return window::launch(mode);
    #[cfg(not(windows))]
    {
        let _ = mode;
        Err(AppError::Unsupported)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    NotRequested,
    Requesting,
    Ready,
    Trial,
    Declined,
    Untrusted,
    Unavailable,
}

impl Access {
    fn limited(self) -> bool {
        self == Self::Trial || self.can_retry()
    }

    fn can_retry(self) -> bool {
        matches!(self, Self::Declined | Self::Unavailable | Self::Untrusted)
    }

    fn reason(self) -> &'static str {
        match self {
            Self::NotRequested => "Только просмотр",
            Self::Requesting => "Проверяем сборщик…",
            Self::Ready => "Сборщик подключён",
            Self::Trial => "Пробная сборка · Без прав администратора",
            Self::Declined => "Запрос прав отменён",
            Self::Untrusted => "Издатель или состав сборщика не подтверждён",
            Self::Unavailable => "Сборщик недоступен",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Comparison,
    Charts,
    Start,
    All,
    Test(CheckId),
    Result(usize),
    Summary(Tab),
    Detail(Detail),
    Recovery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tab {
    Overview,
    Devices,
    System,
    Groups,
    Checks,
    History,
    File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Detail {
    Device(usize),
    Check(usize),
    Info(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    Compare,
    RepeatProfile,
    Location,
    Verdict,
    Peer,
    Settings,
    Note,
    CheckNote,
    Open,
    Folder,
    Recover,
    Send,
    SendOrder,
    SendFolder,
    Workshops,
    Address,
    SendPreview,
    VerifyWorkshop,
    Contents,
    Queue,
    Close,
    EndRun,
    Finished,
    Cleanup,
}

impl Panel {
    pub fn editable(self) -> bool {
        matches!(
            self,
            Self::Settings
                | Self::SendOrder
                | Self::SendFolder
                | Self::Address
                | Self::Location
                | Self::Peer
                | Self::Note
                | Self::CheckNote
                | Self::Compare
                | Self::Open
                | Self::Folder
                | Self::Recover
        )
    }
}

pub struct Opened {
    pub report: Arc<Report>,
    pub file: Option<SavedRevision>,
}

pub struct ViewState {
    mode: LaunchMode,
    started: bool,
    now: Timestamp,
    pub page: Page,
    pub panel: Option<Panel>,
    pub access: Access,
    pub input: String,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub page_number: usize,
    previous: (Page, usize),
    property: Option<(String, String)>,
    live: Option<Session>,
    opened: Option<Opened>,
    comparison: compare::Workspace,
    recovery: Vec<Recovery>,
    recovery_folder: Option<PathBuf>,
    recovered_id: Option<crate::Uuid>,
    files: files::SaveState,
    delivery: send::SendState,
    disk: disk::DiskState,
    reading: bool,
    picker: Option<Picker>,
    suggestion: Option<PathBuf>,
    stage: Stage,
    barcode: bool,
    active_check: Option<usize>,
    keys: crate::checks::keyboard::KeyMap,
    follow_key: bool,
    signal_until: u64,
    active: bool,
    manual: ports::ManualState,
    charts: charts::ChartState,
    audio_pair: Option<(usize, usize)>,
    endpoint_routes: checks::Routes,
    instrument: checks::Instrument,
    close_after_save: bool,
    pub notifications_missing: bool,
}

impl ViewState {
    pub fn new(mode: LaunchMode, now: Timestamp) -> Self {
        Self {
            mode,
            started: false,
            now,
            page: Page::Start,
            panel: None,
            access: Access::NotRequested,
            input: String::new(),
            error: None,
            notice: None,
            page_number: 0,
            previous: (Page::Start, 0),
            property: None,
            live: None,
            opened: None,
            comparison: Default::default(),
            recovery: vec![],
            recovery_folder: None,
            recovered_id: None,
            files: Default::default(),
            delivery: Default::default(),
            disk: Default::default(),
            reading: false,
            picker: None,
            suggestion: None,
            stage: Stage::Before,
            barcode: false,
            active_check: None,
            keys: Default::default(),
            follow_key: false,
            signal_until: 0,
            active: true,
            manual: Default::default(),
            charts: Default::default(),
            audio_pair: None,
            endpoint_routes: Default::default(),
            instrument: Default::default(),
            close_after_save: false,
            notifications_missing: false,
        }
    }

    /// После изменения размера следующий переход относится к фактической странице.
    pub fn reflow(&mut self, width: i32, height: i32) -> Scene {
        let scene = compose(self, width, height);
        self.page_number = scene.page_number;
        scene
    }

    pub fn report(&self) -> Option<&Report> {
        self.live
            .as_ref()
            .map(Session::view)
            .or_else(|| self.opened.as_ref().map(|o| &*o.report))
    }

    pub fn session(&self) -> Option<&Session> {
        self.live.as_ref()
    }
    pub fn session_mut(&mut self) -> Option<&mut Session> {
        self.live.as_mut()
    }

    pub fn test_owns_keys(&self) -> bool {
        self.active
            && self.page == Page::Test(CheckId::KeyboardKeys)
            && self.panel.is_none()
            && self.active_check.is_some()
    }

    pub fn saved(&self) -> Option<&SavedRevision> {
        self.files.saved.as_ref()
    }
    pub fn saving(&self) -> bool {
        self.files.pending != 0
    }

    fn running(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|s| s.view().state == State::Running)
    }

    fn current_saved(&self) -> bool {
        self.saved().is_some_and(|saved| {
            self.live.as_ref().is_none_or(|s| !s.has_changes())
                && self.report().is_some_and(|r| {
                    r.report_id == saved.key.report_id && r.revision == saved.key.revision
                })
        })
    }

    fn go(&mut self, page: Page) {
        // Номер строки относится к текущему списку. При новом ответе опроса
        // устройство и его свойство могут оказаться совсем на другой строке.
        self.property = match page {
            Page::Detail(Detail::Info(i)) => self
                .report()
                .and_then(|r| r.inventory.get(i))
                .map(|e| (e.scope.clone(), e.key.clone())),
            _ => None,
        };
        self.page = page;
        self.page_number = 0;
        self.panel = None;
    }
}
