//! Поток окна никогда не ждёт выхода поставщика. Даже если системный вызов
//! завис, повторные попытки не должны создавать неограниченное число потоков.
use crate::{
    CheckId::*,
    checks::{Failure, Request, Task, Update, media::Publisher},
};
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct Worker;
impl Drop for Worker {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn execute(request: &Request, sink: &Publisher) -> Result<Update, Failure> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|_| Failure::Error)?;
    let _apartment = Apartment;
    if sink.closed() {
        return Err(Failure::Invalidated);
    }
    match request.task {
        Task::Enumerate(AudioLeft | AudioRight | MicrophoneLevel)
        | Task::Play(_)
        | Task::VerifyOutput
        | Task::Microphone => super::audio::run(request, sink),
        Task::Enumerate(CameraPreview) | Task::Camera => super::camera::run(request, sink),
        Task::Enumerate(EthernetLink | WifiConnection | BluetoothConnection)
        | Task::Ethernet
        | Task::Wifi
        | Task::Exchange(_) => super::network::run(request, sink),
        _ => Err(Failure::Unsupported),
    }
}

pub(crate) fn spawn(request: Request, publisher: Publisher) {
    if ACTIVE
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 8).then_some(n + 1)
        })
        .is_err()
    {
        publisher.publish(Update::Failed(Failure::Busy));
        return;
    }
    let worker = Worker;
    let sink = publisher.clone();
    if std::thread::Builder::new()
        .name("mwdiag-check".into())
        .spawn(move || {
            let _worker = worker;
            sink.publish(execute(&request, &sink).unwrap_or_else(Update::Failed));
        })
        .is_err()
    {
        publisher.publish(Update::Failed(Failure::Error));
    }
}
