//! Последний режим и обычное положение окна. На macOS координаты всех экранов сравниваются
//! в логических точках AppKit, на Windows и Linux — в физических пикселях.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, RunEvent, WebviewWindow, WindowEvent,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Area {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl Area {
    // Tao умножает координаты на масштаб текущего окна. Tauri делает то же
    // с рабочей областью по масштабу самого монитора. У соседних экранов
    // разные коэффициенты, поэтому сначала возвращаемся к единой системе.
    #[cfg(any(target_os = "macos", test))]
    fn logical(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64) -> Self {
        let pos = pos.to_logical::<i32>(scale);
        let size = size.to_logical::<u32>(scale);
        Self {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn physical(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> Self {
        Self {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        }
    }

    fn restore(self, areas: &[Area]) -> Option<Self> {
        if self.width < 100 || self.height < 100 {
            return None;
        }
        // Нужен видимый участок заголовка, чтобы окно можно было перетащить.
        let area = areas
            .iter()
            .filter(|a| {
                let top = i64::from(self.y) - i64::from(a.y);
                top >= 0 && top + 32 <= i64::from(a.height)
            })
            .map(|a| {
                let left = self.x.max(a.x);
                let right = (i64::from(self.x) + i64::from(self.width))
                    .min(i64::from(a.x) + i64::from(a.width));
                (right - i64::from(left), a)
            })
            .filter(|(width, _)| *width >= 100)
            .max_by_key(|(width, _)| *width)?
            .1;
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Some(Self {
            x: self
                .x
                .clamp(area.x, area.x.saturating_add_unsigned(area.width - width)),
            y: self
                .y
                .clamp(area.y, area.y.saturating_add_unsigned(area.height - height)),
            width,
            height,
        })
    }

    fn read(window: &WebviewWindow) -> Option<Self> {
        let pos = window.outer_position().ok()?;
        let size = window.inner_size().ok()?;
        #[cfg(target_os = "macos")]
        let rect = Area::logical(pos, size, window.scale_factor().ok()?);
        #[cfg(not(target_os = "macos"))]
        let rect = Area::physical(pos, size);
        Some(rect)
    }

    fn apply(self, window: &WebviewWindow) {
        #[cfg(target_os = "macos")]
        {
            // set_outer_position иначе поделит значение на масштаб исходного экрана.
            let _ = window.set_size(tauri::LogicalSize::new(self.width, self.height));
            let _ = window.set_position(tauri::LogicalPosition::new(self.x, self.y));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = window.set_position(PhysicalPosition::new(self.x, self.y));
            let _ = window.set_size(PhysicalSize::new(self.width, self.height));
        }
    }
}

enum Snapshot {
    Normal(Area),
    Maximized,
    Fullscreen,
    Minimized,
}

impl Snapshot {
    fn read(window: &WebviewWindow) -> Option<Self> {
        // В Linux Tao помнит только программные запросы полного экрана.
        // Команды оконного менеджера видны в состоянии GDK на главном потоке.
        #[cfg(target_os = "linux")]
        let (minimized, fullscreen, maximized) = {
            use gtk::{gdk::WindowState, prelude::WidgetExt};
            let state = window.gtk_window().ok()?.window()?.state();
            (
                state.contains(WindowState::ICONIFIED),
                state.contains(WindowState::FULLSCREEN),
                state.contains(WindowState::MAXIMIZED),
            )
        };
        #[cfg(not(target_os = "linux"))]
        let (minimized, fullscreen, maximized) = (
            window.is_minimized().ok()?,
            window.is_fullscreen().ok()?,
            window.is_maximized().ok()?,
        );
        Some(if minimized {
            Self::Minimized
        } else if fullscreen {
            Self::Fullscreen
        } else if maximized {
            Self::Maximized
        } else {
            Self::Normal(Area::read(window)?)
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Placement {
    // В прежнем window.json координаты лежат рядом с maximized.
    #[serde(flatten)]
    normal: Option<Area>,
    maximized: bool,
    #[serde(default)]
    fullscreen: bool,
}

impl Placement {
    fn restore(self, areas: &[Area]) -> Self {
        Self {
            normal: self.normal.and_then(|rect| rect.restore(areas)),
            ..self
        }
    }

    fn record(&mut self, snapshot: Snapshot) {
        match snapshot {
            Snapshot::Minimized => return,
            Snapshot::Normal(rect) => self.normal = Some(rect),
            Snapshot::Maximized | Snapshot::Fullscreen => {}
        }
        self.maximized = matches!(snapshot, Snapshot::Maximized);
        self.fullscreen = matches!(snapshot, Snapshot::Fullscreen);
    }

    fn apply_mode(self, window: &WebviewWindow) {
        let result = if self.fullscreen {
            window.set_fullscreen(true)
        } else if self.maximized {
            window.maximize()
        } else {
            return;
        };
        if let Err(e) = result {
            tracing::warn!("Не удалось восстановить режим окна: {e}");
        }
    }
}

struct WindowMemory {
    path: PathBuf,
    current: Mutex<Placement>,
    pending: AtomicBool,
    #[cfg(target_os = "macos")]
    restoring: AtomicBool,
}

impl WindowMemory {
    fn new(path: PathBuf, initial: Placement) -> Self {
        Self {
            path,
            current: Mutex::new(initial),
            pending: AtomicBool::new(false),
            #[cfg(target_os = "macos")]
            restoring: AtomicBool::new(initial.fullscreen || initial.maximized),
        }
    }

    fn capture(&self, snapshot: Option<Snapshot>) -> bool {
        let Some(snapshot) = snapshot else {
            return false;
        };
        let mut current = super::locked(&self.current);
        #[cfg(target_os = "macos")]
        if self.restoring.load(Ordering::Relaxed) {
            // Пока AppKit ещё показывает исходное окно, сохраняем запрошенный режим.
            if matches!(snapshot, Snapshot::Normal(rect) if current.normal == Some(rect)) {
                return false;
            }
            self.restoring.store(false, Ordering::Relaxed);
        }
        let previous = *current;
        current.record(snapshot);
        previous.maximized != current.maximized || previous.fullscreen != current.fullscreen
    }

    fn window_event(&self, event: &WindowEvent, read: impl FnOnce() -> Option<Snapshot>) {
        match event {
            // На Windows Moved может прийти уже с новой рамкой, но ещё до
            // обновления признака разворачивания в WM_SIZE. Читаем их вместе.
            WindowEvent::Moved(_)
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. } => {
                self.pending.store(true, Ordering::Relaxed);
            }
            WindowEvent::CloseRequested { .. } => {
                self.pending.store(false, Ordering::Relaxed);
                self.capture(read());
                self.flush();
            }
            WindowEvent::Destroyed => {
                self.pending.store(false, Ordering::Relaxed);
                self.flush();
            }
            _ => {}
        }
    }

    fn capture_pending(&self, read: impl FnOnce() -> Option<Snapshot>) {
        // Смена режима переживёт и завершение сеанса без события закрытия.
        // При перетаскивании окна не пишем на диск каждый пиксель.
        if self.pending.swap(false, Ordering::Relaxed) && self.capture(read()) {
            self.flush();
        }
    }

    fn flush(&self) {
        let last = super::locked(&self.current);
        if let Ok(json) = serde_json::to_vec(&*last) {
            let temp = self.path.with_extension("json.tmp");
            if let Err(e) =
                std::fs::write(&temp, json).and_then(|()| std::fs::rename(temp, &self.path))
            {
                tracing::warn!("Не удалось сохранить положение окна: {e}");
            }
        }
    }
}

// При быстром перезапуске AppKit может отклонить переход, пока меняется
// рабочий стол. Повторяем один раз и только для нетронутого исходного окна.
#[cfg(target_os = "macos")]
fn retry_startup_mode(window: &WebviewWindow, saved: Placement) {
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        if let Some(window) = app.get_webview_window(super::MAIN_WINDOW) {
            let _ = app.run_on_main_thread(move || {
                let memory = window.state::<WindowMemory>();
                if memory.restoring.swap(false, Ordering::Relaxed)
                    && let Some(Snapshot::Normal(rect)) = Snapshot::read(&window)
                    && saved.normal == Some(rect)
                {
                    saved.apply_mode(&window);
                }
            });
        }
    });
}

/// Команда перезапуска, выход через меню и закрытие окна приходят разными путями.
/// В момент Exit самого окна уже может не быть. Снимок переживает его уничтожение.
pub(crate) fn flush(app: &AppHandle) {
    if let Some(memory) = app.try_state::<WindowMemory>() {
        memory.flush();
    }
}

pub(crate) fn on_event(app: &AppHandle, event: &RunEvent) {
    let Some(memory) = app.try_state::<WindowMemory>() else {
        return;
    };
    let read = || Snapshot::read(&app.get_webview_window(super::MAIN_WINDOW)?);
    match event {
        RunEvent::WindowEvent { label, event, .. } if label == super::MAIN_WINDOW => {
            memory.window_event(event, read);
        }
        RunEvent::MainEventsCleared => memory.capture_pending(read),
        RunEvent::ExitRequested { .. } => {
            memory.capture(read());
            memory.flush();
        }
        RunEvent::Exit => memory.flush(),
        _ => {}
    }
}

pub(crate) fn restore_and_track(window: &WebviewWindow, data: &Path) -> tauri::Result<()> {
    let path = data.join("window.json");
    let areas: Vec<_> = window
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            let area = m.work_area();
            #[cfg(target_os = "macos")]
            {
                Area::logical(area.position, area.size, m.scale_factor())
            }
            #[cfg(not(target_os = "macos"))]
            {
                Area::physical(area.position, area.size)
            }
        })
        .collect();
    let mut saved = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Placement>(&bytes).ok())
        .unwrap_or_default()
        .restore(&areas);
    if let Some(rect) = saved.normal {
        rect.apply(window);
    } else {
        saved.normal = Area::read(window);
    }
    window.manage(WindowMemory::new(path, saved));
    window.show()?;
    saved.apply_mode(window);
    #[cfg(target_os = "macos")]
    if saved.fullscreen || saved.maximized {
        retry_startup_mode(window, saved);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };

    #[test]
    fn restores_mode_without_usable_bounds() {
        // Старый window.json с рамкой за краем экрана или с отключённого монитора.
        for (x, y) in [(-8, -8), (2010, 40)] {
            let saved: Placement = serde_json::from_value(serde_json::json!({
                "x": x, "y": y, "width": 1280, "height": 800, "maximized": true
            }))
            .unwrap();
            let restored = serde_json::to_value(saved.restore(&[SCREEN])).unwrap();
            assert_eq!(restored["maximized"], true);
            assert!(restored.get("x").is_none());
        }
    }

    #[test]
    fn fullscreen_survives_round_trip() {
        let json = serde_json::json!({
            "x": 74, "y": 53, "width": 910, "height": 650,
            "maximized": false, "fullscreen": true
        });
        let saved: Placement = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(saved.restore(&[SCREEN])).unwrap(),
            json
        );
    }

    #[test]
    fn changing_modes_keeps_the_last_normal_bounds_until_the_window_is_restored() {
        let rect = Area {
            x: 65,
            y: 180,
            width: 850,
            height: 600,
        };
        let mut saved = Placement::default();
        saved.record(Snapshot::Normal(rect));
        saved.record(Snapshot::Maximized);
        saved.record(Snapshot::Minimized);
        assert!(saved.maximized && !saved.fullscreen);
        assert_eq!(saved.normal, Some(rect));

        saved.record(Snapshot::Fullscreen);
        saved.record(Snapshot::Minimized);
        assert!(saved.fullscreen && !saved.maximized);
        assert_eq!(saved.normal, Some(rect));

        let moved = Area { x: 95, ..rect };
        saved.record(Snapshot::Normal(moved));
        assert!(!saved.maximized && !saved.fullscreen);
        assert_eq!(saved.normal, Some(moved));
    }

    #[test]
    fn maximized_without_a_previous_size_is_remembered() {
        let mut saved = Placement::default();
        saved.record(Snapshot::Maximized);
        let bytes = serde_json::to_vec(&saved).unwrap();
        let loaded: Placement = serde_json::from_slice(&bytes).unwrap();
        assert!(loaded.maximized);
        assert_eq!(loaded.normal, None);
    }

    #[test]
    fn move_before_maximize_does_not_replace_normal_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let initial: Placement =
            serde_json::from_str(r#"{"x":50,"y":40,"width":900,"height":700,"maximized":false}"#)
                .unwrap();
        let memory = WindowMemory::new(path.clone(), initial);
        memory.window_event(&WindowEvent::Moved(PhysicalPosition::new(-8, -8)), || {
            Some(Snapshot::Normal(Area {
                x: -8,
                y: -8,
                ..SCREEN
            }))
        });
        memory.window_event(&WindowEvent::Resized(PhysicalSize::new(1920, 1040)), || {
            Some(Snapshot::Maximized)
        });
        memory.capture_pending(|| Some(Snapshot::Maximized));
        memory.capture_pending(|| panic!("Без новых событий читать окно не нужно"));
        let saved: Placement = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.normal, initial.normal);
        assert!(saved.maximized && !saved.fullscreen);
    }

    #[test]
    fn returning_to_normal_updates_the_file_before_system_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let initial = Placement {
            fullscreen: true,
            ..Placement::default()
        };
        let memory = WindowMemory::new(path.clone(), initial);
        memory.flush();
        memory.window_event(&WindowEvent::Resized(PhysicalSize::new(900, 600)), || None);
        let rect = Area {
            x: 65,
            y: 120,
            width: 900,
            height: 600,
        };
        memory.capture_pending(|| Some(Snapshot::Normal(rect)));
        let saved: Placement = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.normal, Some(rect));
        assert!(!saved.fullscreen && !saved.maximized);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_rejected_startup_transition_keeps_the_mode_but_a_manual_exit_clears_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let rect = Area {
            x: 65,
            y: 120,
            width: 900,
            height: 600,
        };
        let saved = Placement {
            normal: Some(rect),
            fullscreen: true,
            maximized: false,
        };
        let memory = WindowMemory::new(path.clone(), saved);
        memory.capture(Some(Snapshot::Normal(rect)));
        memory.flush();
        let read = || serde_json::from_slice::<Placement>(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(read(), saved);
        memory.capture(Some(Snapshot::Fullscreen));
        memory.capture(Some(Snapshot::Normal(rect)));
        memory.flush();
        assert!(!read().fullscreen);
    }

    #[test]
    fn keeps_an_available_secondary_screen_and_rejects_offscreen_or_broken_positions() {
        let saved = Area {
            x: -1800,
            y: 120,
            width: 1400,
            height: 800,
        };
        let left = Area {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let main = Area {
            x: 0,
            y: 22,
            width: 1920,
            height: 1058,
        };
        assert_eq!(saved.restore(&[left, main]), Some(saved));
        assert_eq!(saved.restore(&[main]), None);
        assert_eq!(saved.restore(&[]), None);
        assert_eq!(
            Area {
                x: i32::MAX,
                ..saved
            }
            .restore(&[left, main]),
            None
        );
        assert_eq!(Area { y: -300, ..saved }.restore(&[left, main]), None);
        assert_eq!(Area { width: 0, ..saved }.restore(&[left]), None);
        let wide = Area {
            width: 2400,
            ..saved
        }
        .restore(&[left])
        .unwrap();
        assert_eq!((wide.x, wide.width), (-1920, 1920));
    }

    #[test]
    fn exit_without_a_close_event_writes_the_cached_normal_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let p = Placement {
            normal: Some(Area {
                x: 65,
                y: 180,
                width: 850,
                height: 600,
            }),
            maximized: true,
            fullscreen: false,
        };
        let memory = WindowMemory::new(path.clone(), p);
        memory.window_event(&WindowEvent::Moved(PhysicalPosition::new(5, 5)), || None);
        memory.window_event(&WindowEvent::Destroyed, || panic!("Окна уже нет"));
        memory.capture_pending(|| panic!("Окна уже нет"));
        memory.capture(None);
        memory.flush();
        assert_eq!(
            serde_json::from_slice::<Placement>(&std::fs::read(&path).unwrap()).unwrap(),
            p
        );
        // Повторный Exit после ExitRequested, когда самого окна уже нет.
        memory.flush();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn mac_scales_the_window_and_each_work_area_independently() {
        // У основного экрана 2×, у второго 1×. После запуска окно сначала на основном экране.
        let main = Area::logical(
            PhysicalPosition::new(0, 48),
            PhysicalSize::new(2880, 1752),
            2.0,
        );
        let right = Area::logical(
            PhysicalPosition::new(1440, 24),
            PhysicalSize::new(1920, 1056),
            1.0,
        );
        let saved = Area {
            x: 1600,
            y: 80,
            width: 1200,
            height: 740,
        };
        assert_eq!(saved.restore(&[main, right]), Some(saved));
        assert_eq!(saved.restore(&[main]), None);
        // На смену второму экрану поставили Retina в том же логическом положении.
        let retina = Area::logical(
            PhysicalPosition::new(2880, 48),
            PhysicalSize::new(3840, 2112),
            2.0,
        );
        assert_eq!(saved.restore(&[main, retina]), Some(saved));
        let geometry = Area::logical(
            PhysicalPosition::new(3200, 160),
            PhysicalSize::new(2400, 1480),
            2.0,
        );
        assert_eq!(
            (geometry.x, geometry.y, geometry.width, geometry.height),
            (1600, 80, 1200, 740)
        );
    }
}
