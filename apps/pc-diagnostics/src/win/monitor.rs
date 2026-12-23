//! Один ограниченный запрос в секунду. Задержка поставщика WMI, драйвера
//! или вспомогательного процесса не блокирует окно и остальные источники.
use super::{native, pnp, sensors::ProbeClient};
use crate::{
    telemetry::*,
    ui::{ChartFrame, SensorGroup, UiEvent},
    *,
};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    Power::*,
    Threading::{GetActiveProcessorCount, GetActiveProcessorGroupCount},
};

pub(crate) fn power() -> Power {
    let mut data = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut data) } == 0 {
        return Power::Unknown;
    }
    match data.ACLineStatus {
        1 => Power::Ac,
        0 => Power::Battery,
        _ => Power::Unknown,
    }
}

fn frequency() -> Observation {
    let metric = Metric::CpuMeanFrequency;
    let count = unsafe { GetActiveProcessorCount(0) } as usize;
    if !(1..=64).contains(&count) || unsafe { GetActiveProcessorGroupCount() } != 1 {
        return metric.unavailable(ReadingStatus::Unsupported);
    }
    let mut values = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            std::ptr::null(),
            0,
            values.as_mut_ptr().cast(),
            std::mem::size_of_val(&values[..]) as u32,
        )
    };
    if status != 0
        || values
            .iter()
            .enumerate()
            .any(|(i, p)| p.Number != i as u32 || p.CurrentMhz == 0 || p.CurrentMhz > 100_000)
    {
        return metric.unavailable(ReadingStatus::Unsupported);
    }
    metric.display(values.iter().map(|p| f64::from(p.CurrentMhz)).sum::<f64>() / count as f64)
}

fn usage(previous: &mut Option<CpuTimes>) -> Observation {
    match native::cpu_times() {
        Ok(current) => match previous.replace(current) {
            Some(old) => current.usage_since(old).map_or_else(
                || Metric::CpuUsage.unavailable(ReadingStatus::Error),
                |v| Metric::CpuUsage.display(v),
            ),
            None => Metric::CpuUsage.unavailable(ReadingStatus::WarmingUp),
        },
        Err(status) => {
            *previous = None;
            Metric::CpuUsage.unavailable(status)
        }
    }
}

#[derive(Default)]
struct GraphicsFrame {
    groups: Vec<SensorGroup>,
    complete: bool,
}

fn graphic_groups(deadline: Instant, session: Uuid, counters: &GraphicsCounters) -> GraphicsFrame {
    let enumerated = pnp::display_devices(deadline);
    let mut complete = enumerated.is_ok();
    let mut nodes = enumerated.unwrap_or_default();
    let devices: Vec<_> = nodes
        .iter_mut()
        .enumerate()
        .map(|(i, d)| {
            // Временные ID нужны только для взаимно однозначного сопоставления.
            d.device.id = DeviceId::local(session, i);
            d.device.clone()
        })
        .collect();
    let enumerated = native::enumerate_adapters();
    complete &= enumerated.is_ok();
    let adapters = enumerated.unwrap_or_default();
    let matches = bind_adapters(&adapters, &devices);
    let mut groups = Vec::new();
    for (i, (a, binding)) in adapters.into_iter().zip(matches).enumerate() {
        if Instant::now() >= deadline {
            complete = false;
            break;
        }
        let found = nodes
            .iter()
            .find(|d| matches!(&binding,Match::Unique(id) if *id==d.device.id));
        let item = found.cloned().unwrap_or_else(|| {
            FoundDevice::new(
                &format!("dxgi:{}", a.luid),
                "gpu",
                &format!("GPU №{} · источник не сопоставлен", i + 1),
            )
        });
        let observations = native::gpu_observations(a, counters);
        groups.push(SensorGroup {
            device: item,
            observations,
            mapped: found.is_some(),
            adapter: Some(a),
        });
    }
    for node in nodes {
        if !groups.iter().any(|g| g.device.key == node.key) {
            let mut item = SensorGroup::new(
                node,
                GPU_METRICS
                    .map(|m| m.unavailable(ReadingStatus::Ambiguous))
                    .to_vec(),
            );
            item.mapped = false;
            groups.push(item);
        }
    }
    GraphicsFrame { groups, complete }
}

// Один владелец источника. У каждой попытки свой почтовый ящик.
// При зависании вызова не плодим потоки, поздний результат не попадёт
// в следующий опрос, даже если его температура выглядит правдоподобно.
struct Task<Q, T> {
    sender: SyncSender<(Instant, Q, SyncSender<T>)>,
}

impl<Q: Send + 'static, T: Send + 'static> Task<Q, T> {
    fn new(mut job: impl FnMut(Instant, Q) -> T + Send + 'static) -> Self {
        Self::with_state(|| (), move |_, deadline, input| job(deadline, input))
    }
    fn with_state<S>(
        initialize: impl FnOnce() -> S + Send + 'static,
        mut job: impl FnMut(&mut S, Instant, Q) -> T + Send + 'static,
    ) -> Self {
        let (sender, rx) = mpsc::sync_channel::<(Instant, Q, SyncSender<T>)>(1);
        let _ = thread::Builder::new()
            .name("pc-read".into())
            .spawn(move || {
                let mut state = initialize();
                for (deadline, input, tx) in rx {
                    if Instant::now() >= deadline {
                        continue;
                    }
                    let value = job(&mut state, deadline, input);
                    if Instant::now() <= deadline {
                        let _ = tx.try_send(value);
                    }
                }
            });
        Self { sender }
    }
    fn request(&self, deadline: Instant, input: Q) -> Receiver<T> {
        let (tx, rx) = mpsc::sync_channel(1);
        let _ = self.sender.try_send((deadline, input, tx));
        rx
    }
}

fn result<T>(rx: Receiver<T>, deadline: Instant) -> Option<T> {
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
}

type Probe = Arc<Mutex<ProbeClient>>;
struct Request {
    report_id: Uuid,
    at_ms: u64,
    started: Instant,
    client: Option<Probe>,
}

fn collect(rx: Receiver<Request>, tx: SyncSender<(ChartFrame, bool)>) {
    let counters = Task::with_state(super::counters::Query::new, |query, _, ()| {
        query.as_mut().map(|q| q.sample()).unwrap_or_default()
    });
    let graphics = Task::new(|deadline, (id, rx)| {
        let readings = result(
            rx,
            deadline.min(Instant::now() + Duration::from_millis(180)),
        )
        .unwrap_or_default();
        graphic_groups(deadline, id, &readings)
    });
    let thermal = Task::new(|deadline, ()| {
        native::read_cpu_temperature(deadline)
            .unwrap_or_else(|s| Metric::WmiCpuTemperature.unavailable(s))
    });
    let storage = Task::new(|deadline, ()| super::storage::temperature_groups(deadline));
    let extended = Task::new(|_, (client, report_id): (Option<Probe>, Uuid)| {
        let client = client?;
        let mut probe = client.try_lock().ok()?;
        let cpu = DeviceId::local(report_id, 0);
        probe
            .for_cpu(&cpu)
            .read()
            .ok()?
            .readings
            .into_iter()
            .find_map(|r| {
                let metric = Metric::from_channel(&r.channel)?;
                (metric != Metric::CpuMeanFrequency).then_some(Observation {
                    metric,
                    value: r.value,
                    status: r.status,
                })
            })
    });
    let mut previous = None;
    let mut last = None;
    for request in rx {
        let Request {
            report_id,
            at_ms,
            started,
            client,
        } = request;
        let deadline = started + Duration::from_millis(650);
        if deadline <= Instant::now() {
            continue;
        }
        if last.is_none_or(|(id, ms)| id != report_id || at_ms.saturating_sub(ms) > 1700) {
            previous = None;
        }
        last = Some((report_id, at_ms));
        let counters = counters.request(deadline, ());
        let graphics = graphics.request(deadline, (report_id, counters));
        let thermal = thermal.request(deadline, ());
        let storage = storage.request(deadline, ());
        let extended = extended.request(deadline, (client, report_id));
        let mut cpu = vec![usage(&mut previous), frequency()];
        let ram = native::memory();
        let supply = power();
        cpu.push(
            result(thermal, deadline)
                .unwrap_or_else(|| Metric::WmiCpuTemperature.unavailable(ReadingStatus::Timeout)),
        );
        if let Some(Some(extra)) = result(extended, deadline) {
            cpu.push(extra);
        }
        let mut groups = vec![
            SensorGroup::new(FoundDevice::new("cpu:aggregate", "cpu", "Процессор"), cpu),
            SensorGroup::new(
                FoundDevice::new("memory:physical", "memory", "Оперативная память"),
                ram.to_vec(),
            ),
        ];
        let graphics = result(graphics, deadline).unwrap_or_default();
        groups.extend(graphics.groups);
        groups.extend(result(storage, deadline).unwrap_or_default());
        if started.elapsed() < Duration::from_secs(1) {
            let _ = tx.try_send((
                ChartFrame {
                    report_id,
                    at_ms,
                    power: supply,
                    groups,
                },
                graphics.complete,
            ));
        }
    }
}

pub(crate) struct Monitor {
    requests: SyncSender<Request>,
    results: Receiver<(ChartFrame, bool)>,
    report: Option<Uuid>,
    next: u64,
}

impl Monitor {
    pub fn new() -> std::io::Result<Self> {
        let (requests, rx) = mpsc::sync_channel(1);
        let (tx, results) = mpsc::sync_channel(2);
        thread::Builder::new()
            .name("pc-monitor".into())
            .spawn(move || collect(rx, tx))?;
        Ok(Self {
            requests,
            results,
            report: None,
            next: 0,
        })
    }

    pub fn poll(&mut self, session: &Session, client: Option<Probe>) -> Option<UiEvent> {
        let now = session.elapsed_ms();
        let report_id = session.view().report_id;
        if self.report != Some(report_id) {
            self.report = Some(report_id);
            self.next = now;
        }
        if now >= self.next {
            self.next += ((now - self.next) / 1000 + 1) * 1000;
            let _ = self.requests.try_send(Request {
                report_id,
                at_ms: now,
                started: Instant::now(),
                client,
            });
        }
        self.results
            .try_iter()
            .filter(|(f, _)| f.report_id == report_id && now.saturating_sub(f.at_ms) < 1000)
            .last()
            .map(|(frame, complete)| {
                if complete {
                    UiEvent::Readings(frame)
                } else {
                    UiEvent::PartialReadings(frame)
                }
            })
    }
}

/// Повторная проверка не использует кэш наблюдения. Выполняется только после
/// подтверждения мастера. Здесь подключаются допущенные по стендам поставщики.
pub(crate) fn check_load(
    plan: &crate::ui::LoadPlan,
) -> Result<crate::ui::CheckedLoad, crate::load::Refusal> {
    use crate::load::{Refusal, memory_budget};
    if plan.power == Power::Unknown || plan.power != power() {
        return Err(Refusal::Power);
    }
    let memory = plan.request.requested.contains(&Workload::Memory);
    if memory {
        let available = native::memory()
            .into_iter()
            .find(|o| o.metric == Metric::MemoryAvailable)
            .and_then(|o| o.value);
        if available.and_then(|n| memory_budget(n as u64)).is_none() {
            return Err(Refusal::Memory);
        }
    }
    if (memory || plan.request.requested.contains(&Workload::Cpu))
        && (!native::one_processor()
            || plan
                .devices
                .iter()
                .filter(|d| d.kind == "cpu" && d.present == Some(true))
                .count()
                != 1)
    {
        return Err(Refusal::Mapping);
    }
    let adapters = if let Some(expected) = plan.adapter {
        let list = native::enumerate_adapters().map_err(|_| Refusal::Device)?;
        let mut nodes = pnp::display_devices(Instant::now() + Duration::from_secs(2))
            .map_err(|_| Refusal::Device)?;
        let key = plan.gpu_key.as_ref().ok_or(Refusal::Mapping)?;
        let target = plan
            .devices
            .iter()
            .find(|d| d.kind == "gpu" && plan.request.targets.contains(&d.id))
            .ok_or(Refusal::Device)?;
        if !crate::load::gpu::same_device(key, target, expected, &mut nodes, &list) {
            return Err(Refusal::Mapping);
        }
        list
    } else {
        vec![]
    };
    certified_source(plan, adapters)
}

// Ни один доступный графику источник ещё не подтверждает одновременно
// физическое время измерения, точную цель и рабочую температурную границу.
// Для включения нужен сам источник выдачи ControlSample со своей очередью,
// независимой от рисования и таймера окна. Значения из ChartFrame не подходят.
fn certified_source(
    _plan: &crate::ui::LoadPlan,
    _adapters: Vec<Adapter>,
) -> Result<crate::ui::CheckedLoad, crate::load::Refusal> {
    Err(crate::load::Refusal::Rule)
}
