//! Видеопоток открывается по выбранной символьной ссылке. До следующего
//! запроса чтения допускается один ответ. Через границу COM проходят только
//! проверенные копии пикселей и время кадра, без указателей или дескрипторов.
mod api;
use super::notifications::Notifications;
use crate::{
    CheckId::CameraPreview,
    checks::{
        Failure, Request, Source, Task, Update,
        media::{Preview, Publisher},
    },
};
use api::Media;
use std::{
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::E_ACCESSDENIED, Media::MediaFoundation::*, System::Com::CoTaskMemFree,
};
use windows_core::{Error, GUID, HRESULT, Interface, Ref};
use windows_sys::Win32::Devices::{DeviceAndDriverInstallation::*, Properties::*};

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

fn status(e: Error) -> Failure {
    match e.code() {
        E_ACCESSDENIED => Failure::Denied,
        MF_E_VIDEO_DEVICE_LOCKED | MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED => Failure::Busy,
        MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED => Failure::Invalidated,
        MF_E_NO_CAPTURE_DEVICES_AVAILABLE => Failure::Absent,
        MF_E_INVALIDMEDIATYPE | MF_E_CAPTURE_SOURCE_NO_VIDEO_STREAM_PRESENT => Failure::Unsupported,
        // ERROR_SHARING_VIOLATION, ERROR_BUSY
        code if matches!(code.0 as u32, 0x80070020 | 0x800700aa) => Failure::Busy,
        _ => Failure::Error,
    }
}

fn string(source: &IMFActivate, key: &GUID) -> Result<String, Failure> {
    unsafe {
        let n = source.GetStringLength(key).map_err(status)?;
        if n == 0 || n > 32767 {
            return Err(Failure::Error);
        }
        let mut buf = vec![0; n as usize + 1];
        source.GetString(key, &mut buf, None).map_err(status)?;
        String::from_utf16(&buf[..n as usize]).map_err(|_| Failure::Error)
    }
}

fn instance(route: &str) -> String {
    let path = route.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut buffer = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut bytes = size_of_val(&buffer) as u32;
    let mut kind = 0;
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
            0,
        )
    };
    if result == CR_SUCCESS
        && kind == DEVPROP_TYPE_STRING
        && let Some(id) = super::inventory::wide(&buffer)
    {
        return id;
    }
    format!("VIDEO\\{route}")
}

#[derive(Clone, Copy)]
struct Video {
    width: u32,
    height: u32,
    stride: i32,
}
impl Video {
    fn format(reader: &IMFSourceReader) -> Result<Self, Failure> {
        unsafe {
            let output = reader.GetCurrentMediaType(STREAM).map_err(status)?;
            if output.GetGUID(&MF_MT_SUBTYPE).map_err(status)? != MFVideoFormat_RGB32 {
                return Err(Failure::Unsupported);
            }
            let size = output.GetUINT64(&MF_MT_FRAME_SIZE).map_err(status)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
                return Err(Failure::Unsupported);
            }
            // В линейном буфере DIB RGB32 без явного шага строки идут снизу вверх.
            let stride = output
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map_or(-(width as i32 * 4), |s| s as i32);
            Ok(Self {
                width,
                height,
                stride,
            })
        }
    }

    /// start и длина выданы Lock2DSize. Межстрочные отступы могут быть
    /// недоступны для чтения, поэтому даже временный срез их не захватывает.
    unsafe fn rows(
        self,
        top: *const u8,
        pitch: i32,
        start: *const u8,
        len: u32,
    ) -> Result<Preview, Failure> {
        let row = self.width as usize * 4;
        if top.is_null() || start.is_null() || (pitch.unsigned_abs() as usize) < row {
            return Err(Failure::Error);
        }
        let first = top.addr().checked_sub(start.addr()).ok_or(Failure::Error)?;
        let mut out = Vec::with_capacity(row * self.height as usize);
        for y in 0..self.height {
            let at = first
                .checked_add_signed(pitch as isize * y as isize)
                .ok_or(Failure::Error)?;
            if at.checked_add(row).is_none_or(|end| end > len as usize) {
                return Err(Failure::Error);
            }
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(start.add(at), row) });
        }
        Preview::from_bgra(self.width, self.height, out)
    }

    fn sample(self, sample: &IMFSample) -> Result<Preview, Failure> {
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().map_err(status)?;
            let mut start = null_mut();
            let mut len = 0;
            if let Ok(image) = buffer.cast::<IMF2DBuffer2>() {
                let mut top = null_mut();
                let mut pitch = 0;
                image
                    .Lock2DSize(
                        MF2DBuffer_LockFlags_Read,
                        &mut top,
                        &mut pitch,
                        &mut start,
                        &mut len,
                    )
                    .map_err(status)?;
                let result = self.rows(top, pitch, start, len);
                image.Unlock2D().map_err(status)?;
                result
            } else {
                let mut max = 0;
                buffer
                    .Lock(&mut start, Some(&mut max), Some(&mut len))
                    .map_err(status)?;
                let result = if start.is_null() || len > max {
                    Err(Failure::Error)
                } else {
                    let data = std::slice::from_raw_parts(start, len as usize);
                    Preview::rgb32(self.width, self.height, self.stride, data)
                };
                buffer.Unlock().map_err(status)?;
                result
            }
        }
    }
}

enum Packet {
    Frame(i64, Preview),
    Format,
    Tick,
}

#[windows_core::implement(IMFSourceReaderCallback)]
struct Callback {
    video: Arc<Mutex<Option<Video>>>,
    tx: SyncSender<Result<Packet, Failure>>,
}

impl Callback {
    fn sample(
        &self,
        hr: HRESULT,
        flags: u32,
        time: i64,
        sample: Ref<'_, IMFSample>,
    ) -> Result<Packet, Failure> {
        hr.ok().map_err(status)?;
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            return Err(Failure::Error);
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Err(Failure::Invalidated);
        }
        let changes = MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0
            | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0;
        if flags & changes as u32 != 0 {
            return Ok(Packet::Format);
        }
        let Some(sample) = sample.as_ref() else {
            return Ok(Packet::Tick);
        };
        let video = self
            .video
            .lock()
            .ok()
            .and_then(|v| *v)
            .ok_or(Failure::Invalidated)?;
        video.sample(sample).map(|p| Packet::Frame(time, p))
    }
}
impl IMFSourceReaderCallback_Impl for Callback_Impl {
    fn OnReadSample(
        &self,
        hr: HRESULT,
        _stream: u32,
        flags: u32,
        time: i64,
        sample: Ref<'_, IMFSample>,
    ) -> windows_core::Result<()> {
        let _ = self.tx.try_send(self.sample(hr, flags, time, sample));
        Ok(())
    }
    fn OnEvent(&self, _stream: u32, event: Ref<'_, IMFMediaEvent>) -> windows_core::Result<()> {
        if let Some(event) = event.as_ref()
            && let Err(error) = unsafe { event.GetStatus() }.and_then(|code| code.ok())
        {
            let _ = self.tx.try_send(Err(status(error)));
        }
        Ok(())
    }
    fn OnFlush(&self, _stream: u32) -> windows_core::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Frames {
    first: i64,
    last: Option<i64>,
    intervals: u64,
}

impl Frames {
    fn observe(&mut self, stamp: i64) -> Option<Option<f64>> {
        if let Some(previous) = self.last {
            if stamp <= previous {
                return None;
            }
            self.last = Some(stamp);
            self.intervals += 1;
            Some(Some(
                self.intervals as f64 * 10_000_000. / stamp.abs_diff(self.first) as f64,
            ))
        } else {
            self.first = stamp;
            self.last = Some(stamp);
            Some(None)
        }
    }
}

struct Device {
    stream: IMFMediaSource,
    activation: IMFActivate,
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.stream.Shutdown();
            let _ = self.activation.ShutdownObject();
        }
    }
}

struct Reader(IMFSourceReader);
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Flush(STREAM);
        }
    }
}

fn capture(
    mf: &Media,
    activation: IMFActivate,
    selected: &Source,
    sink: &Publisher,
) -> Result<Update, Failure> {
    let watcher = Notifications::subscribe().ok();
    if sink.closed() {
        return Err(Failure::Invalidated);
    }
    let stream = unsafe { activation.ActivateObject() }.map_err(status)?;
    let device = Device { stream, activation };
    let (tx, rx) = mpsc::sync_channel(2);
    let video = Arc::new(Mutex::new(None));
    let callback: IMFSourceReaderCallback = Callback {
        video: video.clone(),
        tx,
    }
    .into();
    let options = mf.attributes()?;
    unsafe {
        options
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(status)?;
        options
            .SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, &callback)
            .map_err(status)?;
        options
            .SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
            .map_err(status)?;
    }
    let reader = Reader(mf.reader(&device.stream, &options)?);
    let rgb = mf.rgb()?;
    unsafe { reader.0.SetCurrentMediaType(STREAM, None, &rgb) }.map_err(status)?;
    *video.lock().map_err(|_| Failure::Error)? = Some(Video::format(&reader.0)?);
    let mut last = Instant::now();
    let mut frames = Frames::default();
    while !sink.closed() {
        unsafe { reader.0.ReadSample(STREAM, 0, None, None, None, None) }.map_err(status)?;
        let packet = loop {
            if sink.closed() {
                return Err(Failure::Invalidated);
            }
            if let Some((removed, _)) = watcher.as_ref().and_then(Notifications::take)
                && removed.contains(
                    selected
                        .found
                        .parent
                        .as_ref()
                        .unwrap_or(&selected.found.key),
                )
            {
                return Err(Failure::Disconnected);
            }
            if last.elapsed() >= Duration::from_secs(4) {
                return Err(Failure::Timeout);
            }
            match rx.recv_timeout(Duration::from_millis(32)) {
                Ok(result) => break result?,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Failure::Error),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        };
        match packet {
            Packet::Frame(time, frame) => {
                if let Some(fps) = frames.observe(time) {
                    last = Instant::now();
                    sink.publish(Update::Preview(Arc::new(frame), fps));
                }
            }
            Packet::Format => {
                sink.publish(Update::VideoReset);
                *video.lock().map_err(|_| Failure::Error)? = Some(Video::format(&reader.0)?);
                frames = Frames::default();
            }
            Packet::Tick => (),
        }
    }
    Err(Failure::Invalidated)
}

pub(super) fn run(request: &Request, sink: &Publisher) -> Result<Update, Failure> {
    let mf = Media::start()?;
    let devices = mf.devices()?;
    let mut list = vec![];
    for activation in devices {
        let route = string(
            &activation,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
        )?;
        if request.task == Task::Camera {
            let selected = request.source.as_ref().ok_or(Failure::Absent)?;
            if selected.route == route {
                return capture(&mf, activation, selected, sink);
            }
        } else {
            let name =
                string(&activation, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME).unwrap_or_default();
            list.push(Source::new(CameraPreview, &instance(&route), route, name));
        }
    }
    if request.task == Task::Camera {
        Err(Failure::Invalidated)
    } else {
        Ok(Update::Sources(list))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

    #[test]
    fn guarded_rows_handle_padding_orientation_and_bounds() {
        let data = [1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8];
        let f = Video {
            width: 1,
            height: 2,
            stride: 4,
        };
        let pixels = |top: i32, pitch, size| unsafe {
            f.rows(
                data.as_ptr().wrapping_offset(top as isize),
                pitch,
                data.as_ptr(),
                size,
            )
        };
        assert_eq!(
            pixels(8, -8, 12).unwrap().pixels(),
            [5, 6, 7, 8, 1, 2, 3, 4]
        );
        assert_eq!(pixels(0, 8, 12).unwrap().pixels(), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(pixels(8, -8, 11).is_err());
        assert!(pixels(0, -8, 12).is_err());
        assert!(pixels(0, 3, 12).is_err());
    }

    #[test]
    fn no_new_timestamp_no_refresh_or_fps() {
        let mut frames = Frames::default();
        assert_eq!(frames.observe(0), Some(None));
        assert_eq!(frames.observe(0), None);
        assert_eq!(frames.observe(400_000), Some(Some(25.0)));
        assert_eq!(frames.observe(100_000), None);
        assert_eq!(frames.observe(800_000), Some(Some(25.0)));
    }

    #[test]
    fn real_com_callback_with_synthetic_pixels_media_change_and_delayed_error() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .unwrap();
        {
            let _mf = Media::start().unwrap();
            let video = Arc::new(Mutex::new(Some(Video {
                width: 1,
                height: 2,
                stride: -4,
            })));
            let (tx, rx) = mpsc::sync_channel(2);
            let callback: IMFSourceReaderCallback = Callback { video, tx }.into();
            unsafe {
                let buffer = MFCreateMemoryBuffer(8).unwrap();
                let mut raw = null_mut();
                buffer.Lock(&mut raw, None, None).unwrap();
                raw.copy_from_nonoverlapping([1, 2, 3, 4, 5, 6, 7, 8].as_ptr(), 8);
                buffer.Unlock().unwrap();
                buffer.SetCurrentLength(8).unwrap();
                let sample = MFCreateSample().unwrap();
                sample.AddBuffer(&buffer).unwrap();
                callback
                    .OnReadSample(HRESULT(0), 0, 0, 123, &sample)
                    .unwrap();
                let Packet::Frame(123, frame) = rx.try_recv().unwrap().unwrap() else {
                    panic!()
                };
                assert_eq!(frame.pixels(), [5, 6, 7, 8, 1, 2, 3, 4]);
                callback
                    .OnReadSample(
                        HRESULT(0),
                        0,
                        MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32,
                        124,
                        &sample,
                    )
                    .unwrap();
                assert!(matches!(rx.try_recv(), Ok(Ok(Packet::Format))));
                callback
                    .OnReadSample(E_ACCESSDENIED, 0, 0, 125, None)
                    .unwrap();
                assert!(matches!(rx.try_recv(), Ok(Err(Failure::Denied))));
                callback
                    .OnReadSample(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED, 0, 0, 126, None)
                    .unwrap();
                assert!(matches!(rx.try_recv(), Ok(Err(Failure::Invalidated))));
                callback
                    .OnReadSample(MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED, 0, 0, 127, None)
                    .unwrap();
                assert!(matches!(rx.try_recv(), Ok(Err(Failure::Busy))));
            }
        }
        unsafe { CoUninitialize() };
    }
}
