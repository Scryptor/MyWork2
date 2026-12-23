//! Канал ProbeHost и независимые источники Windows без повышения прав.
use super::pipe::Pipe;
use crate::{DeviceId, Uuid, telemetry::*};
use std::{
    os::windows::io::{AsRawHandle, OwnedHandle},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{GetExitCodeProcess, WaitForSingleObject},
};

pub(super) const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

/// Подготовка канала не запускает сборщик и не обращается к датчикам.
pub struct ProbeLaunch {
    pub(super) session: Uuid,
    pipe: Pipe,
}

impl ProbeLaunch {
    pub fn new() -> Result<Self, ProbeError> {
        let session = Uuid::new_v4();
        Ok(Self {
            session,
            pipe: Pipe::new(session)?,
        })
    }

    pub fn arguments(&self) -> [String; 2] {
        [self.session.to_string(), std::process::id().to_string()]
    }

    /// Вызывающая сторона проверяет пакет и запускает именно проверенный ProbeHost.
    /// Принимаем исходный дескриптор процесса, не PID из сообщения.
    pub fn connect(self, process: OwnedHandle) -> Result<ProbeClient, ProbeError> {
        self.pipe
            .connect(&process, Instant::now() + Duration::from_secs(8))?;
        self.first_command(process)
    }

    /// Повторное чтение с USB и сборка защищённой копии предшествуют подключению.
    /// Ожидание идёт вне окна. Срок ответа на команду остаётся прежним.
    pub(super) fn connect_bootstrap(self, process: OwnedHandle) -> Result<ProbeClient, ProbeError> {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        self.pipe.connect(&process, deadline)?;
        self.pipe.wait_ready(deadline)?;
        self.first_command(process)
    }

    fn first_command(self, process: OwnedHandle) -> Result<ProbeClient, ProbeError> {
        let mut client = ProbeClient {
            pipe: Some(self.pipe),
            process,
            package: Vec::new(),
            session: self.session,
            seq: 0,
            origin: Instant::now(),
            tracker: SampleTracker::new(self.session),
        };
        client.request(Command::Capabilities, None)?;
        Ok(client)
    }
}

pub struct ProbeClient {
    pipe: Option<Pipe>,
    process: OwnedHandle,
    package: Vec<std::fs::File>,
    session: Uuid,
    seq: u64,
    origin: Instant,
    tracker: SampleTracker,
}

impl ProbeClient {
    /// Блокировки остаются у канала до его закрытия, включая ленивую загрузку DLL.
    pub(super) fn hold_package(&mut self, files: Vec<std::fs::File>) {
        self.package = files;
    }

    /// Окно назначает DeviceId только после того, как установлен конкретный процессор.
    pub fn for_cpu<'a>(&'a mut self, cpu: &'a DeviceId) -> CpuSource<'a> {
        CpuSource { client: self, cpu }
    }

    fn request(
        &mut self,
        command: Command,
        cpu: Option<&DeviceId>,
    ) -> Result<SampleBatch, ProbeError> {
        // При любом отказе закрыть канал, чтобы поздний ответ не стал началом следующего.
        let pipe = self.pipe.take().ok_or(ProbeError::Disconnected)?;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(RESPONSE_TIMEOUT_MS);
        self.seq = self.seq.checked_add(1).ok_or(ProbeError::Invalid)?;
        let request = encode_command(self.session, self.seq, command)?;
        let bytes = pipe.exchange(&request, deadline)?;
        let mut batch = decode_response(&bytes, self.session, self.seq, command, cpu)?;
        let end = Instant::now();
        if end > deadline {
            return Err(ProbeError::Timeout);
        }
        // Верхняя оценка включает дробную часть миллисекунды на границе округления.
        for r in &mut batch.readings {
            r.age_ms = r.age_ms.map(|age| age.saturating_add(1));
        }
        let response = self.tracker.accept(
            batch,
            start.duration_since(self.origin).as_millis() as u64,
            end.duration_since(self.origin).as_millis() as u64,
        )?;
        self.pipe = Some(pipe);
        Ok(response)
    }

    pub fn stop(mut self) -> Result<(), ProbeError> {
        self.request(Command::Stop, None)?;
        self.pipe.take();
        // Ответ stop предшествует закрытию источников. Ошибка при закрытии
        // проявится только в коде завершения этого же процесса.
        let process = self.process.as_raw_handle();
        match unsafe { WaitForSingleObject(process, RESPONSE_TIMEOUT_MS as u32) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                if unsafe { GetExitCodeProcess(process, &mut code) } != 0 && code == 0 {
                    Ok(())
                } else {
                    Err(ProbeError::Shutdown)
                }
            }
            WAIT_TIMEOUT => Err(ProbeError::Timeout),
            _ => Err(ProbeError::Shutdown),
        }
    }
}

pub struct CpuSource<'a> {
    client: &'a mut ProbeClient,
    cpu: &'a DeviceId,
}

impl SensorSource for CpuSource<'_> {
    fn read(&mut self) -> Result<SampleBatch, ProbeError> {
        self.client.request(Command::Read, Some(self.cpu))
    }
}

pub use super::native::{LiveAdapter, NativeSensors, enumerate_adapters};

impl ProbeClient {
    /// Та же последовательность сообщений, что и при наблюдении CPU.
    /// При отказе сохраняем уже принятые страницы и закрываем соединение.
    pub fn inventory(&mut self, deadline: Instant) -> [Result<bool, crate::MissingReason>; 3] {
        let mut pages = [Err(crate::MissingReason::Error); 3];
        for field in ProtectedField::ALL {
            match self.page(field, deadline) {
                Ok(value) => pages[field as usize] = value,
                Err(ProbeError::Timeout) => {
                    pages[field as usize..].fill(Err(crate::MissingReason::Timeout));
                    break;
                }
                Err(_) => break,
            }
        }
        pages
    }

    fn page(
        &mut self,
        field: ProtectedField,
        deadline: Instant,
    ) -> Result<Result<bool, crate::MissingReason>, ProbeError> {
        let pipe = self.pipe.take().ok_or(ProbeError::Disconnected)?;
        let deadline = deadline.min(Instant::now() + Duration::from_millis(RESPONSE_TIMEOUT_MS));
        self.seq = self.seq.checked_add(1).ok_or(ProbeError::Invalid)?;
        let request = encode_inventory_page(self.session, self.seq, field)?;
        let bytes = pipe.exchange(&request, deadline)?;
        let page = decode_inventory_page(&bytes, self.session, self.seq, field)?;
        if Instant::now() > deadline {
            return Err(ProbeError::Timeout);
        }
        self.pipe = Some(pipe);
        Ok(page)
    }
}

use crate::checks::disk::{
    DiskCode, DiskCommand, DiskError, DiskOperation, DiskResult, DiskTarget, disk_list,
};
use std::sync::atomic::{AtomicBool, Ordering};

impl ProbeClient {
    fn disk_request<T>(
        &mut self,
        command: DiskCommand,
        decode: impl FnOnce(Uuid, u64, &[u8]) -> Result<T, ProbeError>,
    ) -> Result<T, ProbeError> {
        let pipe = self.pipe.take().ok_or(ProbeError::Disconnected)?;
        let deadline = Instant::now() + Duration::from_millis(RESPONSE_TIMEOUT_MS);
        self.seq = self.seq.checked_add(1).ok_or(ProbeError::Invalid)?;
        let request = command.encode(self.session, self.seq)?;
        let bytes = pipe.exchange(&request, deadline)?;
        let result = decode(self.session, self.seq, &bytes)?;
        if Instant::now() > deadline {
            return Err(ProbeError::Timeout);
        }
        self.pipe = Some(pipe);
        Ok(result)
    }

    pub(crate) fn list_disks(&mut self) -> Result<Vec<DiskTarget>, DiskError> {
        self.disk_request(DiskCommand::List, disk_list)
            .map_err(|_| DiskError::Disconnected)
    }

    pub(crate) fn read_disk(
        &mut self,
        id: Uuid,
        cancel: &AtomicBool,
        mut progress: impl FnMut(DiskResult),
    ) -> Result<DiskResult, DiskError> {
        let start = Instant::now();
        let mut operation = DiskOperation::new(id);
        while let Ok(command) = operation.next(
            cancel.load(Ordering::Acquire),
            start.elapsed().as_millis() as u64,
        ) {
            let Some(command) = command else {
                return Ok(operation.result().unwrap_or(DiskResult {
                    id,
                    code: DiskCode::Cancelled,
                    bytes: 0,
                    duration_ms: 0,
                }));
            };
            let Ok(reply) = self.disk_request(command, |session, seq, bytes| {
                command.result(session, seq, bytes)
            }) else {
                break;
            };
            if operation.update(reply).is_err() {
                break;
            }
            if reply.code == DiskCode::Running {
                progress(reply);
                std::thread::sleep(Duration::from_millis(40));
            }
        }
        // Разрыв канала прерывает и сборщик. При неизвестной судьбе
        // незавершённого запроса нельзя выдавать разрешение на новую работу.
        self.pipe.take();
        if self.wait_disk_shutdown(RESPONSE_TIMEOUT_MS as u32) {
            Err(DiskError::Disconnected)
        } else {
            Err(DiskError::Unconfirmed)
        }
    }

    /// После разрыва канала ждём именно исходный процесс, даже если его
    /// номер уже выдан другому сборщику. Вызывать только в потоке чтения.
    pub(crate) fn wait_disk_shutdown(&self, timeout_ms: u32) -> bool {
        self.pipe.is_none()
            && unsafe { WaitForSingleObject(self.process.as_raw_handle(), timeout_ms) }
                == WAIT_OBJECT_0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::io::FromRawHandle, ptr::null};
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};

    #[test]
    fn disk_timeout_keeps_waiting_on_the_original_handle_until_it_is_signalled() {
        // Имитируем сигнал завершения событием, не запуская сборщик.
        let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
        assert!(!raw.is_null());
        let event = unsafe { OwnedHandle::from_raw_handle(raw) };
        let session = Uuid::new_v4();
        let client = ProbeClient {
            pipe: None,
            process: event.try_clone().unwrap(),
            package: vec![],
            session,
            seq: 0,
            origin: Instant::now(),
            tracker: SampleTracker::new(session),
        };
        assert!(!client.wait_disk_shutdown(0));
        let waiting = std::thread::spawn(move || client.wait_disk_shutdown(INFINITE));
        assert_ne!(unsafe { SetEvent(raw) }, 0);
        assert!(waiting.join().unwrap());
    }
}
