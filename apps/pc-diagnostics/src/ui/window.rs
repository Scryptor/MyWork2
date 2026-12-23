//! Поток Win32 единолично меняет модель и дерево рисования. Оконная
//! процедура не заимствует модель повторно во время вызовов Windows.
mod dialog;
mod fill;
mod paint;

use super::*;
use crate::{
    DeviceChange,
    checks::keyboard::KeyEvent,
    load::GuardEvent,
    win::{elevation, inventory::WindowsInventory, sensors::ProbeClient},
};
use paint::Frame;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Instant, SystemTime},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::{
            GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
        },
        UI::{
            Controls::{EM_SETLIMITTEXT, EM_SETSEL},
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    w,
};

thread_local! {
    static KEY_AREA:Cell<bool>=const {Cell::new(false)};
    static FRAME:RefCell<Option<Frame>>=const { RefCell::new(None) };
    static INPUT:RefCell<VecDeque<Input>>=const { RefCell::new(VecDeque::new()) };
}

enum Input {
    Active,
    Key(KeyEvent),
    EndFill,
    PointerButton(i32, i32, PointerButton, bool),
    Inactive,
    Size,
    Timer,
    Power(GuardEvent),
    Click(i32, i32, bool),
    Move(i32, i32),
    Close,
    Wheel(i16),
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
fn px(dip: i32, dpi: i32) -> i32 {
    (dip * dpi + 48) / 96
}
fn dpi(hwnd: HWND) -> i32 {
    unsafe { GetDpiForWindow(hwnd).max(96) as i32 }
}

fn queue(input: Input) -> LRESULT {
    INPUT.with_borrow_mut(|q| q.push_back(input));
    0
}

fn key_message(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<KeyEvent> {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => Some(KeyEvent::from_key(
            wp as u8,
            lp as u32,
            matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN),
        )),
        WM_APPCOMMAND => KeyEvent::from_command(lp as u32),
        _ => None,
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = lp as i16 as i32;
    let y = (lp >> 16) as i16 as i32;
    unsafe {
        match msg {
            WM_CLOSE => queue(Input::Close),
            WM_KILLFOCUS => queue(Input::Inactive),
            WM_SETFOCUS => queue(Input::Active),
            WM_SHOWWINDOW if wp == 0 => queue(Input::Inactive),
            WM_SHOWWINDOW if GetFocus() == hwnd => queue(Input::Active),
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_APPCOMMAND
                if KEY_AREA.get()
                    && GetFocus() == hwnd
                    && IsWindowVisible(hwnd) != 0
                    && IsIconic(hwnd) == 0 =>
            {
                if let Some(key) = key_message(msg, wp, lp) {
                    queue(Input::Key(key));
                    return if msg == WM_APPCOMMAND { 1 } else { 0 };
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_ACTIVATE if wp & 0xffff == WA_INACTIVE as usize => queue(Input::Inactive),
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            WM_PAINT => {
                paint::paint(hwnd, FRAME.with_borrow(Clone::clone));
                0
            }
            WM_ERASEBKGND => 1,
            WM_CTLCOLOREDIT => {
                SetTextColor(wp as HDC, paint::rgb(scene::LIGHT));
                SetBkColor(wp as HDC, paint::rgb(scene::RAISED));
                SetDCBrushColor(wp as HDC, paint::rgb(scene::RAISED));
                GetStockObject(DC_BRUSH) as LRESULT
            }
            WM_SIZE if wp == SIZE_MINIMIZED as usize => queue(Input::Inactive),
            WM_SIZE => queue(Input::Size),
            WM_TIMER => queue(Input::Timer),
            WM_POWERBROADCAST => {
                match wp as u32 {
                    PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                        queue(Input::Power(GuardEvent::Sleep));
                    }
                    PBT_APMPOWERSTATUSCHANGE => {
                        queue(Input::Power(
                            GuardEvent::Power(crate::win::monitor::power()),
                        ));
                    }
                    _ => (),
                }
                1
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => queue(Input::Click(x, y, msg == WM_LBUTTONDOWN)),
            WM_RBUTTONDOWN | WM_RBUTTONUP => queue(Input::PointerButton(
                x,
                y,
                PointerButton::Right,
                msg == WM_RBUTTONDOWN,
            )),
            WM_MBUTTONDOWN | WM_MBUTTONUP => queue(Input::PointerButton(
                x,
                y,
                PointerButton::Middle,
                msg == WM_MBUTTONDOWN,
            )),
            WM_MOUSEMOVE => queue(Input::Move(x, y)),
            WM_MOUSEWHEEL => queue(Input::Wheel((wp >> 16) as i16)),
            WM_GETMINMAXINFO => {
                let d = dpi(hwnd);
                let mut area = RECT {
                    left: 0,
                    top: 0,
                    right: px(760, d),
                    bottom: px(360, d),
                };
                AdjustWindowRectExForDpi(&mut area, WS_OVERLAPPEDWINDOW, 0, 0, d as u32);
                (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: area.right - area.left,
                    y: area.bottom - area.top,
                };
                0
            }
            WM_DPICHANGED => {
                let r = *(lp as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
                queue(Input::Size)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn create_window() -> Result<HWND, AppError> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("MyWorkDiagnostics"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(AppError::Window);
        }
        let mut area = RECT::default();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) == 0 {
            area.right = GetSystemMetrics(SM_CXSCREEN);
            area.bottom = GetSystemMetrics(SM_CYSCREEN);
        }
        let d = GetDpiForSystem().max(96) as i32;
        let width = (area.right - area.left).min(px(1160, d));
        let height = (area.bottom - area.top).min(px(792, d));
        let hwnd = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("MyWork Diagnostics"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (area.left + area.right - width) / 2,
            (area.top + area.bottom - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        if hwnd.is_null() || SetTimer(hwnd, 1, 80, None) == 0 {
            return Err(AppError::Window);
        }
        Ok(hwnd)
    }
}

struct Edit {
    handle: HWND,
    font: HFONT,
    panel: Panel,
    dpi: i32,
}

impl Edit {
    fn new(hwnd: HWND, panel: Panel, d: i32) -> Option<Self> {
        let multiline = matches!(panel, Panel::Note | Panel::CheckNote);
        let style = if multiline {
            (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32 | WS_VSCROLL
        } else {
            ES_AUTOHSCROLL as u32
        };
        unsafe {
            let handle = CreateWindowExW(
                0,
                w!("EDIT"),
                null(),
                WS_CHILD | WS_TABSTOP | style,
                0,
                0,
                1,
                1,
                hwnd,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            if handle.is_null() {
                return None;
            }
            let font = paint::font(16, false, d);
            SendMessageW(handle, WM_SETFONT, font as usize, 0);
            SendMessageW(handle, EM_SETLIMITTEXT, 32767, 0);
            Some(Self {
                handle,
                font,
                panel,
                dpi: d,
            })
        }
    }

    fn text(&self) -> String {
        unsafe {
            let mut buffer = vec![0u16; GetWindowTextLengthW(self.handle) as usize + 1];
            let n = GetWindowTextW(self.handle, buffer.as_mut_ptr(), buffer.len() as i32);
            String::from_utf16_lossy(&buffer[..n as usize])
        }
    }
}

impl Drop for Edit {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.handle);
            DeleteObject(self.font);
        }
    }
}

enum Reply {
    Event(UiEvent),
    Access(Result<ProbeClient, Access>),
}

struct Window {
    hwnd: HWND,
    view: ViewState,
    scene: Rc<Scene>,
    started: Instant,
    dpi: i32,
    focus: Option<Action>,
    hover: Option<Action>,
    down: Option<Action>,
    edit: Option<Edit>,
    surface: Option<fill::Surface>,
    inventory: Option<WindowsInventory>,
    monitor: Option<crate::win::monitor::Monitor>,
    workers: Option<crate::load::Workers>,
    checking: bool,
    listing_disks: bool,
    client: Option<Arc<Mutex<ProbeClient>>>,
    tx: mpsc::Sender<Reply>,
    rx: mpsc::Receiver<Reply>,
    file_tx: mpsc::Sender<FileOp>,
    exiting: bool,
}

fn time(started: Instant) -> Timestamp {
    Timestamp {
        utc: SystemTime::now().into(),
        monotonic_ms: started.elapsed().as_millis() as u64,
    }
}

pub(super) fn launch(mode: LaunchMode) -> Result<(), AppError> {
    if !elevation::user_context() {
        return Err(AppError::Elevated);
    }
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let hwnd = create_window()?;
    let (tx, rx) = mpsc::channel();
    let (file_tx, file_rx) = mpsc::channel();
    let replies = tx.clone();
    let file_worker = thread::Builder::new()
        .name("mwdiag-files".into())
        .spawn(move || {
            let mut files = Files::default();
            for job in file_rx {
                if replies.send(Reply::Event(files.execute(job))).is_err() {
                    break;
                }
            }
            let _ = files.finish();
        })
        .map_err(|_| AppError::Worker)?;
    let mut window = Window::new(hwnd, mode, tx, rx, file_tx);
    window.layout();
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
    }
    window.dispatch(UiEvent::Start);
    window.layout();
    loop {
        let mut msg = MSG::default();
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => return Err(AppError::Window),
            0 => break,
            _ => (),
        }
        if let Some(guard) = &window.view.charts.signals {
            guard.heartbeat();
        }
        // На схеме не вызываем TranslateMessage и не создаём WM_CHAR.
        if msg.hwnd == hwnd
            && window.view.test_owns_keys()
            && matches!(
                msg.message,
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP
            )
        {
            unsafe {
                DispatchMessageW(&msg);
            }
        } else if !(msg.message == WM_KEYDOWN && window.key(msg.wParam as u16, msg.lParam)) {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        while let Some(input) = INPUT.with_borrow_mut(VecDeque::pop_front) {
            if !window.exiting {
                window.input(input);
            }
        }
    }
    FRAME.with_borrow_mut(|f| *f = None);
    window.view.instrument.stop_stream();
    // В обычном случае последняя запись уже подтверждена. После явного
    // отказа от сохранения или во время чтения не ждём зависший носитель.
    drop(window.file_tx);
    if !window.view.saving() && !window.view.reading {
        let _ = file_worker.join();
    }
    drop(window.inventory);
    if let Some(client) = window.client.and_then(Arc::into_inner)
        && let Ok(client) = client.into_inner()
    {
        let _ = client.stop();
    }
    Ok(())
}

impl Window {
    fn new(
        hwnd: HWND,
        mode: LaunchMode,
        tx: mpsc::Sender<Reply>,
        rx: mpsc::Receiver<Reply>,
        file_tx: mpsc::Sender<FileOp>,
    ) -> Self {
        let started = Instant::now();
        let view = ViewState::new(mode, time(started));
        let scene = Rc::new(compose(&view, 760, 360));
        Self {
            hwnd,
            view,
            scene,
            started,
            dpi: dpi(hwnd),
            focus: None,
            hover: None,
            down: None,
            edit: None,
            surface: None,
            inventory: None,
            monitor: None,
            workers: None,
            checking: false,
            listing_disks: false,
            client: None,
            tx,
            rx,
            file_tx,
            exiting: false,
        }
    }

    fn effect(&mut self, effect: Effect) {
        let tx = self.tx.clone();
        match effect {
            Effect::ListDisks(token, folders) => {
                use crate::checks::disk::DiskError;
                let client = self.client.clone();
                if self.listing_disks {
                    self.dispatch(UiEvent::DiskList(token, Err(DiskError::InUse)));
                    return;
                }
                self.listing_disks = thread::Builder::new()
                    .name("pc-disks".into())
                    .spawn(move || {
                        let reply = client
                            .ok_or(DiskError::Disconnected)
                            .and_then(|c| crate::win::storage::list_disks(&c, &folders));
                        let _ = tx.send(Reply::Event(UiEvent::DiskList(token, reply)));
                    })
                    .is_ok();
                if !self.listing_disks {
                    self.dispatch(UiEvent::DiskList(token, Err(DiskError::InUse)));
                }
            }
            Effect::ReadDisk(job) => {
                use crate::checks::disk::DiskError;
                let token = job.token;
                let client = self.client.clone();
                if self.listing_disks
                    || self.view.stress_busy()
                    || self
                        .workers
                        .as_ref()
                        .is_some_and(|w| w.progress().phase != crate::load::WorkerPhase::Stopped)
                {
                    self.dispatch(UiEvent::DiskFinished(token, Err(DiskError::Busy)));
                    return;
                }
                if thread::Builder::new()
                    .name("pc-read".into())
                    .spawn(move || {
                        use windows_sys::Win32::System::Threading::INFINITE;
                        let reply = client
                            .as_ref()
                            .ok_or(DiskError::Disconnected)
                            .and_then(|c| {
                                crate::win::storage::read_disk(c, *job, |status| {
                                    let _ = tx.send(Reply::Event(UiEvent::DiskFinished(
                                        token,
                                        Ok(status),
                                    )));
                                })
                            });
                        let _ = tx.send(Reply::Event(UiEvent::DiskFinished(token, reply)));
                        // Окно уже знает об ошибке. Пока операция не завершилась,
                        // оставляем дескриптор и блокировки пакета в этом потоке.
                        if reply == Err(DiskError::Unconfirmed)
                            && let Some(client) = client
                            && client
                                .lock()
                                .is_ok_and(|probe| probe.wait_disk_shutdown(INFINITE))
                        {
                            let _ = tx.send(Reply::Event(UiEvent::DiskClosed(token)));
                        }
                    })
                    .is_err()
                {
                    self.dispatch(UiEvent::DiskFinished(token, Err(DiskError::InUse)));
                }
            }
            Effect::CheckLoad(plan) => {
                let token = plan.token;
                if self.checking
                    || self
                        .workers
                        .as_ref()
                        .is_some_and(|w| w.progress().phase != crate::load::WorkerPhase::Stopped)
                {
                    self.view.refuse_load(crate::load::Refusal::Profile);
                    return;
                }
                self.checking = thread::Builder::new()
                    .name("pc-preflight".into())
                    .spawn(move || {
                        let checked = crate::win::monitor::check_load(&plan);
                        let _ = tx.send(Reply::Event(UiEvent::LoadChecked(token, checked)));
                    })
                    .is_ok();
                if !self.checking {
                    self.view.refuse_load(crate::load::Refusal::Device);
                }
            }
            Effect::Launch(mut approved) => {
                let Some(session) = self.view.session() else {
                    return;
                };
                let base = session.timestamp().monotonic_ms - session.elapsed_ms();
                approved.origin = self
                    .started
                    .checked_add(std::time::Duration::from_millis(base));
                match crate::load::Workers::start(*approved) {
                    Ok(workers) => {
                        self.view.connect_supervisor(workers.signals());
                        self.workers = Some(workers);
                    }
                    Err(e) => {
                        self.view.error = Some(e.to_string());
                        if let Some(live) = self.view.session_mut() {
                            let _ =
                                live.apply(crate::Event::RunStopped(crate::StopReason::WorkerLost));
                        }
                    }
                }
            }
            Effect::RequestAccess => {
                thread::spawn(move || {
                    let _ = tx.send(Reply::Access(elevation::request()));
                });
            }
            Effect::Choose(picker) => {
                thread::spawn(move || {
                    let _ = tx.send(Reply::Event(UiEvent::Chosen(
                        picker,
                        dialog::choose(picker),
                    )));
                });
            }
            Effect::SuggestFolder => {
                thread::spawn(move || {
                    let _ = tx.send(Reply::Event(UiEvent::Suggested(dialog::suggestion())));
                });
            }
            Effect::Compare(job) => {
                let token = job.token;
                if thread::Builder::new()
                    .name("mwdiag-compare".into())
                    .spawn(move || {
                        let _ = tx.send(Reply::Event(job.execute()));
                    })
                    .is_err()
                {
                    self.dispatch(UiEvent::Compared(
                        token,
                        Err("Не удалось запустить сравнение.".into()),
                    ));
                }
            }
            Effect::File(job) => {
                if self.file_tx.send(job).is_err() {
                    self.view.write_failed();
                    self.view.error = Some(AppError::Worker.to_string());
                    self.view.files.pending = 0;
                    self.view.files.exports.clear();
                    self.view.delivery.jobs.clear();
                    self.view.reading = false;
                    self.view.close_after_save = false;
                }
            }
            Effect::StartInventory => {
                if let Some(session) = self.view.session() {
                    let mut inventory = WindowsInventory::start(session);
                    if let Some(client) = &self.client {
                        inventory.set_protected(client.clone());
                    }
                    self.view.notifications_missing = inventory.notification_error().is_some();
                    self.inventory = Some(inventory);
                }
            }
            Effect::Exit => {
                self.exiting = true;
                self.edit = None;
                self.surface = None;
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
            Effect::Network(job) => {
                // Сетевые ожидания не занимают поток окна и очередь записи.
                // Лимит общий для всех осмотров, в том числе уже закрытых.
                static ACTIVE: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                use std::sync::atomic::Ordering;
                struct Slot;
                impl Drop for Slot {
                    fn drop(&mut self) {
                        ACTIVE.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let refused = job.refused();
                if ACTIVE
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        (n < 4).then_some(n + 1)
                    })
                    .is_err()
                {
                    self.dispatch(refused);
                    return;
                }
                let slot = Slot;
                if thread::Builder::new()
                    .name("mwdiag-delivery".into())
                    .spawn(move || {
                        let _slot = slot;
                        let _ = tx.send(Reply::Event(job.execute()));
                    })
                    .is_err()
                {
                    self.dispatch(refused);
                }
            }
            Effect::FindWorkshop => {
                let Some(token) = self.view.discovery_token() else {
                    return;
                };
                if thread::Builder::new()
                    .name("mwdiag-discovery".into())
                    .spawn(move || {
                        let result = crate::delivery::discovery::discover().ok();
                        let _ = tx.send(Reply::Event(UiEvent::Workshops(token, result)));
                    })
                    .is_err()
                {
                    self.dispatch(UiEvent::Workshops(token, None));
                }
            }
            Effect::StopRun => {
                if let Some(workers) = &mut self.workers {
                    workers.stop(crate::StopReason::Manual);
                }
                if let Some(guard) = &self.view.charts.signals {
                    guard.send(GuardEvent::Manual);
                }
            }
        }
    }

    fn dispatch(&mut self, event: UiEvent) {
        let before = (self.view.page, self.view.panel);
        for effect in reduce(&mut self.view, event) {
            self.effect(effect);
        }
        if !self.exiting
            && let Some((request, sender)) = self.view.take_probe()
        {
            crate::win::manual::spawn(request, sender);
        }
        if !self.view.running() {
            self.inventory = None;
        }
        if before != (self.view.page, self.view.panel) {
            self.focus = None;
            self.hover = None;
            self.down = None;
        }
    }

    fn activate(&mut self, action: Action) {
        if action == Action::Edit {
            if let Some(edit) = &self.edit {
                unsafe {
                    SetFocus(edit.handle);
                }
            }
            return;
        }
        if let Some(edit) = &self.edit {
            self.view.input = edit.text();
        }
        self.dispatch(UiEvent::Tick(time(self.started)));
        self.dispatch(UiEvent::Action(action));
        if !self.exiting {
            self.layout();
        }
    }

    fn tick(&mut self) {
        let now = time(self.started);
        let last_second = self.view.now.monotonic_ms / 1000;
        let before = self.view.report().map(|r| {
            (
                r.samples.len(),
                r.run.state,
                r.run.phases.len(),
                r.events.len(),
            )
        });
        let mut changed = self.view.stress_busy() && now.monotonic_ms / 1000 != last_second;
        let mut inventory_changed = false;
        if let Some(edit) = &self.edit {
            self.view.input = edit.text();
        }
        while let Ok(reply) = self.rx.try_recv() {
            changed = true;
            match reply {
                Reply::Event(event @ UiEvent::DiskList(..)) => {
                    self.listing_disks = false;
                    self.dispatch(event);
                }
                Reply::Event(event @ UiEvent::LoadChecked(..)) => {
                    self.checking = false;
                    self.dispatch(UiEvent::Tick(now));
                    self.dispatch(event);
                }
                Reply::Event(event) => self.dispatch(event),
                Reply::Access(Err(access)) => self.dispatch(UiEvent::Access(access)),
                Reply::Access(Ok(client)) => {
                    let client = Arc::new(Mutex::new(client));
                    if let Some(inventory) = &mut self.inventory {
                        inventory.set_protected(client.clone());
                        if let Some(session) = self.view.session_mut() {
                            let _ = session.apply(crate::Event::Refresh(crate::Group::System));
                        }
                    }
                    self.client = Some(client);
                    self.dispatch(UiEvent::Access(Access::Ready));
                }
            }
            if self.exiting {
                return;
            }
        }
        let guard = self.view.charts.signals.clone();
        if let Some(inventory) = &mut self.inventory
            && let Some(live) = self.view.live.as_mut()
        {
            let state = live.view().collection.clone();
            let selected = self
                .view
                .active_check
                .and_then(|i| live.view().checks.get(i))
                .and_then(|c| c.device.clone());
            match inventory.update(live, now, |id| {
                if let Some(guard) = &guard {
                    guard.send(GuardEvent::DeviceLost(id.clone()));
                }
                if Some(id) == selected.as_ref() {
                    self.view.instrument.stop_stream();
                    self.view.disk.cancel();
                }
            }) {
                Ok(changes) => {
                    inventory_changed = state != live.view().collection || !changes.is_empty();
                    changed |= inventory_changed;
                    for change in changes {
                        if let DeviceChange::Limit(limit) = change {
                            self.view.notice = Some(limit.label().into());
                        }
                    }
                }
                Err(e) => {
                    self.view.error = Some(e.to_string());
                    changed = true;
                }
            }
        }
        let pending = self.view.saving();
        if inventory_changed && self.view.running() {
            let mut effects = vec![];
            self.view
                .checkpoint(crate::report::CheckpointTrigger::Change, &mut effects);
            for effect in effects {
                self.effect(effect);
            }
        }
        if self.view.monitor_requested() {
            if self.monitor.is_none() {
                self.monitor = crate::win::monitor::Monitor::new().ok();
                if self.monitor.is_none() {
                    self.view.error = Some("Не удалось запустить чтение датчиков.".into());
                }
            }
            if let Some(live) = self.view.session_mut() {
                let _ = live.apply(crate::Event::Tick(now));
                if let Some(event) = self
                    .monitor
                    .as_mut()
                    .and_then(|m| m.poll(live, self.client.clone()))
                {
                    let base = self.view.charts.action_base;
                    self.dispatch(event);
                    if self.view.charts.action_base != base
                        && self.down == Some(Action::Chart(ChartAction::Record))
                    {
                        self.down = None;
                    }
                    changed = true;
                }
            }
        }
        let page = self.view.page;
        let signal = self.view.signal_active();
        let expired = self.view.charts.expired;
        let refusal = self.view.charts.refusal;
        changed |= self.view.probe_pending();
        self.dispatch(UiEvent::Tick(now));
        changed |= refusal != self.view.charts.refusal
            || signal != self.view.signal_active()
            || expired != self.view.charts.expired;
        changed |= before
            != self.view.report().map(|r| {
                (
                    r.samples.len(),
                    r.run.state,
                    r.run.phases.len(),
                    r.events.len(),
                )
            });
        if self.view.probe_pending() {
            self.dispatch(UiEvent::PollProbe);
        }
        if !self.exiting && (changed || page != self.view.page || pending != self.view.saving()) {
            self.layout();
        }
    }

    fn layout(&mut self) {
        KEY_AREA.set(self.view.test_owns_keys());
        if let Some(color) = self.view.fill() {
            if self.surface.is_none() {
                self.surface = fill::Surface::show(self.hwnd, color);
                if self.surface.is_none() {
                    self.view.manual.fill = None;
                    self.view.error = Some("Не удалось открыть заливку на этом экране.".into());
                }
            }
        } else {
            self.surface = None;
        }
        self.dpi = dpi(self.hwnd);
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        if r.right <= 0 || r.bottom <= 0 {
            return;
        }
        let scene = self
            .view
            .reflow(r.right * 96 / self.dpi, r.bottom * 96 / self.dpi);
        if self
            .focus
            .is_some_and(|action| scene.find(action).is_none())
        {
            self.focus = None;
        }
        if let (Some(panel), Some(bounds)) = (self.view.panel, scene.edit) {
            let new = self
                .edit
                .as_ref()
                .is_none_or(|e| e.panel != panel || e.dpi != self.dpi);
            if new {
                if let Some(edit) = &self.edit
                    && edit.panel == panel
                {
                    self.view.input = edit.text();
                }
                self.edit = Edit::new(self.hwnd, panel, self.dpi);
            }
            if let Some(edit) = &self.edit {
                unsafe {
                    // EDIT вычисляет прокрутку по ширине в момент выделения.
                    // При исходной ширине 1 px оставалась видна одна буква пути.
                    SetWindowPos(
                        edit.handle,
                        null_mut(),
                        px(bounds.x, self.dpi),
                        px(bounds.y, self.dpi),
                        px(bounds.w, self.dpi),
                        px(bounds.h, self.dpi),
                        SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    if edit.text() != self.view.input {
                        SetWindowTextW(edit.handle, wide(&self.view.input).as_ptr());
                        SendMessageW(edit.handle, EM_SETSEL, 0, -1);
                    }
                    if new {
                        SetFocus(edit.handle);
                        self.focus = Some(Action::Edit);
                    }
                }
            }
        } else if self.edit.take().is_some() {
            unsafe {
                SetFocus(self.hwnd);
            }
        }
        self.scene = Rc::new(scene);
        self.repaint();
    }

    fn repaint(&self) {
        FRAME.with_borrow_mut(|f| {
            *f = Some(Frame {
                scene: self.scene.clone(),
                dpi: self.dpi,
                focus: self.focus,
                hover: self.hover,
            })
        });
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn page(&mut self, action: Action) {
        if self
            .scene
            .buttons
            .iter()
            .any(|b| b.action == action && b.enabled)
        {
            self.activate(action);
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Key(event) => {
                if self.view.test_owns_keys() {
                    self.dispatch(UiEvent::Key(event));
                    self.layout();
                }
            }
            Input::EndFill => self.activate(Action::Manual(ManualAction::EndFill)),
            Input::PointerButton(x, y, button, down) => {
                if self.scene.hit(x * 96 / self.dpi, y * 96 / self.dpi)
                    == Some(Action::Manual(ManualAction::Pad))
                {
                    self.dispatch(UiEvent::Pointer(PointerEvent::Button(button, down)));
                    self.layout();
                }
            }
            Input::Active | Input::Inactive | Input::Size => {
                // Возврат фокуса из EDIT может опередить таймер и отпускание кнопки мыши.
                // Сохраняем ввод до перерисовки, иначе layout заменит последние буквы.
                if let Some(edit) = &self.edit {
                    self.view.input = edit.text();
                }
                match input {
                    Input::Active => self.dispatch(UiEvent::Active),
                    Input::Inactive => self.dispatch(UiEvent::Inactive),
                    _ => (),
                }
                self.layout();
            }
            Input::Timer => self.tick(),
            Input::Power(event) => {
                if let Some(guard) = &self.view.charts.signals {
                    guard.send(event);
                }
                self.tick();
            }
            Input::Close => self.activate(Action::Close),
            Input::Move(x, y) => {
                let action = self.scene.hit(x * 96 / self.dpi, y * 96 / self.dpi);
                let pad = Some(Action::Manual(ManualAction::Pad));
                if action == pad || self.hover == pad {
                    self.hover = action;
                    self.dispatch(UiEvent::Pointer(if action == pad {
                        PointerEvent::Move(x * 96 / self.dpi, y * 96 / self.dpi)
                    } else {
                        PointerEvent::Leave
                    }));
                    self.layout();
                } else if self.hover != action {
                    self.hover = action;
                    self.repaint();
                }
                unsafe {
                    SetCursor(LoadCursorW(
                        null_mut(),
                        if action == pad {
                            IDC_CROSS
                        } else if action.is_some() {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        },
                    ));
                }
            }
            Input::Click(x, y, down) => {
                let action = self.scene.hit(x * 96 / self.dpi, y * 96 / self.dpi);
                if action == Some(Action::Manual(ManualAction::Pad))
                    || self.down == Some(Action::Manual(ManualAction::Pad))
                {
                    self.dispatch(UiEvent::Pointer(PointerEvent::Button(
                        PointerButton::Left,
                        down,
                    )));
                    self.layout();
                }
                if down {
                    self.down = action;
                    self.focus = None;
                    unsafe {
                        SetFocus(self.hwnd);
                        SetCapture(self.hwnd);
                    }
                    self.repaint();
                } else {
                    unsafe {
                        ReleaseCapture();
                    }
                    if let Some(clicked) = self.down.take()
                        && Some(clicked) == action
                    {
                        self.activate(clicked);
                    }
                }
            }
            Input::Wheel(delta) if self.hover == Some(Action::Manual(ManualAction::Pad)) => {
                self.dispatch(UiEvent::Pointer(PointerEvent::Wheel(delta)));
                self.layout();
            }
            Input::Wheel(delta) => {
                self.page(if delta > 0 {
                    Action::PreviousPage
                } else {
                    Action::NextPage
                });
            }
        }
    }

    fn key(&mut self, key: u16, lp: LPARAM) -> bool {
        if self.view.fill().is_some() {
            if key == VK_ESCAPE {
                self.activate(Action::Manual(ManualAction::EndFill));
            }
            return true;
        }
        if self.view.test_owns_keys() {
            return true;
        }
        let editing = self
            .edit
            .as_ref()
            .is_some_and(|e| e.handle == unsafe { GetFocus() });
        let ctrl = unsafe { GetKeyState(VK_CONTROL.into()) } < 0;
        if key == VK_TAB {
            let order: Vec<_> = self
                .scene
                .buttons
                .iter()
                .filter(|b| b.enabled)
                .map(|b| b.action)
                .collect();
            if order.is_empty() {
                return true;
            }
            let pos = self.focus.and_then(|a| order.iter().position(|&b| a == b));
            let reverse = unsafe { GetKeyState(VK_SHIFT.into()) } < 0;
            let index = if reverse {
                (pos.unwrap_or(0) + order.len() - 1) % order.len()
            } else {
                pos.map_or(0, |i| (i + 1) % order.len())
            };
            self.focus = Some(order[index]);
            if self.focus == Some(Action::Edit) {
                self.activate(Action::Edit);
            } else {
                unsafe {
                    SetFocus(self.hwnd);
                }
            }
            self.repaint();
            return true;
        }
        if key == VK_ESCAPE {
            if self.view.probe_pending() && self.view.panel.is_none() {
                self.activate(Action::Control(Control::Stop));
                return true;
            }
            if self.view.panel.is_some() || self.scene.find(Action::Back).is_some() {
                self.activate(Action::Back);
            }
            return true;
        }
        if editing {
            if ctrl && key == VK_A {
                unsafe {
                    SendMessageW(GetFocus(), EM_SETSEL, 0, -1);
                }
                return true;
            }
            if key == VK_RETURN
                && (ctrl || !matches!(self.view.panel, Some(Panel::Note | Panel::CheckNote)))
            {
                self.activate(Action::Apply);
                return true;
            }
            return false;
        }
        match key {
            VK_SPACE | VK_RETURN => {
                if lp & (1 << 30) == 0
                    && let Some(action) = self.focus
                {
                    self.page(action);
                }
            }
            VK_NEXT | VK_DOWN => self.page(Action::NextPage),
            VK_PRIOR | VK_UP => self.page(Action::PreviousPage),
            VK_HOME => self.page(Action::FirstPage),
            VK_END => self.page(Action::LastPage),
            VK_S if ctrl => self.page(Action::Save),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{key_catalog::KeySignal, keyboard::KeyEvent};
    #[test]
    fn win32_test_area_only_accepts_physical_messages_and_key_commands() {
        let key = KeySignal::new(0xe038, VK_MENU as u8);
        for (msg, lp, expected) in [
            (WM_KEYDOWN, 0x01380001, KeyEvent::Down(key)),
            (WM_SYSKEYDOWN, 0x61380001, KeyEvent::Repeat(key)),
            (WM_KEYUP, 0xc1380001, KeyEvent::Up(key)),
            (WM_SYSKEYUP, 0xe1380001, KeyEvent::Up(key)),
        ] {
            assert_eq!(key_message(msg, VK_MENU as usize, lp), Some(expected));
        }
        assert_eq!(
            key_message(WM_APPCOMMAND, 0, 0x000a0001),
            Some(KeyEvent::Command(10))
        );
        for msg in [
            WM_CHAR,
            WM_SYSCHAR,
            WM_IME_CHAR,
            WM_APPCOMMAND,
            WM_MOUSEMOVE,
        ] {
            assert_eq!(key_message(msg, 0, 0x800a0001), None);
        }
    }

    #[test]
    fn returning_focus_from_edit_keeps_text_entered_since_last_tick() {
        // Невидимая родительская форма, без запуска сборщика и чтения устройств.
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1150,
                720,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!hwnd.is_null());
            let (tx, rx) = mpsc::channel();
            let (file_tx, _) = mpsc::channel();
            let mut window = Window::new(hwnd, LaunchMode::Inspect, tx, rx, file_tx);
            window.view.panel = Some(Panel::Note);
            window.view.input = "Текст до ввода".into();
            window.edit = Edit::new(hwnd, Panel::Note, dpi(hwnd));
            let draft = "Последние буквы";
            let editor = window.edit.as_ref().unwrap().handle;
            assert_ne!(SetWindowTextW(editor, wide(draft).as_ptr()), 0);
            window.input(Input::Active);
            let current = window.edit.as_ref().unwrap().text();
            window.edit = None;
            DestroyWindow(hwnd);
            FRAME.with_borrow_mut(|f| *f = None);
            assert_eq!(current, draft);
        }
    }
}
