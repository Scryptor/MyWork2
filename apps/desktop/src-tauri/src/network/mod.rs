//! Настройки этого компьютера. Права на управление хостом проверяются по локальной сессии.
//! Режим рабочего места меняется с перезапуском, чтобы разделить хранилища и сессии.
mod custom_tls;
pub(crate) mod diagnostics;
mod discovery;
mod host;
mod lan;
mod pairing;
mod phone_tls;
pub(crate) mod ports;
pub(crate) mod relay;
#[cfg(test)]
mod tests;
mod tls;
mod vps;
use crate::vps::Transport;
pub(crate) use tls::{code, fingerprint};
pub(crate) use vps::VpsHold;

use diagnostics::package::Catalog;
use host::{Host, PreparedPhone};
use lan::{LanHttp, PhoneHttps, PhoneStatus};
use mw_core::Core;
use mw_domain::permission::Permission;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::{Mutex, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard};

const EXPIRED: &str = "Сертификат мастерской не действует на дату этого компьютера. Проверьте дату и сообщите администратору.";
const CHANGED: &str = "Сертификат мастерской изменился. Подключение заблокировано. Проверьте адрес и свяжитесь с администратором.";
const INVALID: &str = "Укажите адрес и порт мастерской, например 192.168.1.10:8443";
const FILE: &str = "network.json";

pub(crate) fn identity_error(error: &str) -> bool {
    matches!(error, INVALID | CHANGED | relay::INVALID)
}

fn endpoint(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    let secure = value.strip_prefix("https://");
    let address = secure.unwrap_or(value);
    let authority = address.strip_suffix('/').unwrap_or(address);
    if authority.is_empty()
        || authority.contains(['/', '\\', '@', '#', '?'])
        || authority
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(INVALID.into());
    }
    let url = url::Url::parse(&format!("https://{authority}")).map_err(|_| INVALID)?;
    let host = url.host_str().ok_or(INVALID)?;
    let port = if secure.is_none()
        && !authority
            .rsplit_once(']')
            .map_or(authority, |(_, tail)| tail)
            .contains(':')
    {
        8443
    } else {
        url.port_or_known_default().ok_or(INVALID)?
    };
    if port == 0 {
        return Err(INVALID.into());
    }
    Ok(format!("{host}:{port}"))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Peer {
    pub(crate) address: String,
    pub(crate) pin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vps: Option<Transport>,
}

impl Peer {
    pub fn profile(&self) -> [u8; 16] {
        let key = match &self.vps {
            None => format!("{}|{}", self.address, self.pin),
            Some(vps) => format!("vps|{}|{}", vps.id(), self.pin),
        };
        let hash = Sha256::digest(key.as_bytes());
        let mut id = [0; 16];
        id.copy_from_slice(&hash[..16]);
        id
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    host: Option<u16>,
    // HTTP не сохраняется даже после штатного выхода.
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: Option<PhoneHttps>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<diagnostics::DiagnosticConfig>,
    pub peer: Option<Peer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<String>,
    pins: BTreeMap<String, String>,
    ports: BTreeMap<String, u16>,
}

impl Settings {
    pub(crate) fn is_local(&self) -> bool {
        self.host.is_none() && self.peer.is_none()
    }

    pub fn read(data: &Path) -> Result<Self, mw_server::ServerError> {
        let settings: Self = match std::fs::read(data.join(FILE)) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(|_| {
                mw_server::ServerError::Config("Не удалось прочитать network.json".into())
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(source) => {
                return Err(mw_server::ServerError::Io {
                    context: "Не удалось открыть network.json".into(),
                    source,
                });
            }
        };
        let archived=crate::vps::archived_installation(data).map_err(|_|mw_server::ServerError::Config(
            "Не удалось проверить сохранённые сведения о переносе. Восстановите файл vps.json из копии этой установки.".into()
        ))?;
        if archived.is_some() && archived != settings.archived {
            return Err(mw_server::ServerError::Config(
                "База перенесена на VPS. Для подключения восстановите network.json с этого компьютера. Исходная база сохранена и закрыта для записи.".into()
            ));
        }
        if settings.archived.as_ref().is_some_and(|id| {
            settings
                .peer
                .as_ref()
                .and_then(|p| p.vps.as_ref())
                .is_none_or(|v| v.id() != id)
        }) || settings.host == Some(0)
            || (settings.phone.is_some() && settings.host.is_none())
            || settings.peer.as_ref().is_some_and(|p| {
                settings.host.is_some()
                    || endpoint(&p.address).as_ref() != Ok(&p.address)
                    || settings.pins.get(&p.address) != Some(&p.pin)
                    || p.vps.as_ref().is_some_and(|v| !v.valid(&p.address, &p.pin))
                    || p.pin.len() != 64
                    || !p.pin.bytes().all(|c| c.is_ascii_hexdigit())
            })
        {
            return Err(mw_server::ServerError::Config(
                "Проверьте настройки подключения в network.json".into(),
            ));
        }
        Ok(settings)
    }

    fn save(&self, data: &Path) -> std::io::Result<()> {
        let raw = serde_json::to_vec_pretty(self)?;
        crate::files::replace_synced(&data.join(FILE), &raw)
    }

    fn save_settings(&self, data: &Path) -> Result<(), String> {
        self.save(data)
            .map_err(|e| format!("Не удалось сохранить настройки сети: {e}"))
    }

    pub async fn client_listener(
        &mut self,
        data: &Path,
        peer: &Peer,
        local_port: Option<u16>,
    ) -> Result<tokio::net::TcpListener, mw_server::ServerError> {
        use crate::launch::{choose_port, port_is_free, port_taken, random_number};
        use std::net::Ipv4Addr;
        use tokio::net::TcpListener;
        let key = hex::encode(peer.profile());
        if let Some(&port) = self.ports.get(&key)
            && port != 0
            && Some(port) != local_port
            && let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
        {
            return Ok(listener);
        }
        // Собственный источник на каждую пару «адрес + сертификат», даже на системах
        // без поддержки отдельного хранилища WebView. Старые порты не переиспользуем.
        let unused = |port| Some(port) != local_port && !self.ports.values().any(|&p| p == port);
        for _ in 0..32 {
            let port = choose_port(None, random_number, |port| {
                unused(port) && port_is_free(port)
            });
            let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                Ok(listener) => listener,
                Err(e) if port != 0 && port_taken(e.kind()) => continue,
                Err(source) => {
                    return Err(mw_server::ServerError::Io {
                        context: "Не удалось запустить рабочее место".into(),
                        source,
                    });
                }
            };
            let port = listener
                .local_addr()
                .map_err(|source| mw_server::ServerError::Io {
                    context: "Не удалось узнать адрес рабочего места".into(),
                    source,
                })?
                .port();
            if unused(port) {
                if let Some(old) = self.ports.insert(key, port) {
                    self.ports.insert(format!("reserved-{old}"), old);
                }
                self.save_settings(data)
                    .map_err(mw_server::ServerError::Config)?;
                return Ok(listener);
            }
        }
        Err(mw_server::ServerError::Config(
            "Не удалось занять отдельный порт рабочего места".into(),
        ))
    }
}

pub(crate) struct Network {
    kit: Catalog,
    data: PathBuf,
    ui: PathBuf,
    core: Option<Core>,
    state: Mutex<Session>,
    /// Установка и смена режима взаимоисключающие. Остановка сервера берёт только `state`.
    mode_change: Arc<Mutex<()>>,
}

struct Session {
    settings: Settings,
    // Реле сохраняет тот же источник окна до перезапуска, даже после смены маршрута.
    vps_relay: Option<(String, [u8; 16])>,
    host: Option<Host>,
    pending: Option<Peer>,
    problem: Option<String>,
}

/// В локальной базе действует тот же способ входа, что и у встроенного HTTP API.
/// Перед вызовом берём доступ к базе, чтобы сессию не подменил импорт.
async fn local_actor(core: &Core, token: &str) -> Result<mw_core::Actor, String> {
    if token.is_empty() && core.is_open_mode().await.unwrap_or(false) {
        Ok(mw_core::Actor::unrestricted(mw_api::OPEN_MODE_ACTOR))
    } else {
        core.authenticate(token)
            .await
            .map_err(|_| "Войдите в программу".into())
    }
}

impl Network {
    pub(crate) async fn client_listener(
        &self,
        local_port: Option<u16>,
    ) -> Result<(Peer, tokio::net::TcpListener), mw_server::ServerError> {
        let mut state = self.state.lock().await;
        let peer = state.settings.peer.clone().ok_or_else(|| {
            mw_server::ServerError::Config("Не удалось определить адрес мастерской".into())
        })?;
        let listener = state
            .settings
            .client_listener(&self.data, &peer, local_port)
            .await?;
        state.vps_relay = peer
            .vps
            .as_ref()
            .map(|vps| (vps.id().into(), peer.profile()));
        Ok((peer, listener))
    }

    pub(crate) fn change_mode(&self) -> Result<OwnedMutexGuard<()>, String> {
        self.mode_change.clone().try_lock_owned().map_err(|_| {
            "Дождитесь окончания обновления, смены режима сети или подготовки переноса".into()
        })
    }

    pub(crate) async fn backup_folder(&self, token: &str) -> Result<PathBuf, String> {
        let core = self
            .core
            .as_ref()
            .ok_or("Папка копий доступна на компьютере мастерской")?;
        let _access = core.try_hold_api_access().map_err(|e| e.to_string())?;
        let actor = local_actor(core, token).await?;
        core.backup_folder(&actor)
            .map_err(|_| "Нет доступа к папке резервных копий".into())
    }

    /// На рабочем месте и при доступе только для чтения остаёмся в диалоге MyWork.
    /// Номер заказа, сеанс и подпапку проверяет то же ядро, что обслуживает окно.
    pub(crate) async fn work_folder(
        &self,
        token: &str,
        id: i64,
        subfolder: &str,
    ) -> Result<Option<PathBuf>, String> {
        let _mode = self.change_mode()?;
        let Some(core) = &self.core else {
            return Ok(None);
        };
        if self.state.lock().await.settings.peer.is_some() {
            return Err("Дождитесь перезапуска после смены режима сети".into());
        }
        let _access = core.try_hold_api_access().map_err(|e| e.to_string())?;
        let actor = local_actor(core, token).await?;
        match core.order_subfolder(&actor, id, subfolder).await {
            Ok(path) => crate::system::work_folder_path(&path).map(Some),
            Err(mw_core::CoreError::Forbidden(_)) => Ok(None),
            Err(mw_core::CoreError::NotFound { .. }) => Err("Заказ или папка не найдены".into()),
            Err(_) => Err("Не удалось открыть папку заказа. Обновите список файлов".into()),
        }
    }

    pub async fn start(
        data: &Path,
        ui: &Path,
        core: Option<Core>,
        settings: Settings,
    ) -> Arc<Self> {
        let kit = Catalog::open(data).await;
        let mut state = Session {
            settings,
            vps_relay: None,
            host: None,
            pending: None,
            problem: None,
        };
        if let (Some(core), Some(port)) = (&core, state.settings.host) {
            match Host::start_with_catalog(core, data, ui, port, false, kit.clone()).await {
                Ok(mut host) => {
                    if let Some(phone) = &state.settings.phone {
                        match PreparedPhone::https(port, core, data, phone).await {
                            Ok(ready) => host.attach(core, ready),
                            Err(problem) => host.phone_problem = Some(problem),
                        }
                    }
                    host.restore_diagnostics(&mut state.settings, data).await;
                    state.host = Some(host);
                }
                Err(message) => {
                    tracing::warn!("Хост не запущен: {message}");
                    state.problem = Some(message);
                }
            }
        }
        Arc::new(Self {
            kit,
            data: data.into(),
            ui: ui.into(),
            core,
            state: Mutex::new(state),
            mode_change: Arc::default(),
        })
    }

    pub async fn stop(&self) {
        if let Some(host) = self.state.lock().await.host.take() {
            host.stop().await;
        }
    }
}

/// Сохраняем до штатной остановки сервера. При отказе установки блокировки снимаются
/// вместе с этим значением, готовая копия остаётся доступной для восстановления.
#[must_use]
pub(crate) struct UpdateGuard {
    pub(crate) backup: Option<PathBuf>,
    _database: Option<(OwnedRwLockWriteGuard<()>, mw_core::backups::BackupGuard)>,
    _mode: OwnedMutexGuard<()>,
}

/// Режим, для которого сотрудник подтвердил установку или подготовку копии.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum UpdateMode {
    Local,
    Host,
    Client,
}

impl Network {
    pub(crate) async fn update_mode(&self) -> UpdateMode {
        let state = self.state.lock().await;
        // Если порт не удалось занять, хост всё равно включится при следующем запуске.
        if state.host.is_some() || state.settings.host.is_some() {
            UpdateMode::Host
        } else if state.settings.peer.is_some() {
            UpdateMode::Client
        } else {
            UpdateMode::Local
        }
    }

    /// Под блокировкой смены режима сверяем подтверждение окна с настройками этого компьютера.
    async fn update_core(&self, confirmed: UpdateMode) -> Result<Option<&Core>, String> {
        let mode = self.update_mode().await;
        if mode != confirmed {
            return Err("Режим работы изменился. Проверьте условия установки ещё раз.".into());
        }
        match (mode, self.core.as_ref()) {
            (UpdateMode::Client, None) => Ok(None),
            (UpdateMode::Local | UpdateMode::Host, Some(core)) => Ok(Some(core)),
            _ => Err("Дождитесь перезапуска после смены режима сети".into()),
        }
    }

    /// Предварительная проверка ничего не копирует. На рабочем месте обновляется
    /// только сама программа, сессия сервера здесь не используется.
    pub(crate) async fn check_update(
        &self,
        token: &str,
        confirmed: UpdateMode,
    ) -> Result<(), String> {
        let _mode = self.change_mode()?;
        if let Some(core) = self.update_core(confirmed).await? {
            let _access = core.try_hold_api_access().map_err(|e| e.to_string())?;
            local_actor(core, token)
                .await?
                .require(Permission::SettingsManage)
                .map_err(|_| "Для обновления нужны права «Настройки»")?;
        }
        Ok(())
    }

    /// Основное окно, рабочие места и телефоны используют одну блокировку базы. Оставляем
    /// хост до штатного выхода, чтобы при отказе установщика доступ вернулся сразу,
    /// а после перезапуска программа прочитала прежние настройки хоста и HTTPS.
    pub(crate) async fn prepare_update(
        &self,
        token: &str,
        confirmed: UpdateMode,
    ) -> Result<UpdateGuard, String> {
        let mode = self.change_mode()?;
        let Some(core) = self.update_core(confirmed).await? else {
            return Ok(UpdateGuard {
                backup: None,
                _database: None,
                _mode: mode,
            });
        };
        let access = core.reserve_replacement().map_err(
            |_| "База занята. Дождитесь окончания запросов или импорта и повторите обновление",
        )?;
        let actor = local_actor(core, token).await?;
        let (dir, backup) = core.backup_before_update(&actor).await.map_err(|error| {
            match error {
                mw_core::CoreError::Forbidden(_) => "Для обновления нужны права «Настройки»".into(),
                mw_core::CoreError::Unavailable(message) => message.to_owned(),
                mw_core::CoreError::InUse(message) => message,
                _ => {
                    tracing::warn!(%error, "не удалось подготовить копию перед обновлением");
                    "Обновление отменено. Не удалось сделать проверенную копию базы и вложений. Проверьте раздел «Резервные копии» и свободное место.".into()
                }
            }
        })?;
        Ok(UpdateGuard {
            backup: Some(dir),
            _database: Some((access, backup)),
            _mode: mode,
        })
    }
}

#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub(crate) enum Status {
    Local {
        addresses: Vec<String>,
        problem: Option<String>,
        saved_vps: Option<String>,
    },
    Host {
        port: u16,
        addresses: Vec<String>,
        code: String,
        discoverable: bool,
        http: Option<LanHttp>,
        phone: Option<PhoneStatus>,
        phone_problem: Option<String>,
    },
    Client {
        vps_private: bool,
        vps_owner: bool,
        vps_archived: bool,
        address: String,
        code: String,
    },
}

impl Session {
    fn status(&self) -> Status {
        if let Some(host) = &self.host {
            let port = host.port;
            Status::Host {
                port,
                addresses: discovery::addresses()
                    .iter()
                    .map(|nic| format!("{}:{port}", nic.ip))
                    .collect(),
                code: tls::code(&host.pin),
                discoverable: host.discoverable,
                http: host.http_config(),
                phone: host.https_status().cloned(),
                phone_problem: host.phone_problem.clone(),
            }
        } else if let Some(peer) = &self.settings.peer {
            Status::Client {
                vps_owner: false,
                vps_private: matches!(peer.vps, Some(Transport::Private { .. })),
                vps_archived: self.settings.archived.is_some(),
                address: peer.address.clone(),
                code: tls::code(&peer.pin),
            }
        } else {
            Status::Local {
                saved_vps: None,
                addresses: discovery::addresses()
                    .iter()
                    .map(|nic| format!("{}:8443", nic.ip))
                    .collect(),
                problem: self.problem.clone(),
            }
        }
    }

    fn workshop_status(&self, net: &Network) -> Status {
        let mut status = self.status();
        if let Status::Client { vps_owner, .. } = &mut status
            && let Some(peer) = &self.settings.peer
        {
            *vps_owner = crate::vps::owner(net.vps_dir(), peer);
        }
        if let Status::Local { saved_vps, .. } = &mut status
            && self.settings.is_local()
        {
            *saved_vps = crate::vps::saved_address(net);
        }
        status
    }
}

#[tauri::command]
pub(crate) async fn network_status(net: State<'_, Arc<Network>>) -> Result<Status, String> {
    Ok(net.state.lock().await.workshop_status(&net))
}

impl Network {
    async fn manager(&self, token: &str) -> Result<(&Core, OwnedRwLockReadGuard<()>), String> {
        let core = self
            .core
            .as_ref()
            .ok_or("Сначала вернитесь к локальной базе")?;
        Ok((core, Self::manager_access(core, token).await?))
    }

    async fn manager_access(core: &Core, token: &str) -> Result<OwnedRwLockReadGuard<()>, String> {
        let access = core.try_hold_api_access().map_err(|e| e.to_string())?;
        let actor = core
            .authenticate(token)
            .await
            .map_err(|_| "Войдите в программу как администратор")?;
        actor
            .require(Permission::SettingsManage)
            .and_then(|()| actor.require(Permission::UsersManage))
            .map_err(
                |_| "Для управления хостом нужны права «Настройки» и «Пользователи и права»",
            )?;
        Ok(access)
    }

    async fn configure_host(
        &self,
        token: &str,
        port: Option<u16>,
        http: Option<LanHttp>,
        phone: Option<PhoneHttps>,
    ) -> Result<Status, String> {
        let _mode = self.change_mode()?;
        let mut state = self.state.lock().await;
        let (core, _access) = self.manager(token).await?;
        if (http.is_some() && phone.is_some())
            || (port.is_none() && (http.is_some() || phone.is_some()))
        {
            return Err("Выберите один способ подключения телефона к хосту".into());
        }
        let mut settings = state.settings.clone();
        settings.host = port;
        settings.phone = phone;
        if let Some(port) = port {
            if port == 0 {
                return Err("Укажите порт от 1 до 65535".into());
            }
            if state.host.is_some() {
                return Err("Сначала отключите режим хоста".into());
            }
            if state.settings.peer.is_some() {
                return Err("Дождитесь перезапуска программы".into());
            }
            let ready = if let Some(http) = http {
                Some(PreparedPhone::http(port, http).await?)
            } else if let Some(phone) = &settings.phone {
                Some(PreparedPhone::https(port, core, &self.data, phone).await?)
            } else {
                None
            };
            let mut host =
                Host::start_with_catalog(core, &self.data, &self.ui, port, false, self.kit.clone())
                    .await?;
            let config = *settings
                .diagnostics
                .get_or_insert_with(|| host.diagnostic_defaults(state.settings.host.is_none()));
            if let Err(e) = settings.save_settings(&self.data) {
                host.stop().await;
                return Err(e);
            }
            if let Some(ready) = ready {
                host.attach(core, ready);
            }
            host.resume_diagnostics(config, settings.phone.as_ref().map(|p| p.port))
                .await;
            state.host = Some(host);
        } else {
            settings.save_settings(&self.data)?;
            if let Some(host) = state.host.take() {
                host.stop().await;
            }
        }
        state.settings = settings;
        state.problem = None;
        Ok(state.workshop_status(self))
    }

    async fn configure_http(&self, token: &str, config: Option<LanHttp>) -> Result<Status, String> {
        let _mode = self.change_mode()?;
        let mut state = self.state.lock().await;
        let (core, _access) = self.manager(token).await?;
        if state.settings.phone.is_some() {
            return Err("Сначала отключите HTTPS для телефона".into());
        }
        let host = state.host.as_mut().ok_or("Сначала включите режим хоста")?;
        if let Some(config) = config {
            host.ensure_free()?;
            host.check_phone_port(config.port)?;
            let ready = PreparedPhone::http(host.port, config).await?;
            host.attach(core, ready);
        } else if host.http_config().is_some() {
            host.stop_phone().await;
        }
        Ok(state.status())
    }

    async fn configure_https(
        &self,
        token: &str,
        config: Option<PhoneHttps>,
    ) -> Result<Status, String> {
        let _mode = self.change_mode()?;
        let mut state = self.state.lock().await;
        let (core, _access) = self.manager(token).await?;
        let mut settings = state.settings.clone();
        settings.phone = config;
        let host = state.host.as_mut().ok_or("Сначала включите режим хоста")?;
        if host.http_config().is_some() {
            return Err("Сначала отключите HTTP для телефона".into());
        }
        if let Some(phone) = &settings.phone {
            host.ensure_free()?;
            host.check_phone_port(phone.port)?;
            let ready = PreparedPhone::https(host.port, core, &self.data, phone).await?;
            settings.save_settings(&self.data)?;
            host.attach(core, ready);
        } else {
            settings.save_settings(&self.data)?;
            host.stop_phone().await;
        }
        state.settings = settings;
        Ok(state.status())
    }

    async fn export_phone_ca(&self, token: &str, parent: &Path) -> Result<String, String> {
        let _mode = self.change_mode()?;
        let state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        let der = state
            .host
            .as_ref()
            .and_then(Host::public_certificate)
            .ok_or("Сначала создайте сертификат для телефона")?;
        lan::export(parent, der)
    }
}

#[tauri::command]
pub(crate) async fn set_host(
    net: State<'_, Arc<Network>>,
    token: String,
    port: Option<u16>,
    http: Option<LanHttp>,
    phone: Option<PhoneHttps>,
) -> Result<Status, String> {
    net.configure_host(&token, port, http, phone).await
}

#[tauri::command]
pub(crate) async fn set_lan_http(
    net: State<'_, Arc<Network>>,
    token: String,
    config: Option<LanHttp>,
) -> Result<Status, String> {
    net.configure_http(&token, config).await
}

#[tauri::command]
pub(crate) async fn set_phone_https(
    net: State<'_, Arc<Network>>,
    token: String,
    config: Option<PhoneHttps>,
) -> Result<Status, String> {
    net.configure_https(&token, config).await
}

#[tauri::command]
pub(crate) async fn export_phone_ca(
    net: State<'_, Arc<Network>>,
    token: String,
    parent: PathBuf,
) -> Result<String, String> {
    net.export_phone_ca(&token, &parent).await
}

impl Network {
    async fn start_pairing(&self, token: &str) -> Result<pairing::Ticket, String> {
        let _mode = self.change_mode()?;
        let state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        let host = state.host.as_ref().ok_or("Сначала включите режим хоста")?;
        host.pairing.issue(token).await
    }

    async fn cancel_pairing(&self, token: &str, id: &str) -> Result<(), String> {
        let state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        if let Some(host) = &state.host {
            host.pairing.cancel(id).await;
        }
        Ok(())
    }

    async fn pairing_active(&self, token: &str, id: &str) -> Result<bool, String> {
        let state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        let Some(host) = &state.host else {
            return Ok(false);
        };
        Ok(host.pairing.active(id, token).await)
    }
}

#[tauri::command]
pub(crate) async fn start_desktop_pairing(
    net: State<'_, Arc<Network>>,
    token: String,
) -> Result<pairing::Ticket, String> {
    net.start_pairing(&token).await
}

#[tauri::command]
pub(crate) async fn cancel_desktop_pairing(
    net: State<'_, Arc<Network>>,
    token: String,
    id: String,
) -> Result<(), String> {
    net.cancel_pairing(&token, &id).await
}

#[tauri::command]
pub(crate) async fn desktop_pairing_active(
    net: State<'_, Arc<Network>>,
    token: String,
    id: String,
) -> Result<bool, String> {
    net.pairing_active(&token, &id).await
}

#[tauri::command]
pub(crate) async fn find_workshops() -> Result<Vec<discovery::Workshop>, String> {
    discovery::discover()
        .await
        .map_err(|_| "Поиск в сети недоступен. Введите адрес мастерской вручную".into())
}

#[derive(Serialize)]
pub(crate) struct Candidate {
    address: String,
    code: String,
    known: bool,
    changed: bool,
    vps: bool,
}

impl Session {
    fn active(&self, address: &str) -> bool {
        self.settings
            .peer
            .as_ref()
            .is_some_and(|peer| peer.address == address)
    }

    fn inspect(&mut self, peer: Peer) -> Result<Candidate, String> {
        self.pending = None;
        let old = self.settings.pins.get(&peer.address);
        if let Some(previous) = old
            && previous != &peer.pin
        {
            crate::support::network(
                true,
                format!(
                    "TLS {} · сохранённый отпечаток {previous}, получен {}",
                    peer.address, peer.pin
                ),
            );
            if self.active(&peer.address) {
                return Err(format!(
                    "{CHANGED} Для сброса вернитесь к локальной базе с отметкой «Забыть сертификат этой мастерской»."
                ));
            }
            // Запрос подключения не получит этот сертификат даже при вызове
            // команды напрямую. После удаления нужна новая проверка адреса.
            return Ok(Candidate {
                address: peer.address,
                code: tls::code(previous),
                known: false,
                changed: true,
                vps: peer.vps.is_some(),
            });
        }
        let candidate = Candidate {
            address: peer.address.clone(),
            code: tls::code(&peer.pin),
            known: old.is_some(),
            changed: false,
            vps: peer.vps.is_some(),
        };
        self.pending = Some(peer);
        Ok(candidate)
    }

    fn forget(&mut self, data: &Path, address: &str, code: &str) -> Result<(), String> {
        if self.active(address) {
            return Err("Для сброса текущего подключения вернитесь к локальной базе".into());
        }
        if self
            .settings
            .pins
            .get(address)
            .is_none_or(|old| tls::code(old) != code)
        {
            return Err("Сохранённый сертификат изменился. Заново проверьте адрес".into());
        }
        let mut settings = self.settings.clone();
        settings.pins.remove(address);
        settings.save_settings(data)?;
        self.settings = settings;
        self.pending = None;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn inspect_workshop(
    net: State<'_, Arc<Network>>,
    address: String,
    support_id: Option<String>,
) -> Result<Candidate, String> {
    crate::support::connection(support_id.as_deref(), async {
        let peer = vps::inspect(address.trim()).await?;
        net.state.lock().await.inspect(peer)
    })
    .await
}

#[tauri::command]
pub(crate) async fn forget_workshop(
    net: State<'_, Arc<Network>>,
    address: String,
    code: String,
) -> Result<(), String> {
    net.state.lock().await.forget(&net.data, &address, &code)
}

#[tauri::command]
pub(crate) async fn use_workshop(
    net: State<'_, Arc<Network>>,
    app: AppHandle,
    address: String,
    code: String,
    pin: Option<String>,
    manual: Option<bool>,
    support_id: Option<String>,
) -> Result<(), String> {
    let _mode = net.change_mode()?;
    crate::support::connection(
        support_id.as_deref(),
        net.select_workshop(&address, &code, pin.as_deref(), manual.unwrap_or(false)),
    )
    .await?;
    crate::system::restart_app(app);
    Ok(())
}

impl Network {
    async fn select_workshop(
        &self,
        address: &str,
        code: &str,
        pin: Option<&str>,
        manual: bool,
    ) -> Result<(), String> {
        let mut state = self.state.lock().await;
        if state.host.is_some() {
            return Err("Сначала отключите режим хоста".into());
        }
        if state.settings.archived.is_some() {
            return Err("Сначала завершите возврат мастерской с VPS.".into());
        }
        // Держим тот же проверенный адрес и полный отпечаток до записи. При
        // ошибке можно ввести новый код, не повторяя поиск в сети.
        let mut peer = state
            .pending
            .as_ref()
            .filter(|p| p.address == address && tls::code(&p.pin) == code)
            .ok_or("Заново проверьте адрес и код мастерской")?
            .clone();
        let saved = state.settings.pins.get(address);
        let verified = async {
            if saved.is_some_and(|p| *p != peer.pin) {
                return Err(CHANGED.into());
            }
            match (pin, manual) {
                (Some(digits), false) => pairing::verify(&peer, digits).await?,
                (None, true) => {}
                (None, false) if saved.is_some() => {}
                _ => return Err("Введите шесть цифр или выберите ручную сверку.".into()),
            }
            peer.finish_inspection().await
        }
        .await;
        if let Err(reason) = verified {
            if reason == CHANGED {
                state.pending = None;
                return Err("certificate_changed".into());
            }
            return Err(reason);
        }
        let mut settings = state.settings.clone();
        settings.pins.insert(peer.address.clone(), peer.pin.clone());
        settings.peer = Some(peer);
        settings.host = None;
        settings.phone = None;
        settings.save_settings(&self.data)?;
        state.settings = settings;
        state.pending = None;
        Ok(())
    }
}

#[tauri::command]
pub(crate) async fn leave_workshop(
    net: State<'_, Arc<Network>>,
    app: AppHandle,
    forget: bool,
) -> Result<(), String> {
    let _mode = net.change_mode()?;
    let mut state = net.state.lock().await;
    let mut settings = state.settings.clone();
    if settings.archived.is_some() {
        return Err("Локальная копия устарела. Для перехода нужны последние данные с VPS.".into());
    }
    let peer = settings
        .peer
        .take()
        .ok_or("Уже используется локальная база")?;
    if forget {
        settings.pins.remove(&peer.address);
    }
    settings.save_settings(&net.data)?;
    state.settings = settings;
    drop(state);
    crate::system::restart_app(app);
    Ok(())
}

impl Network {
    async fn prepare_transfer(
        &self,
        token: &str,
        parent: &Path,
    ) -> Result<(String, mw_core::TransferReport), String> {
        let _mode = self.change_mode()?;
        let core = self
            .core
            .as_ref()
            .ok_or("Сначала вернитесь к локальной базе")?;
        // Остановка должна дойти до сервера и отменить копирование.
        // Режим и доступ к базе остаются закреплены до конца переноса.
        {
            let state = self.state.lock().await;
            if state.host.is_some() || state.settings.peer.is_some() {
                return Err("Для переноса отключите режим хоста и откройте локальную базу".into());
            }
        }
        let _access = core.try_hold_api_access().map_err(|e| e.to_string())?;
        let actor = core
            .authenticate(token)
            .await
            .map_err(|_| "Войдите под именем администратора")?;
        let folder = parent.join(format!(
            "mywork-transfer-{}",
            core.now().format("%Y%m%d-%H%M%S")
        ));
        let report = core
            .export_workshop(&actor, &folder)
            .await
            .map_err(|e| match e {
                mw_core::CoreError::Db(_) => "Не удалось проверить записи базы при переносе".into(),
                other => other.to_string(),
            })?;
        Ok((folder.display().to_string(), report))
    }
}

#[tauri::command]
pub(crate) async fn prepare_transfer(
    net: State<'_, Arc<Network>>,
    token: String,
    parent: PathBuf,
) -> Result<(String, mw_core::TransferReport), String> {
    net.prepare_transfer(&token, &parent).await
}
