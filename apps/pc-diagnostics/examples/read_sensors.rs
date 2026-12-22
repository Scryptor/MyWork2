//! Стендовая проба без повышения прав, графического окна и нагрузки.
#[cfg(not(windows))]
fn main() {
    println!("Чтение датчиков доступно только в Windows x64.");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    if let Err(message) = trial::run() {
        eprintln!("{message}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(windows)]
mod trial {
    use pcd::{
        CollectionMode, Session, Timestamp, Unit, Uuid,
        telemetry::{Match, Metric, ProbeError, ReadingStatus, SampleBatch, SensorSource},
        win::sensors::{NativeSensors, ProbeClient, ProbeLaunch},
    };
    use std::time::{Duration, Instant, SystemTime};
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        path::Path,
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Security::{
            CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, SECURITY_MAX_SID_SIZE,
            TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinBuiltinAdministratorsSid,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    fn limited() -> bool {
        let mut token = null_mut();
        let mut elevation = TOKEN_ELEVATION::default();
        let mut written = 0;
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut size = SECURITY_MAX_SID_SIZE;
            let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
            let mut member = 0;
            GetTokenInformation(
                token.as_raw_handle(),
                TokenElevation,
                (&raw mut elevation).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut written,
            ) != 0
                && CreateWellKnownSid(
                    WinBuiltinAdministratorsSid,
                    null_mut(),
                    sid.as_mut_ptr().cast(),
                    &mut size,
                ) != 0
                && CheckTokenMembership(null_mut(), sid.as_mut_ptr().cast(), &mut member) != 0
                && super::allowed_context(elevation.TokenIsElevated != 0, member != 0)
        }
    }

    fn launch(path: &Path) -> Result<ProbeClient, String> {
        if !limited() {
            return Err("Для пробы сборщика запустите пример без прав администратора.".into());
        }
        if !path.is_absolute()
            || path.file_name().and_then(|name| name.to_str()) != Some("ProbeHost.exe")
        {
            return Err("Укажите полный путь к проверенному ProbeHost.exe.".into());
        }
        let start = ProbeLaunch::new().map_err(message)?;
        let child = std::process::Command::new(path)
            .args(start.arguments())
            .spawn()
            .map_err(|_| "Не удалось запустить сборщик.")?;
        start.connect(child.into()).map_err(message)
    }

    fn message(error: ProbeError) -> String {
        error.to_string()
    }

    fn show(metric: Metric, value: Option<f64>, status: ReadingStatus) {
        let unit = match metric.unit() {
            Unit::DegC => "°C",
            Unit::Rpm => "об/мин",
            Unit::Mhz => "МГц",
            Unit::Watts => "Вт",
            Unit::Volts => "В",
            Unit::Percent => "%",
            Unit::Bytes => "байт",
            Unit::OpsPerS => "оп/с",
        };
        let number = value.map_or_else(|| "—".into(), |v| format!("{v:.1}"));
        println!(
            "{} · {number} {unit} · {} · {}",
            metric.label(),
            metric.source(),
            status.label()
        );
    }

    fn show_batch(batch: SampleBatch) {
        for reading in batch.readings {
            if let Some(metric) = Metric::from_channel(&reading.channel) {
                show(metric, reading.value, reading.status);
            }
        }
    }

    fn observe(mut client: Option<ProbeClient>) -> Result<(), String> {
        let now = Timestamp {
            utc: SystemTime::now().into(),
            monotonic_ms: 0,
        };
        let mut session = Session::start(Uuid::new_v4(), now, CollectionMode::Selected);
        let cpu = session
            .register_device("cpu", "Процессор")
            .map_err(|e| e.to_string())?;
        let memory = session
            .register_device("memory", "Оперативная память")
            .map_err(|e| e.to_string())?;
        // Без инвентаризации PnP показываем GPU отдельно, не назначая им фиктивные ID отчёта.
        let mut sensors = NativeSensors::discover(cpu.clone(), memory, &[]);
        let start = Instant::now();
        for index in 0..3 {
            std::thread::sleep(
                (start + Duration::from_secs(index)).saturating_duration_since(Instant::now()),
            );
            println!("Замер {}", index + 1);
            show_batch(sensors.read().map_err(message)?);
            match sensors.adapters() {
                Ok([]) => println!("Аппаратных видеоадаптеров не обнаружено"),
                Ok(gpus) => {
                    for (n, gpu) in gpus.iter().enumerate() {
                        if !matches!(gpu.binding, Match::Unique(_)) {
                            println!("Видеоадаптер {} · Источник не сопоставлен", n + 1);
                            for o in gpu.observations {
                                show(o.metric, o.value, o.status);
                            }
                        }
                    }
                }
                Err(error) => println!("Видеоадаптеры · {error}"),
            }
            if let Some(host) = client.as_mut() {
                match host.for_cpu(&cpu).read() {
                    Ok(batch) => show_batch(batch),
                    Err(error) => {
                        eprintln!("Сборщик · {error}");
                        client = None;
                    }
                }
            }
        }
        if let Some(host) = client {
            host.stop().map_err(message)?;
        }
        Ok(())
    }

    pub fn run() -> Result<(), String> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        match args.as_slice() {
            [mode, path] if mode == "--handshake" => {
                launch(Path::new(path))?.stop().map_err(message)?;
                println!("Канал подтверждён, сборщик завершён. Оборудование не опрашивалось.");
                Ok(())
            }
            [] => observe(None),
            [mode, path] if mode == "--probe" => {
                let client = launch(Path::new(path))
                    .map_err(|error| eprintln!("Сборщик · {error}"))
                    .ok();
                observe(client)
            }
            _ => Err(
                "Запуск — read_sensors [--handshake|--probe <полный путь к ProbeHost.exe>]".into(),
            ),
        }
    }
}

#[cfg(any(test, windows))]
fn allowed_context(elevated: bool, admin: bool) -> bool {
    !elevated && !admin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trial_refuses_admin_group_even_without_elevation_flag() {
        assert!(allowed_context(false, false));
        assert!(!allowed_context(false, true));
        assert!(!allowed_context(true, false));
        assert!(!allowed_context(true, true));
    }
}
