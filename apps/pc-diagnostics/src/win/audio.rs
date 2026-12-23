//! WASAPI в общем режиме. Endpoint выбран явно. Системные параметры и
//! громкость приложения только читаем. Все COM-интерфейсы живут на одном потоке.
use crate::{
    CheckId, MAX_DEVICES,
    checks::{Failure, Request, Source, Task, Update, media::*},
};
use std::{
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::{PKEY_Device_FriendlyName, PKEY_Device_InstanceId},
        Foundation::{E_ACCESSDENIED, PROPERTYKEY},
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        System::{
            Com::{StructuredStorage::PropVariantClear, *},
            Variant::VT_LPWSTR,
        },
    },
    core::{Error, GUID, PCWSTR},
};

fn status(error: Error) -> Failure {
    match error.code() {
        E_ACCESSDENIED => Failure::Denied,
        AUDCLNT_E_DEVICE_IN_USE => Failure::Busy,
        AUDCLNT_E_SERVICE_NOT_RUNNING => Failure::Service,
        AUDCLNT_E_DEVICE_INVALIDATED | AUDCLNT_E_RESOURCES_INVALIDATED => Failure::Invalidated,
        AUDCLNT_E_UNSUPPORTED_FORMAT => Failure::Unsupported,
        _ => Failure::Error,
    }
}

fn property(device: &IMMDevice, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut value = store.GetValue(key).ok()?;
        let data = &value.Anonymous.Anonymous;
        let result = if data.vt == VT_LPWSTR && !data.Anonymous.pwszVal.is_null() {
            data.Anonymous
                .pwszVal
                .to_string()
                .ok()
                .filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let _ = PropVariantClear(&mut value);
        result
    }
}
fn endpoint_id(device: &IMMDevice) -> Result<String, Failure> {
    unsafe {
        let ptr = device.GetId().map_err(status)?;
        if ptr.is_null() {
            return Err(Failure::Error);
        }
        let text = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        text.map_err(|_| Failure::Error)
    }
}

fn enumerate(list: &IMMDeviceEnumerator, id: CheckId) -> Result<Update, Failure> {
    let flow = if id == CheckId::MicrophoneLevel {
        eCapture
    } else {
        eRender
    };
    let devices = unsafe { list.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }.map_err(status)?;
    let count = unsafe { devices.GetCount() }.map_err(status)?;
    if count > MAX_DEVICES as u32 {
        return Err(Failure::Error);
    }
    let default = if flow == eRender {
        primary(list, flow)
    } else {
        None
    };
    let mut rows = vec![];
    for index in 0..count {
        let device = unsafe { devices.Item(index) }.map_err(status)?;
        let route = endpoint_id(&device)?;
        let instance = property(&device, &PKEY_Device_InstanceId)
            .unwrap_or_else(|| format!("MMDEVAPI\\{route}"));
        let name = property(&device, &PKEY_Device_FriendlyName).unwrap_or_default();
        let mut source = Source::new(id, &instance, route, name);
        source.render_default = default.clone();
        rows.push(source);
    }
    Ok(Update::Sources(rows))
}

// Указатель возвращён IAudioClient::GetMixFormat и действителен до CoTaskMemFree.
unsafe fn parse_mix(raw: *const WAVEFORMATEX) -> Result<Mix, Failure> {
    let f = unsafe { raw.as_ref() }.ok_or(Failure::Unsupported)?;
    let (tag, mask, valid) = match f.wFormatTag {
        0xfffe if f.cbSize >= 22 => {
            let ext = unsafe { raw.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
            let subtype = ext.SubFormat;
            let tag = if subtype == GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71) {
                3
            } else if subtype == GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71) {
                1
            } else {
                return Err(Failure::Unsupported);
            };
            let valid = unsafe { ext.Samples.wValidBitsPerSample };
            (tag, Some(ext.dwChannelMask), valid)
        }
        tag => (tag, None, 0),
    };
    let format = match (tag, f.wBitsPerSample) {
        (1, 8) => Format::Pcm8,
        (1, 16) => Format::Pcm16,
        (1, 24) => Format::Pcm24,
        (1, 32) => Format::Pcm32,
        (3, 32) => Format::Float32,
        _ => return Err(Failure::Unsupported),
    };
    let mix = Mix::new(f.nChannels, f.nSamplesPerSec, format, mask)?.with_valid_bits(valid)?;
    if mix.frame_size() != usize::from(f.nBlockAlign)
        || f.nAvgBytesPerSec != mix.rate * mix.frame_size() as u32
    {
        return Err(Failure::Unsupported);
    }
    Ok(mix)
}

struct Stream {
    client: IAudioClient,
    mix: Mix,
    capacity: u32,
    device: IMMDevice,
    volume: Option<IAudioEndpointVolume>,
    session: Option<ISimpleAudioVolume>,
    primary: Option<String>,
    flow: EDataFlow,
    list: IMMDeviceEnumerator,
    checked: Instant,
}

fn primary(list: &IMMDeviceEnumerator, flow: EDataFlow) -> Option<String> {
    unsafe { list.GetDefaultAudioEndpoint(flow, eMultimedia) }
        .ok()
        .and_then(|d| endpoint_id(&d).ok())
}

fn verify_output(
    selected: &Source,
    route: &str,
    state: DEVICE_STATE,
    default: Option<&str>,
) -> Result<(), Failure> {
    if selected.route != route
        || state != DEVICE_STATE_ACTIVE
        || selected.render_default.as_deref() != default
    {
        return Err(Failure::Invalidated);
    }
    Ok(())
}

fn lookup(
    list: &IMMDeviceEnumerator,
    selected: &Source,
    flow: EDataFlow,
) -> Result<(IMMDevice, Option<String>), Failure> {
    let id: Vec<u16> = selected.route.encode_utf16().chain([0]).collect();
    unsafe {
        let device = list
            .GetDevice(PCWSTR(id.as_ptr()))
            .map_err(|_| Failure::Invalidated)?;
        let route = endpoint_id(&device)?;
        let state = device.GetState().map_err(status)?;
        let default = primary(list, flow);
        if flow == eRender {
            verify_output(selected, &route, state, default.as_deref())?;
        } else if route != selected.route || state != DEVICE_STATE_ACTIVE {
            return Err(Failure::Invalidated);
        }
        Ok((device, default))
    }
}

impl Stream {
    fn open(list: IMMDeviceEnumerator, source: &Source, flow: EDataFlow) -> Result<Self, Failure> {
        let (device, primary) = lookup(&list, source, flow)?;
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(status)?;
            let raw = client.GetMixFormat().map_err(status)?;
            let result = parse_mix(raw).and_then(|mix| {
                if flow == eRender {
                    mix.stereo()?;
                }
                // 30 мс в единицах по 100 нс. Частоту и конфигурацию не меняем.
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 300_000, 0, raw, None)
                    .map_err(status)?;
                Ok(mix)
            });
            CoTaskMemFree(Some(raw.cast()));
            let mix = result?;
            let capacity = client.GetBufferSize().map_err(status)?;
            if capacity == 0 || capacity > mix.rate {
                return Err(Failure::Unsupported);
            }
            let volume = device.Activate(CLSCTX_ALL, None).ok();
            let session = client.GetService().ok();
            Ok(Self {
                client,
                mix,
                capacity,
                device,
                volume,
                session,
                primary,
                flow,
                list,
                checked: Instant::now(),
            })
        }
    }
    fn muted(&self) -> Option<bool> {
        let endpoint = self.volume.as_ref().and_then(|v| unsafe {
            Some(v.GetMute().ok()?.as_bool() || v.GetMasterVolumeLevelScalar().ok()? <= 0.)
        });
        let app = self.session.as_ref().and_then(|v| unsafe {
            Some(v.GetMute().ok()?.as_bool() || v.GetMasterVolume().ok()? <= 0.)
        });
        if app == Some(true) {
            Some(true)
        } else {
            endpoint
        }
    }
    fn verify(&mut self) -> Result<(), Failure> {
        if self.checked.elapsed() < Duration::from_millis(45) {
            return Ok(());
        }
        self.checked = Instant::now();
        if unsafe { self.device.GetState() }.map_err(status)? != DEVICE_STATE_ACTIVE
            || self.primary != primary(&self.list, self.flow)
        {
            return Err(Failure::Invalidated);
        }
        if self.flow == eRender && self.muted() == Some(true) {
            return Err(Failure::Muted);
        }
        Ok(())
    }
    fn render(&mut self, side: Option<Side>, sink: &Publisher) -> Result<Update, Failure> {
        if self.muted() == Some(true) {
            return Err(Failure::Muted);
        }
        let output: IAudioRenderClient = unsafe { self.client.GetService() }.map_err(status)?;
        let n = self.mix.rate as usize * 4 / 5;
        let sequence = match side {
            Some(which) => &[Some(which)][..],
            None => &[Some(Side::Left), None, Some(Side::Right)][..],
        };
        let mut started = false;
        for &phase in sequence {
            let samples = phase.map_or_else(
                || vec![[0., 0.]; n / 2],
                |which| tone(which, n, self.mix.rate),
            );
            let mut cursor = 0;
            while cursor < samples.len() {
                if sink.closed() {
                    return Err(Failure::Invalidated);
                }
                self.verify()?;
                let queued = unsafe { self.client.GetCurrentPadding() }.map_err(status)?;
                let frames = self
                    .capacity
                    .saturating_sub(queued)
                    .min((samples.len() - cursor) as u32);
                if frames == 0 {
                    thread::sleep(Duration::from_millis(3));
                    continue;
                }
                let packet = &samples[cursor..cursor + frames as usize];
                let level = packet.iter().flatten().map(|n| n.abs()).fold(0., f32::max) * 100.;
                unsafe {
                    let data = output.GetBuffer(frames).map_err(status)?;
                    let result = if data.is_null() {
                        Err(Failure::Error)
                    } else {
                        self.mix.render(
                            packet,
                            std::slice::from_raw_parts_mut(
                                data,
                                frames as usize * self.mix.frame_size(),
                            ),
                        )
                    };
                    if result.is_err() || sink.closed() {
                        let _ = output.ReleaseBuffer(0, 0);
                        return Err(result.err().unwrap_or(Failure::Invalidated));
                    }
                    output.ReleaseBuffer(frames, 0).map_err(status)?;
                    if !started {
                        if sink.closed() {
                            return Err(Failure::Invalidated);
                        }
                        self.client.Start().map_err(status)?;
                        started = true;
                    }
                }
                sink.publish(Update::Playing {
                    side: phase,
                    peak: level,
                });
                cursor += frames as usize;
            }
        }
        while unsafe { self.client.GetCurrentPadding() }.map_err(status)? != 0 {
            if sink.closed() {
                return Err(Failure::Invalidated);
            }
            self.verify()?;
            thread::sleep(Duration::from_millis(3));
        }
        Ok(Update::Played)
    }
    fn capture(&mut self, sink: &Publisher) -> Result<Update, Failure> {
        let input: IAudioCaptureClient = unsafe { self.client.GetService() }.map_err(status)?;
        if sink.closed() {
            return Err(Failure::Invalidated);
        }
        unsafe { self.client.Start() }.map_err(status)?;
        let mut peak = 0f32;
        let mut level = 0f32;
        let mut last = Instant::now();
        let mut heard = false;
        let mut delivered = Instant::now();
        while !sink.closed() {
            self.verify()?;
            while !sink.closed() && unsafe { input.GetNextPacketSize() }.map_err(status)? > 0 {
                let mut data = null_mut();
                let mut frames = 0;
                let mut flags = 0;
                let packet = unsafe {
                    input
                        .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                        .map_err(status)?;
                    if frames == 0 {
                        break;
                    }
                    let result = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        Ok(0.)
                    } else if data.is_null() || frames > self.capacity {
                        Err(Failure::Error)
                    } else {
                        self.mix.peak(std::slice::from_raw_parts(
                            data,
                            frames as usize * self.mix.frame_size(),
                        ))
                    };
                    input.ReleaseBuffer(frames).map_err(status)?;
                    result?
                };
                heard = true;
                peak = peak.max(packet);
                level = level.max(packet);
                last = Instant::now();
            }
            if heard && delivered.elapsed() >= Duration::from_millis(55) {
                sink.publish(Update::Level {
                    current: level,
                    peak,
                    muted: self.muted(),
                });
                level = 0.;
                heard = false;
                delivered = Instant::now();
            }
            if last.elapsed() > Duration::from_secs(3) {
                return Err(Failure::Timeout);
            }
            thread::sleep(Duration::from_millis(4));
        }
        Err(Failure::Invalidated)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = self.client.Reset();
        }
    }
}

pub(super) fn run(request: &Request, sink: &Publisher) -> Result<Update, Failure> {
    let list: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
            .map_err(status)?;
    if let Task::Enumerate(id) = request.task {
        return enumerate(&list, id);
    }
    let source = request.source.as_ref().ok_or(Failure::Absent)?;
    match request.task {
        Task::Play(side) => Stream::open(list, source, eRender)?.render(side, sink),
        Task::VerifyOutput => {
            // Состояние ACTIVE может оставаться в кэше после отключения.
            // Проверяем возможность инициализировать WASAPI именно на этом
            // выходе. Не запрашиваем буфер, не подаём сигнал и не вызываем Start.
            drop(Stream::open(list, source, eRender)?);
            Ok(Update::OutputVerified)
        }
        Task::Microphone => Stream::open(list, source, eCapture)?.capture(sink),
        _ => Err(Failure::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verification_fails_for_an_inactive_or_replaced_output_and_for_a_new_default() {
        let mut selected = Source::new(
            CheckId::AudioLeft,
            "LOCAL-2",
            "ROUTE-2".into(),
            "Выход".into(),
        );
        selected.render_default = Some("ROUTE-1".into());
        assert!(verify_output(&selected, "ROUTE-2", DEVICE_STATE_ACTIVE, Some("ROUTE-1")).is_ok());
        for (route, state, default) in [
            ("ROUTE-2", DEVICE_STATE_UNPLUGGED, Some("ROUTE-1")),
            ("ROUTE-2", DEVICE_STATE_NOTPRESENT, Some("ROUTE-1")),
            ("ROUTE-2", DEVICE_STATE_DISABLED, Some("ROUTE-1")),
            ("ROUTE-1", DEVICE_STATE_ACTIVE, Some("ROUTE-1")),
            ("ROUTE-2", DEVICE_STATE_ACTIVE, Some("ROUTE-3")),
            ("ROUTE-2", DEVICE_STATE_ACTIVE, None),
        ] {
            assert_eq!(
                verify_output(&selected, route, state, default),
                Err(Failure::Invalidated)
            );
        }
    }

    #[test]
    fn extensible_checks_container_guid_mask_and_alignment() {
        let mut f = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: 0xfffe,
                nChannels: 2,
                nSamplesPerSec: 48000,
                nAvgBytesPerSec: 384000,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 22,
            },
            Samples: WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: 32,
            },
            dwChannelMask: 3,
            SubFormat: GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71),
        };
        let mix = |f: &WAVEFORMATEXTENSIBLE| unsafe { parse_mix(&raw const f.Format) };
        assert_eq!(
            mix(&f).unwrap(),
            Mix::new(2, 48000, Format::Float32, Some(3)).unwrap()
        );
        f.dwChannelMask = 12;
        assert_eq!(mix(&f).unwrap().stereo(), Err(Failure::Unsupported));
        f.dwChannelMask = 3;
        f.Format.nBlockAlign = 4;
        assert!(mix(&f).is_err());
        f.Format.nBlockAlign = 8;
        f.Format.cbSize = 0;
        assert!(mix(&f).is_err());
        f.Format.cbSize = 22;
        f.SubFormat = GUID::zeroed();
        assert!(mix(&f).is_err());
    }
}
