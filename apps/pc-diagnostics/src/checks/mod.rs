//! Ограниченный обмен между исполнителем одной проверки и окном.
pub mod connectivity;
pub mod disk;
pub mod key_catalog;
pub mod keyboard;
pub mod manual;
pub mod media;

use crate::{CheckId, CheckReason, CheckStatus, FoundDevice};
use connectivity::{Link, RadioState, ScanResult};
use media::{Preview, Side};
use std::{net::Ipv4Addr, sync::Arc};

/// Непрозрачный адрес ОС хранится только локально в течение осмотра.
/// Подпись для выбора живёт только до ухода с экрана.
/// Для отчёта всегда создаётся отдельная строка с нейтральным названием.
#[derive(Clone)]
pub struct Source {
    pub found: FoundDevice,
    pub route: String,
    pub caption: String,
    #[cfg(windows)]
    pub(crate) render_default: Option<String>,
}

impl Source {
    pub fn new(id: CheckId, instance: &str, route: String, caption: String) -> Self {
        use CheckId::*;
        let (kind, name) = match id {
            CameraPreview => ("camera", "Камера"),
            MicrophoneLevel => ("microphone", "Микрофон"),
            AudioLeft | AudioRight => ("audio", "Звуковой выход"),
            WifiConnection => ("wifi", "Wi-Fi"),
            EthernetLink => ("ethernet", "Ethernet"),
            BluetoothConnection => ("bluetooth", "Bluetooth"),
            _ => unreachable!(),
        };
        Self {
            found: FoundDevice::new(instance, kind, name),
            #[cfg(windows)]
            render_default: None,
            route,
            caption: if caption.trim().is_empty() {
                name.into()
            } else {
                caption.chars().take(256).collect()
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Busy,
    Denied,
    Absent,
    Disabled,
    NoDriver,
    Unsupported,
    Mono,
    Muted,
    Timeout,
    Service,
    Invalidated,
    Disconnected,
    WrongPeer,
    Error,
}

impl Failure {
    pub fn result(self) -> (CheckStatus, Option<CheckReason>) {
        use CheckReason as R;
        use CheckStatus as S;
        match self {
            Self::Busy => (S::Busy, None),
            Self::Denied => (S::Denied, Some(R::Denied)),
            Self::Absent => (S::NotDetected, Some(R::Absent)),
            Self::NoDriver => (S::NoDriver, None),
            Self::Disabled => (S::Disabled, None),
            Self::Unsupported | Self::Mono | Self::Service => {
                (S::Unavailable, Some(R::Unsupported))
            }
            Self::Muted => (S::Unavailable, None),
            Self::Timeout => (S::Unavailable, Some(R::Timeout)),
            Self::Invalidated | Self::Disconnected => (S::Interrupted, Some(R::DeviceLost)),
            Self::WrongPeer | Self::Error => (S::Error, Some(R::Error)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Enumerate(CheckId),
    Wifi,
    Ethernet,
    Exchange(Ipv4Addr),
    Play(Option<Side>),
    VerifyOutput,
    Microphone,
    Camera,
}

pub struct Request {
    pub task: Task,
    pub source: Option<Source>,
}

pub enum Update {
    Sources(Vec<Source>),
    Wifi(RadioState, ScanResult),
    Ethernet(Link),
    Exchange(Result<(), Failure>),
    Playing {
        side: Option<Side>,
        peak: f32,
    },
    Played,
    OutputVerified,
    Level {
        current: f32,
        peak: f32,
        muted: Option<bool>,
    },
    Preview(Arc<Preview>, Option<f64>),
    VideoReset,
    Failed(Failure),
}
