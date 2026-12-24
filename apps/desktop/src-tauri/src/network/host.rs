//! Основной HTTPS для рабочих мест и один необязательный порт для телефона.
//! У каждого своя остановка подписок, у обоих одна база и общий лимит попыток входа.
use super::diagnostics::{Distribution, LocalAddress, Receiver, package::Catalog};
use super::{LanHttp, PhoneHttps, PhoneStatus, discovery, lan, pairing::Pairing, phone_tls, tls};
use axum::{Router, extract::ConnectInfo};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use mw_api::ApiConfig;
use mw_core::Core;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, UdpSocket};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

pub(super) struct Host {
    pub port: u16,
    pub pin: String,
    pub pairing: Pairing,
    pub diagnostics: Receiver,
    pub distribution: Distribution,
    pub discoverable: bool,
    pub phone_problem: Option<String>,
    config: ApiConfig,
    desktop: Serving,
    phone: Option<Phone>,
}

struct Phone {
    mode: PhoneMode,
    serving: Serving,
}

enum PhoneMode {
    Http(LanHttp),
    Https(PhoneStatus, Vec<u8>),
}

pub(super) struct Serving {
    shutdown: CancellationToken,
    task: JoinHandle<()>,
}

/// Резервируем порт и проверяем сертификат до включения сети и записи настроек.
/// Пока хост не принял этот объект, запросы с телефона не обслуживаются.
pub(super) struct PreparedPhone {
    listener: TcpListener,
    mask: Ipv4Addr,
    mode: PhoneMode,
    tls: Option<TlsAcceptor>,
}

impl PreparedPhone {
    pub async fn http(port: u16, http: LanHttp) -> Result<Self, String> {
        let addr = lan::Address {
            ip: http.ip,
            port: http.port,
        };
        let (listener, mask) = addr.bind(port).await?;
        Self::plain(listener, mask, http.photos_only)
    }

    pub async fn https(
        port: u16,
        core: &Core,
        data: &Path,
        https: &PhoneHttps,
    ) -> Result<Self, String> {
        let addr = lan::Address {
            ip: https.ip,
            port: https.port,
        };
        let (listener, mask) = addr.bind(port).await?;
        let identity = https.identity(data, core)?;
        Self::secure(listener, mask, identity, https.hostname()?)
    }

    pub(super) fn plain(
        listener: TcpListener,
        mask: Ipv4Addr,
        photos_only: bool,
    ) -> Result<Self, String> {
        let address = bound_address(&listener)?;
        let mode = PhoneMode::Http(LanHttp {
            ip: address.ip,
            port: address.port,
            photos_only,
        });
        Ok(Self {
            listener,
            mask,
            mode,
            tls: None,
        })
    }

    pub(super) fn secure(
        listener: TcpListener,
        mask: Ipv4Addr,
        identity: phone_tls::Identity,
        hostname: String,
    ) -> Result<Self, String> {
        let address = bound_address(&listener)?;
        let status = PhoneStatus {
            ip: address.ip,
            port: address.port,
            hostname,
            fingerprint: (!identity.certificate.is_empty())
                .then(|| super::fingerprint(&identity.certificate)),
        };
        let mode = PhoneMode::Https(status, identity.certificate);
        Ok(Self {
            listener,
            mask,
            mode,
            tls: Some(identity.acceptor),
        })
    }
}

impl Host {
    #[cfg(test)]
    pub async fn start(
        core: &Core,
        data: &Path,
        ui: &Path,
        port: u16,
        local_test: bool,
    ) -> Result<Self, String> {
        Self::start_with_catalog(
            core,
            data,
            ui,
            port,
            local_test,
            Catalog::restore(data, None, ""),
        )
        .await
    }

    pub async fn start_with_catalog(
        core: &Core,
        data: &Path,
        ui: &Path,
        port: u16,
        local_test: bool,
        kit: Catalog,
    ) -> Result<Self, String> {
        if core
            .is_open_mode()
            .await
            .map_err(|_| "Не удалось проверить пользователей")?
        {
            return Err("Создайте администратора с паролем и войдите в программу".into());
        }
        let bind = if local_test {
            Ipv4Addr::LOCALHOST
        } else {
            Ipv4Addr::UNSPECIFIED
        };
        let listener = TcpListener::bind((bind, port))
            .await
            .map_err(|_| format!("Не удалось занять порт {port}. Выберите другой порт"))?;
        let port = listener
            .local_addr()
            .map_err(|_| "Не удалось узнать порт хоста")?
            .port();
        let identity = tls::identity(data)?;
        let shutdown = core.shutdown_token();
        // Даже при проверке через localhost этот слушатель сетевой. У него нет
        // режима без входа, доступа к локальным папкам и восстановлению копий.
        let config = ApiConfig::for_listen_addr((Ipv4Addr::UNSPECIFIED, port).into())
            .with_ui_dir(Some(ui.into()))
            .with_disconnect(shutdown.clone());
        // Код рабочего места доступен только на основном HTTPS. В attach() для
        // телефона строится другой экземпляр роутера без этой операции.
        let pairing = Pairing::new(core, &identity.pin);
        let router = pairing.route(mw_api::router(core.clone(), config.clone()));
        let diagnostics = Receiver::new(core, shutdown.clone());
        let router = diagnostics.route(router);
        let discovery = if local_test {
            None
        } else {
            discovery::listener()
                .await
                .ok()
                .map(|udp| (udp, core.clone(), port))
        };
        Ok(Self {
            port,
            pin: identity.pin,
            pairing,
            diagnostics,
            distribution: Distribution::new(kit, shutdown.child_token(), local_test),
            discoverable: discovery.is_some(),
            phone_problem: None,
            config,
            desktop: Serving::start(
                listener,
                router,
                shutdown,
                Some(identity.acceptor),
                None,
                discovery,
            ),
            phone: None,
        })
    }

    pub fn http_config(&self) -> Option<LanHttp> {
        match &self.phone.as_ref()?.mode {
            PhoneMode::Http(config) => Some(*config),
            _ => None,
        }
    }

    pub fn https_status(&self) -> Option<&PhoneStatus> {
        match &self.phone.as_ref()?.mode {
            PhoneMode::Https(status, _) => Some(status),
            _ => None,
        }
    }

    pub fn public_certificate(&self) -> Option<&[u8]> {
        match &self.phone.as_ref()?.mode {
            PhoneMode::Https(_, der) if !der.is_empty() => Some(der),
            _ => None,
        }
    }

    pub(super) fn ensure_free(&self) -> Result<(), String> {
        if self.phone.is_some() {
            Err("Сначала отключите прежний доступ для телефона".into())
        } else {
            Ok(())
        }
    }

    pub(super) fn attach(&mut self, core: &Core, phone: PreparedPhone) {
        let PreparedPhone {
            listener,
            mask,
            mode,
            tls,
        } = phone;
        let (ip, port, name, photos_only) = match &mode {
            PhoneMode::Http(http) => (http.ip, http.port, http.ip.to_string(), http.photos_only),
            PhoneMode::Https(status, _) => (status.ip, status.port, status.hostname.clone(), false),
        };
        let shutdown = self.desktop.shutdown.child_token();
        let config = self.config.clone().with_disconnect(shutdown.clone());
        let host = lan::authority(&name, port, tls.is_some());
        let router = lan::restrict(
            mw_api::router(core.clone(), config),
            host,
            tls.is_some(),
            photos_only,
        );
        let subnet = Some((lan::Address { ip, port }, mask));
        let serving = Serving::start(listener, router, shutdown, tls, subnet, None);
        self.phone = Some(Phone { mode, serving });
        self.phone_problem = None;
    }

    pub async fn stop_phone(&mut self) {
        if let Some(mut phone) = self.phone.take() {
            phone.serving.shutdown.cancel();
            let _ = (&mut phone.serving.task).await;
        }
        self.phone_problem = None;
    }

    pub async fn stop(mut self) {
        self.diagnostics.configure(None);
        self.desktop.shutdown.cancel();
        self.distribution.stop_page().await;
        self.stop_phone().await;
        let _ = (&mut self.desktop.task).await;
    }
}

fn bound_address(listener: &TcpListener) -> Result<lan::Address, String> {
    let Ok(SocketAddr::V4(addr)) = listener.local_addr() else {
        return Err("Не удалось узнать адрес для телефона".into());
    };
    Ok(lan::Address {
        ip: *addr.ip(),
        port: addr.port(),
    })
}

impl Drop for Serving {
    fn drop(&mut self) {
        // Отмена команды во время смены режима не должна оставить порт открытым.
        self.shutdown.cancel();
    }
}

impl Serving {
    pub(super) fn page(
        listener: TcpListener,
        router: Router,
        shutdown: CancellationToken,
        address: lan::Address,
        mask: Ipv4Addr,
    ) -> Self {
        Self::start(
            listener,
            router,
            shutdown,
            None,
            Some((address, mask)),
            None,
        )
    }

    pub(super) fn live(&self) -> bool {
        !self.shutdown.is_cancelled() && !self.task.is_finished()
    }

    pub(super) async fn stop_page(mut self) {
        // Раздача не меняет базу. Медленный клиент не должен задержать
        // смену интерфейса или выход из MyWork.
        self.shutdown.cancel();
        self.task.abort();
        let _ = (&mut self.task).await;
    }

    fn start(
        listener: TcpListener,
        router: Router,
        shutdown: CancellationToken,
        tls: Option<TlsAcceptor>,
        subnet: Option<(lan::Address, Ipv4Addr)>,
        discovery: Option<(UdpSocket, Core, u16)>,
    ) -> Self {
        let stop = shutdown.clone();
        let task = tokio::spawn(async move {
            let mut active = JoinSet::new();
            if let Some((udp, core, port)) = discovery {
                let done = stop.clone();
                active.spawn(async move {
                    tokio::select! {
                        _ = done.cancelled() => {},
                        _ = discovery::respond(udp, core, port) => {},
                    }
                });
            }
            loop {
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => break,
                    Some(_) = active.join_next(), if !active.is_empty() => {},
                    accepted = listener.accept(), if active.len() < 128 => {
                        let Ok((tcp, peer)) = accepted else {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        };
                        let IpAddr::V4(ip) = peer.ip() else { continue };
                        let allowed = match subnet {
                            Some((addr, mask)) => addr.allows_peer(mask, ip),
                            None => discovery::local(ip) || ip.is_loopback(),
                        };
                        if !allowed { continue; }
                        let acceptor = tls.clone();
                        let Ok(local) = tcp.local_addr() else { continue };
                        let api = router.clone()
                            .layer(axum::Extension(ConnectInfo(peer)))
                            .layer(axum::Extension(LocalAddress(local)));
                        let done = stop.clone();
                        active.spawn(async move {
                            if let Some(acceptor) = acceptor {
                                let stream = tokio::select! {
                                    _ = done.cancelled() => return,
                                    result = timeout(Duration::from_secs(6), acceptor.accept(tcp)) => result,
                                };
                                let Ok(Ok(stream)) = stream else { return };
                                serve(stream, api, done).await;
                            } else {
                                serve(tcp, api, done).await;
                            }
                        });
                    }
                }
            }
            drop(listener);
            while active.join_next().await.is_some() {}
        });
        Self { shutdown, task }
    }
}

async fn serve(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    api: Router,
    done: CancellationToken,
) {
    let connection = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(10))
        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(api))
        .with_upgrades();
    tokio::pin!(connection);
    tokio::select! {
        _ = &mut connection => {},
        _ = done.cancelled() => {
            connection.as_mut().graceful_shutdown();
            let _ = timeout(mw_api::REQUEST_TIMEOUT, connection).await;
        }
    }
}
