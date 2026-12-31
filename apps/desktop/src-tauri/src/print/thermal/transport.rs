//! USB — только выбранный интерфейс GoDEX с двумя bulk-каналами. Пути от окна не принимаем.
use super::system;
use mw_core::labels::LabelPrinter;
use mw_thermal::{
    Result,
    device::{Configuration, Device, Emulator, Transport},
};
use nusb::{
    MaybeFuture,
    descriptors::TransferType,
    transfer::{Bulk, Direction, In, Out},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const VID: u16 = 0x195f;
const PID: u16 = 1;
const NO_USB: &str = "Выбранный GoDEX не найден. Проверьте USB-кабель и выберите устройство заново";
const USB_ACCESS: &str = "Нет доступа к USB. Закройте другие программы печати и проверьте драйвер или права на устройство";
const BAD_CHANNEL: &str = "Требуется двусторонний USB-интерфейс GoDEX";
const DISCONNECTED: &str = "Нет ответа принтера. Проверьте питание и подключение";
const STOPPED: &str = "Работа принтера остановлена";
const WRITE_LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Target {
    Usb {
        id: String,
    },
    Tcp {
        ip: IpAddr,
        port: u16,
    },
    #[cfg(target_os = "linux")]
    Usblp {
        number: u8,
    },
    System {
        name: String,
    },
    Emulator,
}

impl Target {
    pub fn matches(&self, printer: &LabelPrinter) -> bool {
        matches!(self, Self::Emulator) == printer.emulator
            && matches!(self, Self::System { .. }) == printer.system
    }
}

#[derive(Serialize)]
pub(crate) struct Port {
    name: String,
    target: Target,
}

pub(super) fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn validate(target: &Target) -> Result<()> {
    match target {
        Target::System { name }
            if name.trim().is_empty() || name.contains(char::is_control) || name.len() > 1024 =>
        {
            return Err("Обновите список принтеров ОС и выберите точное имя очереди".into());
        }
        Target::Usb { id } if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) => {
            return Err(NO_USB.into());
        }
        Target::Tcp { ip, port } => {
            let local = match ip {
                IpAddr::V4(addr) => addr.is_private() || addr.is_link_local(),
                IpAddr::V6(addr) => addr.is_unique_local(),
            };
            if !local || *port == 0 {
                return Err("Укажите IP-адрес принтера в локальной сети и его порт".into());
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn identity(cfg: &Configuration, expected: Option<&str>) -> Result<String> {
    if !cfg.model.eq_ignore_ascii_case("GE330") {
        return Err("Устройство не подтвердило модель GoDEX GE330".into());
    }
    let serial = cfg
        .serial
        .as_deref()
        .filter(|s| !s.is_empty() && !s.contains(char::is_control) && s.len() <= 120)
        .ok_or("Серийный номер GoDEX недоступен. Повторите подключение")?;
    let id = digest(format!("GE330|{serial}"));
    if expected.is_some_and(|prior| prior != id) {
        return Err("Подключён другой принтер. Проверьте серийный номер".into());
    }
    Ok(id)
}

fn usb_id(d: &nusb::DeviceInfo) -> String {
    let loc = match d.serial_number().filter(|v| !v.is_empty()) {
        Some(s) => format!("sn:{s}"),
        None => format!("{}:{:?}", d.bus_id(), d.port_chain()),
    };
    digest(format!("usb:{VID}:{PID}:{loc}"))
}

fn devices() -> Result<Vec<nusb::DeviceInfo>> {
    Ok(nusb::list_devices()
        .wait()
        .map_err(|_| USB_ACCESS)?
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
        .collect())
}

pub(super) fn discover() -> Result<Vec<Port>> {
    let ports = devices()?
        .iter()
        .map(|d| {
            let name = match d.serial_number().filter(|v| !v.is_empty()) {
                Some(sn) => format!("GoDEX USB · № {sn}"),
                None => format!(
                    "GoDEX USB · шина {}, адрес {}",
                    d.bus_id(),
                    d.device_address()
                ),
            };
            Port {
                name,
                target: Target::Usb { id: usb_id(d) },
            }
        })
        .collect::<Vec<_>>();
    #[cfg(target_os = "linux")]
    let ports = ports
        .into_iter()
        .chain(
            (0..=u8::MAX)
                .filter(|n| linux::matches(*n))
                .map(|number| Port {
                    name: format!("GoDEX · /dev/usb/lp{number}"),
                    target: Target::Usblp { number },
                }),
        )
        .collect();
    Ok(ports)
}

struct Usb {
    input: nusb::io::EndpointRead<Bulk>,
    output: nusb::io::EndpointWrite<Bulk>,
}
impl Usb {
    fn open(id: &str) -> Result<Self> {
        let selected: Vec<_> = devices()?.into_iter().filter(|d| usb_id(d) == id).collect();
        let [info] = selected.as_slice() else {
            return Err(NO_USB.into());
        };
        let device = info.open().wait().map_err(|_| USB_ACCESS)?;
        let config = device.active_configuration().map_err(|_| BAD_CHANNEL)?;
        let candidates: Vec<_> = config
            .interface_alt_settings()
            .filter(|i| i.alternate_setting() == 0)
            .filter_map(|i| {
                let endpoint = |dir| {
                    i.endpoints()
                        .find(|e| e.transfer_type() == TransferType::Bulk && e.direction() == dir)
                        .map(|e| e.address())
                };
                Some((
                    i.interface_number(),
                    endpoint(Direction::In)?,
                    endpoint(Direction::Out)?,
                ))
            })
            .collect();
        let [(num, read, write)] = candidates.as_slice() else {
            return Err(BAD_CHANNEL.into());
        };
        let interface = device
            .claim_interface(*num)
            .wait()
            .map_err(|_| USB_ACCESS)?;
        let input = interface
            .endpoint::<Bulk, In>(*read)
            .map_err(|_| BAD_CHANNEL)?;
        let output = interface
            .endpoint::<Bulk, Out>(*write)
            .map_err(|_| BAD_CHANNEL)?;
        Ok(Self {
            input: input.reader(4096).with_num_transfers(1),
            output: output
                .writer(16384)
                .with_num_transfers(2)
                .with_write_timeout(WRITE_LIMIT),
        })
    }
}

enum Link {
    Usb(Box<Usb>),
    Tcp(TcpStream),
    #[cfg(target_os = "linux")]
    Usblp(File),
    Emulator(Emulator),
}

pub(super) struct Channel {
    link: Link,
    stop: CancellationToken,
}

pub(super) enum Output {
    Direct(Device<Channel>),
    System(system::Queue),
}

pub(super) struct Connected {
    pub output: Output,
    pub identity: String,
    _lease: File,
    _unit: File,
}

fn lease(dir: &Path, id: &str) -> Result<File> {
    let busy = "Принтер занят другим подключением MyWork. Проверьте прежнюю привязку и закройте второй экземпляр программы";
    std::fs::create_dir_all(dir).map_err(|_| "Не удалось открыть папку привязок")?;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{}.lock", digest(id))))
        .map_err(|_| busy)?;
    f.try_lock().map_err(|_| busy)?;
    Ok(f)
}

impl Connected {
    pub fn open(
        dir: &Path,
        target: &Target,
        printer: i64,
        expected: Option<&str>,
        stop: CancellationToken,
        spool: Arc<dyn system::Spool>,
    ) -> Result<Self> {
        validate(target)?;
        let emulator_id = format!("emulator-{printer}");
        let address = if matches!(target, Target::Emulator) {
            emulator_id.clone()
        } else {
            format!("{target:?}")
        };
        let port = lease(dir, &format!("port:{address}"))?;
        if stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        let link = match target {
            Target::System { name } => {
                let queue = system::Queue::open(name, spool)?;
                let identity = system::identity(dir, name, expected)?;
                let unit = lease(dir, &format!("serial:{identity}"))?;
                return Ok(Self {
                    output: Output::System(queue),
                    identity,
                    _lease: port,
                    _unit: unit,
                });
            }
            Target::Emulator => Link::Emulator(Emulator::default()),
            Target::Usb { id } => Link::Usb(Box::new(Usb::open(id)?)),
            Target::Tcp { ip, port } => {
                let socket = TcpStream::connect_timeout(
                    &SocketAddr::new(*ip, *port),
                    Duration::from_secs(4),
                )
                .map_err(|_| DISCONNECTED)?;
                socket
                    .set_write_timeout(Some(WRITE_LIMIT))
                    .map_err(|_| DISCONNECTED)?;
                Link::Tcp(socket)
            }
            #[cfg(target_os = "linux")]
            Target::Usblp { number } => Link::Usblp(linux::open(*number)?),
        };
        let mut device = Device::connect(Channel { link, stop })?;
        let identity = if matches!(target, Target::Emulator) {
            if expected.is_some_and(|id| id != emulator_id) {
                return Err("Выбран другой эмулятор".into());
            }
            emulator_id
        } else {
            identity(&device.config()?, expected)?
        };
        let unit = lease(dir, &format!("serial:{identity}"))?;
        device.status()?;
        Ok(Self {
            output: Output::Direct(device),
            identity,
            _lease: port,
            _unit: unit,
        })
    }

    #[cfg(test)]
    pub fn counts(&self) -> Option<(u64, u64)> {
        if let Output::Direct(device) = &self.output
            && let Link::Emulator(e) = &device.transport().link
        {
            Some((e.jobs, e.printed))
        } else {
            None
        }
    }
}
impl Transport for Channel {
    fn write(&mut self, data: &[u8]) -> Result<()> {
        let release = data == b"^XSET,IMMEDIATE,0\r\n";
        if self.stop.is_cancelled() && !release {
            return Err(STOPPED.into());
        }
        if let Link::Emulator(e) = &mut self.link {
            return Transport::write(&mut &mut *e, data);
        }
        for part in data.chunks(64 * 1024) {
            if self.stop.is_cancelled() && !release {
                return Err(STOPPED.into());
            }
            match &mut self.link {
                Link::Usb(usb) => usb.output.write_all(part),
                Link::Tcp(socket) => socket.write_all(part),
                #[cfg(target_os = "linux")]
                Link::Usblp(file) => linux::write(file, part),
                Link::Emulator(_) => unreachable!(),
            }
            .map_err(|_| DISCONNECTED)?;
        }
        if let Link::Usb(usb) = &mut self.link {
            usb.output.flush().map_err(|_| DISCONNECTED)?;
        }
        Ok(())
    }

    fn read(&mut self, wait: Duration, idle: Duration) -> Result<Vec<u8>> {
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        if let Link::Emulator(e) = &mut self.link {
            return Transport::read(&mut &mut *e, wait, idle);
        }
        let mut bytes = Vec::new();
        let mut packet = [0u8; 4096];
        let start = Instant::now();
        let mut deadline = start + wait;
        loop {
            if self.stop.is_cancelled() {
                return Err(STOPPED.into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(bytes);
            }
            if start.elapsed() > wait + idle + Duration::from_secs(2) || bytes.len() >= 64 * 1024 {
                return Err("Некорректная длина ответа принтера".into());
            }
            let received = match &mut self.link {
                Link::Usb(usb) => {
                    usb.input.set_read_timeout(remaining);
                    usb.input.read(&mut packet)
                }
                Link::Tcp(socket) => {
                    socket
                        .set_read_timeout(Some(remaining))
                        .map_err(|_| DISCONNECTED)?;
                    socket.read(&mut packet)
                }
                #[cfg(target_os = "linux")]
                Link::Usblp(file) => file.read(&mut packet),
                Link::Emulator(_) => unreachable!(),
            };
            match received {
                Ok(0) => return Err(DISCONNECTED.into()),
                Ok(n) => {
                    bytes.extend_from_slice(&packet[..n]);
                    deadline = Instant::now() + idle;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if Instant::now() >= deadline {
                        return Ok(bytes);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(_) => return Err(DISCONNECTED.into()),
            }
        }
    }
    fn pause(&self, d: Duration) {
        if !self.stop.is_cancelled() && !matches!(self.link, Link::Emulator(_)) {
            std::thread::sleep(d);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};

    pub(super) fn matches(number: u8) -> bool {
        ["usbmisc", "usb"].iter().any(|class| {
            let sys = format!("/sys/class/{class}/lp{number}/device");
            let Ok(interface) = std::fs::canonicalize(sys) else {
                return false;
            };
            let Some(usb) = interface.parent() else {
                return false;
            };
            let code = |field: &str| {
                std::fs::read_to_string(usb.join(field))
                    .ok()
                    .and_then(|s| u16::from_str_radix(s.trim(), 16).ok())
            };
            code("idVendor") == Some(VID) && code("idProduct") == Some(PID)
        })
    }
    pub(super) fn open(number: u8) -> Result<File> {
        if !matches(number) {
            return Err(NO_USB.into());
        }
        use rustix::fs::OFlags;
        let flags = OFlags::NONBLOCK | OFlags::NOFOLLOW;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(flags.bits() as i32)
            .open(format!("/dev/usb/lp{number}"))
            .map_err(|_| USB_ACCESS)?;
        if !file
            .metadata()
            .is_ok_and(|m| m.file_type().is_char_device())
            || !matches(number)
        {
            return Err(NO_USB.into());
        }
        Ok(file)
    }
    pub(super) fn write(file: &mut File, mut bytes: &[u8]) -> io::Result<()> {
        let started = Instant::now();
        while !bytes.is_empty() {
            match file.write(bytes) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => bytes = &bytes[n..],
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) =>
                {
                    if started.elapsed() > WRITE_LIMIT {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}
