//! Последнее обычное положение окна. На macOS координаты всех экранов сравниваются
//! в логических точках AppKit, на Windows и Linux — в физических пикселях.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};

#[derive(Clone, Copy)]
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
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Placement {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

impl Placement {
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
            ..self
        })
    }

    fn snapshot(window: &WebviewWindow, previous: Option<Self>) -> Option<Self> {
        if window.is_minimized().ok()? || window.is_fullscreen().ok()? {
            return previous;
        }
        if window.is_maximized().ok()? {
            return previous.map(|p| Self {
                maximized: true,
                ..p
            });
        }
        let pos = window.outer_position().ok()?;
        let size = window.inner_size().ok()?;
        #[cfg(target_os = "macos")]
        let rect = Area::logical(pos, size, window.scale_factor().ok()?);
        #[cfg(not(target_os = "macos"))]
        let rect = Area::physical(pos, size);
        Some(Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            maximized: false,
        })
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
        if self.maximized {
            let _ = window.maximize();
        }
    }
}

struct WindowMemory {
    path: PathBuf,
    current: Mutex<Option<Placement>>,
}

impl WindowMemory {
    fn capture(&self, window: &WebviewWindow) {
        let previous = *super::locked(&self.current);
        if let Some(position) = Placement::snapshot(window, previous) {
            *super::locked(&self.current) = Some(position);
        }
    }

    fn flush(&self) {
        let last = super::locked(&self.current);
        if let Some(p) = *last
            && let Ok(json) = serde_json::to_vec(&p)
        {
            let temp = self.path.with_extension("json.tmp");
            if let Err(e) =
                std::fs::write(&temp, json).and_then(|()| std::fs::rename(temp, &self.path))
            {
                tracing::warn!("Не удалось сохранить положение окна: {e}");
            }
        }
    }
}

/// Команда перезапуска, выход через меню и закрытие окна приходят разными путями.
/// В момент Exit самого окна уже может не быть. Снимок переживает его уничтожение.
pub(crate) fn flush(app: &AppHandle) {
    if let Some(memory) = app.try_state::<Arc<WindowMemory>>() {
        memory.flush();
    }
}

pub(crate) fn restore_and_track(window: &WebviewWindow, data: &Path) {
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
    let saved = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Placement>(&bytes).ok())
        .and_then(|placement| placement.restore(&areas));
    if let Some(p) = saved {
        p.apply(window);
    }
    let memory = Arc::new(WindowMemory {
        path,
        current: Mutex::new(saved.or_else(|| Placement::snapshot(window, None))),
    });
    window.manage(memory.clone());
    let handle = window.clone();
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::CloseRequested { .. }
        ) {
            memory.capture(&handle);
        }
        if matches!(
            event,
            WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
        ) {
            memory.flush();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_an_available_secondary_screen_and_rejects_offscreen_or_broken_positions() {
        let saved = Placement {
            x: -1800,
            y: 120,
            width: 1400,
            height: 800,
            maximized: true,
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
            Placement {
                x: i32::MAX,
                ..saved
            }
            .restore(&[left, main]),
            None
        );
        assert_eq!(Placement { y: -300, ..saved }.restore(&[left, main]), None);
        assert_eq!(Placement { width: 0, ..saved }.restore(&[left]), None);
        let wide = Placement {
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
            x: 65,
            y: 180,
            width: 850,
            height: 600,
            maximized: true,
        };
        let memory = WindowMemory {
            path: path.clone(),
            current: Mutex::new(Some(p)),
        };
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
        let saved = Placement {
            x: 1600,
            y: 80,
            width: 1200,
            height: 740,
            maximized: false,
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
