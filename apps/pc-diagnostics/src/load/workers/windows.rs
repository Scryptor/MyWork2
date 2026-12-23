use super::*;
use crate::{
    Power,
    telemetry::{Adapter, PciAddress},
    win::{
        elevation,
        job::{Child, Job, Mailbox, Slot, monotonic_ms},
        monitor, native,
    },
};
use std::{
    sync::atomic::{
        AtomicBool,
        Ordering::{AcqRel, Acquire, Release},
    },
    thread,
    time::{Duration, Instant},
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
struct Owner;
impl Drop for Owner {
    fn drop(&mut self) {
        ACTIVE.store(false, Release);
    }
}

pub(super) fn start(run: ApprovedRun) -> Result<Workers, LaunchError> {
    let origin = run.origin.ok_or(LaunchError::Revoked)?;
    if run.controls.is_none() {
        return Err(LaunchError::Revoked);
    }
    let clock = move || origin.elapsed().as_millis() as u64;
    let absolute = monotonic_ms();
    if absolute == u64::MAX
        || clock().saturating_sub(run.approved_ms()) >= LEASE_MS
        || run.profile().algorithm != ALGORITHM
    {
        return Err(LaunchError::Revoked);
    }
    let offset = absolute.checked_sub(clock()).ok_or(LaunchError::Revoked)?;
    ACTIVE
        .compare_exchange(false, true, AcqRel, Acquire)
        .map_err(|_| LaunchError::Busy)?;
    let owner = Owner;
    let power = run.power();
    let adapter = run.adapter();
    Workers::launch_with(run, clock, move || {
        if !elevation::user_context() {
            return Err(LaunchError::Component);
        }
        let files = elevation::worker_files(None).ok_or(LaunchError::Component)?;
        Ok(WindowsFleet {
            job: Some(Job::new()?),
            failed: None,
            children: vec![],
            files,
            _owner: owner,
            power,
            adapter,
            offset,
            cancelled: false,
            last_power: None,
        })
    })
}

struct WindowsFleet {
    job: Option<Job>,
    failed: Option<std::os::windows::io::OwnedHandle>,
    children: Vec<Child>,
    files: elevation::WorkerFiles,
    _owner: Owner,
    power: Power,
    adapter: Option<Adapter>,
    offset: u64,
    cancelled: bool,
    last_power: Option<Instant>,
}

fn encode_power(power: Power) -> u32 {
    match power {
        Power::Ac => 1,
        Power::Battery => 2,
        Power::Unknown => 0,
    }
}

fn encode_adapter(slot: &Slot, gpu: Adapter) {
    for (field, v) in slot.adapter.iter().zip([
        gpu.luid,
        u64::from(gpu.vendor_id),
        u64::from(gpu.device_id),
        gpu.subsystem_id.map_or(u64::MAX, u64::from),
        gpu.location.map_or(u64::MAX, PciAddress::encoded),
    ]) {
        field.store(v, Release);
    }
}

fn decode_adapter(slot: &Slot) -> Result<Adapter, LaunchError> {
    let [luid, vendor, device, subsystem, pci] = slot.adapter.each_ref().map(|n| n.load(Acquire));
    if luid == 0 || pci > 65535 || vendor > 65535 || device > 65535 {
        return Err(LaunchError::Device);
    }
    Ok(Adapter {
        luid,
        vendor_id: vendor as u32,
        device_id: device as u32,
        subsystem_id: u32::try_from(subsystem).ok(),
        location: PciAddress::new((pci >> 8) as u32, (pci >> 3 & 31) as u32, (pci & 7) as u32),
    })
}

impl Fleet for WindowsFleet {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError> {
        if !self.cancelled
            && self
                .last_power
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
        {
            if monitor::power() != self.power {
                return Err(LaunchError::Power);
            }
            self.last_power = Some(Instant::now());
        }
        if self.children.is_empty() && !self.cancelled {
            for stat in stats.iter() {
                let child = self
                    .job
                    .as_ref()
                    .unwrap()
                    .spawn(&self.files.worker, "", |slot| {
                        let code = match stat.work {
                            Workload::Cpu => 1,
                            Workload::Memory => 2,
                            Workload::Gpu => 3,
                        };
                        slot.work.store(code, Release);
                        slot.power.store(encode_power(self.power), Release);
                        if let Some(adapter) = self.adapter.filter(|_| stat.work == Workload::Gpu) {
                            encode_adapter(slot, adapter);
                        }
                    })?;
                self.children.push(child);
            }
        }
        let mut ready = true;
        let mut failure = None;
        for (child, stat) in self.children.iter().zip(stats) {
            let unexpected = child.exited() && (!self.cancelled || !child.completed());
            let slot = child.slot();
            ready &= slot.ready.load(Acquire);
            let start = slot.started.load(Acquire);
            if start != 0 {
                stat.started_ms
                    .get_or_insert(start.saturating_sub(self.offset).min(now));
                stat.threads = slot.threads.load(Acquire);
                stat.allocated = slot.allocated.load(Acquire);
                stat.tested = slot.tested.load(Acquire);
                stat.verified = slot.verified.load(Acquire);
            }
            stat.error = match slot.error.load(Acquire) {
                0 => None,
                1 => Some(LaunchError::Calculation),
                2 => Some(LaunchError::Device),
                3 => Some(LaunchError::Memory),
                4 => Some(LaunchError::Power),
                _ => Some(LaunchError::Worker),
            };
            if unexpected && stat.error.is_none() {
                stat.error = Some(LaunchError::Worker);
            }
            if stat.error.is_some() {
                failure = stat.error;
            }
        }
        failure.map_or(Ok(ready), Err)
    }
    fn issue(&mut self, deadline: u64) {
        let until = self.offset.saturating_add(deadline);
        for child in &self.children {
            child.slot().deadline.store(until, Release);
        }
    }
    fn cancel(&mut self) {
        self.cancelled = true;
        for child in &self.children {
            child.cancel();
        }
    }
    fn reap(&mut self, force: bool) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject,
        };
        if self.failed.is_none() {
            self.failed = self.job.as_ref().and_then(Job::failed_process);
        }
        if force {
            self.job.take();
        }
        self.children.iter().all(Child::exited)
            && self.failed.as_ref().is_none_or(|p| unsafe {
                WaitForSingleObject(p.as_raw_handle(), 0) == WAIT_OBJECT_0
            })
    }
}

pub(super) fn worker() -> Result<(), LaunchError> {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    let mailbox = Mailbox::inherited()?;
    let slot = mailbox.slot();
    if !elevation::user_context()
        || unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0
    {
        return Err(LaunchError::Component);
    }
    let _files =
        elevation::worker_files(Some(slot.owner.load(Acquire))).ok_or(LaunchError::Component)?;
    slot.ready.store(true, Release);
    let mut permit = Permit::default();
    while !slot.permits(&mut permit) {
        if permit.ended() || slot.cancelled.load(Acquire) {
            slot.finished.store(true, Release);
            return Ok(());
        }
        thread::sleep(Duration::from_millis(5));
    }
    let work = slot.work.load(Acquire);
    let power = slot.power.load(Acquire);
    let result = if power == 0 || encode_power(monitor::power()) != power {
        Err(LaunchError::Power)
    } else if (work == 1 || work == 2) && !native::one_processor() {
        // Без подтверждённого контроля каждого сокета нельзя нагрузить
        // даже одну только ОЗУ на многопроцессорной машине.
        Err(LaunchError::Device)
    } else {
        match work {
            1 => crate::load::cpu::run(slot, permit),
            2 => crate::load::memory::run(slot, permit),
            3 => crate::load::gpu::run(slot, permit, decode_adapter(slot)?),
            _ => Err(LaunchError::Worker),
        }
    };
    // Штатный отзыв завершает работу только после возврата из ядра,
    // освобождения его ресурсов и выхода всех его потоков.
    if matches!(result, Ok(()) | Err(LaunchError::Revoked)) {
        slot.finished.store(true, Release);
        return Ok(());
    }
    if let Err(error) = result {
        slot.error.store(
            match error {
                LaunchError::Calculation => 1,
                LaunchError::Device => 2,
                LaunchError::Memory => 3,
                LaunchError::Power => 4,
                _ => 5,
            },
            Release,
        );
    }
    result
}
