//! Звуковые пакеты и изображение не являются полями отчёта.
use super::{Failure, Update};
use crate::{CheckDetails, CheckStatus, Heard};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Slot {
    closed: bool,
    latest: Option<Update>,
}

pub struct MediaSession(Arc<Mutex<Slot>>);
#[derive(Clone)]
pub struct Publisher(Arc<Mutex<Slot>>);

impl MediaSession {
    pub fn open() -> (Self, Publisher) {
        let slot = Arc::new(Mutex::new(Slot::default()));
        (Self(slot.clone()), Publisher(slot))
    }

    pub fn take(&self) -> Option<Update> {
        self.0.lock().ok()?.latest.take()
    }

    pub fn close(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.closed = true;
            slot.latest = None;
        }
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        self.close();
    }
}

impl Publisher {
    pub fn closed(&self) -> bool {
        self.0.lock().map_or(true, |s| s.closed)
    }
    pub fn publish(&self, update: Update) -> bool {
        if let Ok(mut slot) = self.0.lock()
            && !slot.closed
        {
            slot.latest = Some(update);
            return true;
        }
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn index(self) -> usize {
        if self == Side::Left { 0 } else { 1 }
    }
}

pub fn channel_signal(side: Side, frames: usize) -> Vec<[f32; 2]> {
    tone(side, frames, 48000)
}

/// Тихий тон с плавными фронтами по 12 мс.
pub fn tone(side: Side, frames: usize, rate: u32) -> Vec<[f32; 2]> {
    let ramp = (rate as usize * 12 / 1000).max(1);
    let frequency = 440.0 * std::f32::consts::TAU / rate.max(1) as f32;
    (0..frames)
        .map(|i| {
            let envelope = i.min(frames - 1 - i).min(ramp) as f32 / ramp as f32;
            let mut sample = [0.0; 2];
            sample[side.index()] = 0.1 * envelope * (frequency * i as f32).sin();
            sample
        })
        .collect()
}

pub fn speaker_result(side: Side, heard: Heard, distortion: bool) -> (CheckStatus, CheckDetails) {
    let matched = matches!(
        (side, heard),
        (Side::Left, Heard::Left) | (Side::Right, Heard::Right)
    );
    (
        if matched && !distortion {
            CheckStatus::Passed
        } else {
            CheckStatus::Failed
        },
        CheckDetails {
            heard: Some(heard),
            distortion: Some(distortion),
            mono: Some(false),
            ..Default::default()
        },
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Pcm8,
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
}

impl Format {
    fn bytes(self) -> usize {
        match self {
            Self::Pcm8 => 1,
            Self::Pcm16 => 2,
            Self::Pcm24 => 3,
            Self::Pcm32 | Self::Float32 => 4,
        }
    }
    fn put(self, bytes: &mut [u8], sample: f32, valid: u16) {
        let s = sample.clamp(-1., 1.);
        match self {
            Self::Pcm8 => bytes[0] = (128. + s * 128.).round() as u8 & (u8::MAX << (8 - valid)),
            Self::Float32 => bytes.copy_from_slice(&s.to_le_bytes()),
            _ => {
                // PCM высокой разрядности выровнен к старшим битам контейнера.
                let pcm = (s * 2147483648.) as i32 & (-1i32 << (32 - valid));
                bytes.copy_from_slice(&pcm.to_le_bytes()[4 - self.bytes()..]);
            }
        }
    }
    fn read(self, bytes: &[u8]) -> f32 {
        match self {
            Self::Pcm8 => (f32::from(bytes[0]) - 128.) / 128.,
            Self::Float32 => f32::from_le_bytes(bytes.try_into().unwrap()),
            _ => {
                let mut sample = [0; 4];
                sample[4 - self.bytes()..].copy_from_slice(bytes);
                i32::from_le_bytes(sample) as f32 / 2147483648.
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mix {
    channels: usize,
    pub rate: u32,
    format: Format,
    mask: Option<u32>,
    valid_bits: u16,
}

impl Mix {
    pub fn new(
        channels: u16,
        rate: u32,
        format: Format,
        mask: Option<u32>,
    ) -> Result<Self, Failure> {
        if !(1..=32).contains(&channels) || !(8000..=384000).contains(&rate) {
            return Err(Failure::Unsupported);
        }
        Ok(Self {
            channels: usize::from(channels),
            rate,
            format,
            mask,
            valid_bits: format.bytes() as u16 * 8,
        })
    }
    pub fn with_valid_bits(mut self, bits: u16) -> Result<Self, Failure> {
        let container = self.format.bytes() as u16 * 8;
        if bits > container || self.format == Format::Float32 && !matches!(bits, 0 | 32) {
            return Err(Failure::Unsupported);
        }
        self.valid_bits = if bits == 0 { container } else { bits };
        Ok(self)
    }
    pub fn frame_size(self) -> usize {
        self.format.bytes() * self.channels
    }

    pub fn stereo(self) -> Result<(), Failure> {
        match self.mask {
            _ if self.channels == 1 => Err(Failure::Mono),
            None if self.channels == 2 => Ok(()),
            // В WAVEFORMATEXTENSIBLE порядок совпадает с порядком битов маски.
            Some(mask) if mask & 3 == 3 && mask.count_ones() as usize == self.channels => Ok(()),
            _ => Err(Failure::Unsupported),
        }
    }
    pub fn render(self, samples: &[[f32; 2]], bytes: &mut [u8]) -> Result<(), Failure> {
        self.stereo()?;
        if samples.len().checked_mul(self.frame_size()) != Some(bytes.len()) {
            return Err(Failure::Error);
        }
        bytes.fill(if self.format == Format::Pcm8 { 128 } else { 0 });
        for (frame, sample) in bytes.chunks_exact_mut(self.frame_size()).zip(samples) {
            for (dst, s) in frame.chunks_exact_mut(self.format.bytes()).zip(sample) {
                self.format.put(dst, *s, self.valid_bits);
            }
        }
        Ok(())
    }
    pub fn peak(self, bytes: &[u8]) -> Result<f32, Failure> {
        if !bytes.len().is_multiple_of(self.frame_size()) {
            return Err(Failure::Error);
        }
        let mut peak = 0f32;
        for data in bytes.chunks_exact(self.format.bytes()) {
            let s = self.format.read(data);
            if !s.is_finite() {
                return Err(Failure::Error);
            }
            peak = peak.max(s.abs());
        }
        Ok(peak.min(1.) * 100.)
    }
}

pub struct Preview {
    pub width: u32,
    pub height: u32,
    bgra: Vec<u8>,
}

impl Preview {
    pub fn pixels(&self) -> &[u8] {
        &self.bgra
    }
    #[cfg(windows)]
    pub(crate) fn from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Result<Self, Failure> {
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || bgra.len() != width as usize * height as usize * 4
        {
            return Err(Failure::Error);
        }
        Ok(Self {
            width,
            height,
            bgra,
        })
    }
    /// Буфер передаётся от младшего адреса. Отрицательный шаг означает,
    /// что первой в памяти лежит последняя отображаемая строка.
    pub fn rgb32(width: u32, height: u32, stride: i32, data: &[u8]) -> Result<Self, Failure> {
        let row = width as usize * 4;
        let pitch = stride.unsigned_abs() as usize;
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || pitch < row
            || pitch > 65536
            || pitch * (height as usize - 1) + row > data.len()
        {
            return Err(Failure::Error);
        }
        let mut bgra = Vec::with_capacity(row * height as usize);
        for y in 0..height {
            let at = if stride < 0 { height - 1 - y } else { y } as usize * pitch;
            bgra.extend_from_slice(&data[at..at + row]);
        }
        Ok(Self {
            width,
            height,
            bgra,
        })
    }
}
