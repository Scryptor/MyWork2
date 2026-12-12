//! Дополнительный HTTPS-порт обслуживает то же ядро. Закрывается отдельно от локального сервера.
use super::{discovery, tls};
use axum::extract::ConnectInfo;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use mw_api::ApiConfig;
use mw_core::Core;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

pub(super) struct Host {
    pub port: u16,
    pub pin: String,
    pub discoverable: bool,
    shutdown: CancellationToken,
    serving: JoinHandle<()>,
}

impl Host {
    pub async fn start(
        core: &Core,
        data: &Path,
        ui: &Path,
        port: u16,
        local_test: bool,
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
        let router = mw_api::router(core.clone(), config);
        let stop = shutdown.clone();
        let core = core.clone();
        let discovery = if local_test {
            None
        } else {
            discovery::listener().await.ok()
        };
        let discoverable = discovery.is_some();
        let serving = tokio::spawn(async move {
            let mut active = JoinSet::new();
            if let Some(udp) = discovery {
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
                        if !local_test && !matches!(peer.ip(), std::net::IpAddr::V4(ip) if discovery::local(ip) || ip.is_loopback()) {
                            continue;
                        }
                        let acceptor = identity.acceptor.clone();
                        let api = router.clone().layer(axum::Extension(ConnectInfo(peer)));
                        let done = stop.clone();
                        active.spawn(async move {
                            let stream = tokio::select! {
                                _ = done.cancelled() => return,
                                result = timeout(Duration::from_secs(6), acceptor.accept(tcp)) => result,
                            };
                            let Ok(Ok(stream)) = stream else { return };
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
                        });
                    }
                }
            }
            drop(listener);
            while active.join_next().await.is_some() {}
        });
        Ok(Self {
            port,
            pin: identity.pin,
            discoverable,
            shutdown,
            serving,
        })
    }

    pub async fn stop(self) {
        self.shutdown.cancel();
        let _ = self.serving.await;
    }
}
