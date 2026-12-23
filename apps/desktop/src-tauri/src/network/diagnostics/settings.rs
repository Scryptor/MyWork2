//! Привязка к одному адресу сети мастерской. Явное изменение сохраняем
//! только после проверки адреса и резервирования нового порта.
use super::{
    Subnet,
    package::{Catalog, PackageInfo},
    page,
};
use crate::network::{
    Settings, discovery,
    host::{Host, Serving},
    lan, ports, tls,
};
use if_addrs::Ifv4Addr;
use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, path::Path};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const DEFAULT_PORT: u16 = 37410;
const CHOOSE: &str = "Выберите сеть мастерской и примените настройки.";
const CHANGED: &str =
    "Адрес или маска сети изменились. Сверьте сеть мастерской и примените настройки.";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(deny_unknown_fields)]
pub(crate) struct Adapter {
    pub ip: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl Adapter {
    pub fn list(interfaces: &[Ifv4Addr]) -> Vec<Self> {
        let mut valid: Vec<_> = interfaces
            .iter()
            .filter_map(|nic| {
                Subnet::find(nic.ip, interfaces).map(|s| Self {
                    ip: s.ip,
                    mask: s.mask,
                })
            })
            .collect();
        valid.sort_unstable();
        valid.dedup();
        valid
    }
    fn matches(self, subnet: Subnet) -> bool {
        self.ip == subnet.ip && self.mask == subnet.mask
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct DiagnosticConfig {
    pub adapter: Option<Adapter>,
    pub port: u16,
    pub receive: bool,
    pub share: bool,
}

impl DiagnosticConfig {
    pub fn initial(new_host: bool, adapters: &[Adapter]) -> Self {
        Self {
            adapter: match adapters {
                [one] => Some(*one),
                _ => None,
            },
            port: DEFAULT_PORT,
            receive: new_host,
            share: true,
        }
    }

    fn enabled(self) -> bool {
        self.receive || self.share
    }
}

#[derive(Serialize)]
pub(crate) struct DiagnosticStatus {
    pub config: DiagnosticConfig,
    pub adapters: Vec<Adapter>,
    pub receive_address: Option<String>,
    pub page_url: Option<String>,
    pub code: String,
    pub fingerprint: String,
    pub problem: Option<String>,
    pub package: Option<PackageInfo>,
    pub package_problem: Option<String>,
}

struct Page {
    subnet: Subnet,
    port: u16,
    serving: Serving,
}

pub(crate) struct Distribution {
    pub catalog: Catalog,
    page: Option<Page>,
    shutdown: CancellationToken,
    problem: Option<String>,
    #[cfg(test)]
    isolated: Option<Vec<Adapter>>,
}

impl Distribution {
    pub async fn new(data: &Path, shutdown: CancellationToken, _local_test: bool) -> Self {
        let dir = data.to_path_buf();
        let catalog = tokio::task::spawn_blocking(move || Catalog::load(&dir))
            .await
            .unwrap_or_else(|_| Catalog::unavailable());
        Self {
            catalog,
            page: None,
            shutdown,
            problem: None,
            #[cfg(test)]
            isolated: _local_test.then(Vec::new),
        }
    }

    #[cfg(test)]
    pub fn test_network(&mut self, adapters: &[Adapter]) {
        assert!(self.isolated.is_some());
        self.isolated = Some(adapters.to_vec());
    }

    fn adapters(&self) -> Vec<Adapter> {
        #[cfg(test)]
        if let Some(adapters) = &self.isolated {
            return adapters.clone();
        }
        Adapter::list(&discovery::addresses())
    }

    fn selected(&self, config: DiagnosticConfig) -> Result<Option<Subnet>, String> {
        if !config.enabled() {
            return Ok(None);
        }
        let adapter = config.adapter.ok_or(CHOOSE)?;
        #[cfg(test)]
        if let Some(adapters) = &self.isolated {
            return if adapters.contains(&adapter) {
                Ok(Some(Subnet::isolated(adapter.ip, adapter.mask)))
            } else {
                Err(CHANGED.into())
            };
        }
        let subnet = Subnet::find(adapter.ip, &discovery::addresses())
            .filter(|s| adapter.matches(*s))
            .ok_or(CHANGED)?;
        Ok(Some(subnet))
    }

    pub fn port(&self) -> Option<u16> {
        self.page.as_ref().map(|p| p.port)
    }

    pub async fn stop_page(&mut self) {
        if let Some(page) = self.page.take() {
            page.serving.stop_page().await;
        }
    }

    fn activate(&mut self, subnet: Subnet, listener: TcpListener, port: u16) -> Page {
        let mask = subnet.mask;
        let address = lan::Address {
            ip: bind_ip(subnet),
            port,
        };
        let router = page::router(subnet, port, self.catalog.clone());
        let serving = Serving::page(listener, router, self.shutdown.child_token(), address, mask);
        Page {
            subnet,
            port,
            serving,
        }
    }
}

fn bind_ip(subnet: Subnet) -> Ipv4Addr {
    #[cfg(test)]
    if subnet.isolated {
        return Ipv4Addr::LOCALHOST;
    }
    subnet.ip
}

enum PageChange {
    Keep,
    Stop,
    Listen(Subnet, TcpListener),
}

pub(super) struct Prepared {
    receive: Option<Subnet>,
    page: PageChange,
}

impl Host {
    pub fn diagnostic_defaults(&self, new_host: bool) -> DiagnosticConfig {
        DiagnosticConfig::initial(new_host, &self.distribution.adapters())
    }

    pub async fn restore_diagnostics(&mut self, settings: &mut Settings, data: &Path) {
        let config = match settings.diagnostics {
            Some(saved) => saved,
            None => {
                // Только при первом обновлении старого хоста. Не открываем
                // страницу в новой сети на каждом запуске при сбое записи.
                let initial = self.diagnostic_defaults(false);
                settings.diagnostics = Some(initial);
                if settings.save_settings(data).is_err() {
                    self.distribution.problem = Some(
                        "Не удалось сохранить настройки диагностики. Проверьте доступ к папке данных и примените настройки ещё раз.".into()
                    );
                    return;
                }
                initial
            }
        };
        self.resume_diagnostics(config, settings.phone.as_ref().map(|p| p.port))
            .await;
    }

    fn receiving(&self) -> Option<Subnet> {
        self.diagnostics.active(|s| Ok(s.subnet)).ok()
    }

    async fn suspend_stale(&mut self, adapters: &[Adapter]) {
        let present = |subnet| adapters.iter().any(|a| a.matches(subnet));
        if self.receiving().is_some_and(|s| !present(s)) {
            self.diagnostics.configure(None);
            self.distribution.problem = Some(CHANGED.into());
        }
        if self
            .distribution
            .page
            .as_ref()
            .is_some_and(|p| !present(p.subnet) || !p.serving.live())
        {
            self.distribution.stop_page().await;
            self.distribution.problem = Some(CHANGED.into());
        }
    }

    pub fn check_phone_port(&self, port: u16) -> Result<(), String> {
        if self.distribution.port() == Some(port) {
            return Err(
                "Этот порт занят страницей диагностики. Выберите другой порт для телефона.".into(),
            );
        }
        Ok(())
    }

    async fn prepare_page(
        &self,
        scope: Subnet,
        port: u16,
        saved_phone: Option<u16>,
    ) -> Result<PageChange, String> {
        let phone = self
            .http_config()
            .map(|h| h.port)
            .or_else(|| self.https_status().map(|h| h.port))
            .or(saved_phone);
        let ip = bind_ip(scope);
        let reserved = [self.port, phone.unwrap_or_default()];
        let conflict = || {
            let ports = (DEFAULT_PORT..=DEFAULT_PORT + 8).filter(|p| *p != port);
            match ports::available(ip, ports, &reserved) {
                Some(other) => {
                    format!("Порт {port} занят или недоступен. Попробуйте порт {other}.")
                }
                None => format!("Порт {port} занят или недоступен. Выберите другой порт страницы."),
            }
        };
        if reserved.contains(&port) {
            return Err(conflict());
        }
        if self
            .distribution
            .page
            .as_ref()
            .is_some_and(|p| p.subnet == scope && p.port == port && p.serving.live())
        {
            return Ok(PageChange::Keep);
        }
        let listener = TcpListener::bind((ip, port))
            .await
            .map_err(|_| conflict())?;
        Ok(PageChange::Listen(scope, listener))
    }

    pub(super) async fn prepare_diagnostics(
        &mut self,
        config: DiagnosticConfig,
        saved_phone: Option<u16>,
    ) -> Result<Prepared, String> {
        if config.port == 0 {
            return Err("Укажите порт страницы от 1 до 65535.".into());
        }
        self.suspend_stale(&self.distribution.adapters()).await;
        let subnet = self.distribution.selected(config)?;
        let page = match subnet {
            Some(scope) if config.share => {
                self.prepare_page(scope, config.port, saved_phone).await?
            }
            _ => PageChange::Stop,
        };
        Ok(Prepared {
            receive: subnet.filter(|_| config.receive),
            page,
        })
    }

    pub(super) async fn apply_diagnostics(&mut self, ready: Prepared, port: u16) {
        if self.receiving() != ready.receive {
            self.diagnostics.configure(ready.receive)
        }
        self.distribution.problem = None;
        let next = match ready.page {
            PageChange::Keep => return,
            PageChange::Stop => None,
            PageChange::Listen(scope, listener) => {
                Some(self.distribution.activate(scope, listener, port))
            }
        };
        let old = std::mem::replace(&mut self.distribution.page, next);
        if let Some(old) = old {
            old.serving.stop_page().await;
        }
    }

    /// На старте не мешаем основному хосту и независимому приёму,
    /// если настроенный ранее порт страницы больше не свободен.
    pub async fn resume_diagnostics(&mut self, config: DiagnosticConfig, saved_phone: Option<u16>) {
        match self.prepare_diagnostics(config, saved_phone).await {
            Ok(ready) => self.apply_diagnostics(ready, config.port).await,
            Err(error) => {
                let receive = self
                    .distribution
                    .selected(config)
                    .ok()
                    .flatten()
                    .filter(|_| config.receive);
                self.diagnostics.configure(receive);
                self.distribution.problem = Some(error);
            }
        }
    }

    pub(super) async fn diagnostic_status(&mut self, config: DiagnosticConfig) -> DiagnosticStatus {
        let adapters = self.distribution.adapters();
        self.suspend_stale(&adapters).await;
        let receive_address = self.receiving().map(|s| format!("{}:{}", s.ip, self.port));
        let page_url = self.distribution.page.as_ref().map(|p| {
            format!(
                "http://{}/",
                lan::authority(&p.subnet.ip.to_string(), p.port, false)
            )
        });
        let missing =
            config.receive && receive_address.is_none() || config.share && page_url.is_none();
        let problem = self
            .distribution
            .problem
            .clone()
            .or_else(|| missing.then(|| CHANGED.to_owned()));
        DiagnosticStatus {
            config,
            adapters,
            receive_address,
            page_url,
            problem,
            code: tls::code(&self.pin),
            fingerprint: self.pin.clone(),
            package: self.distribution.catalog.current().map(|p| p.info()),
            package_problem: self.distribution.catalog.problem(),
        }
    }
}
