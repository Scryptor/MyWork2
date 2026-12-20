//! Проверяемые факты установщика. Старые ответы могут не содержать расширения.
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub(crate) struct Issue {
    pub stage: String,
    pub code: String,
    pub resource: String,
    pub source: String,
    pub checked_at: i64,
    pub expected: Option<String>,
    pub actual: Option<String>,
}

impl Issue {
    pub(super) fn record(&self, label: &str) {
        self.record_as(label, true);
    }

    pub(super) fn history(&self, label: &str) {
        self.record_as(&format!("Сохранённая причина · {label}"), false);
    }

    fn record_as(&self, label: &str, failed: bool) {
        super::diagnostics::record(
            failed,
            format!(
                "{label} · {} · {}/{} · {} · ожидалось {} · получено {} · {} (Unix)",
                self.source,
                self.stage,
                self.code,
                self.resource,
                self.expected.as_deref().unwrap_or("—"),
                self.actual.as_deref().unwrap_or("—"),
                self.checked_at
            ),
        );
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Service {
    pub port: u16,
    pub name: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Address {
    pub address: Ipv4Addr,
    pub network: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Inspection {
    pub version: u32,
    pub checked_at: i64,
    pub docker: String,
    pub docker_setup: Option<String>,
    pub engine_version: Option<String>,
    pub compose_version: Option<String>,
    pub running: u32,
    pub stopped: u32,
    pub services: Vec<Service>,
    pub services_status: String,
    pub addresses: Vec<Address>,
    pub addresses_known: bool,
    pub http_port: Option<u16>,
    pub https_port: Option<u16>,
    pub proxy: String,
    pub ufw: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Https {
    pub proxy: String,
    pub status: String,
    pub local: String,
    pub rule: String,
    pub revision: Option<String>,
    pub publication_id: Option<String>,
    pub ip: Option<Ipv4Addr>,
    pub bind: Option<Ipv4Addr>,
    pub source: Option<String>,
    pub https_port: Option<u16>,
    pub ca_sha256: Option<String>,
    pub deadline: Option<i64>,
    #[serde(default, skip_serializing)]
    pub now: Option<i64>,
    pub rollback: String,
    pub rollback_issue: Option<Issue>,
    pub issue: Option<Issue>,
    pub archive_issue: Option<Issue>,
    pub backup_ready: bool,
}
use super::{
    Controller, Phase, Profile, Route, Status, Workstation, diagnostics, locked, new_id,
    session_key,
};
use mw_core::Clock;
use serde_json::{Value, json};

impl Issue {
    pub(crate) fn client(stage: &str, code: &str, target: &str) -> Self {
        Self {
            stage: stage.into(),
            code: code.into(),
            resource: target.into(),
            source: "workstation".into(),
            checked_at: mw_core::SystemClock.now_utc().timestamp(),
            expected: None,
            actual: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Endpoint {
    pub ip: Ipv4Addr,
    pub bind: Ipv4Addr,
    pub source: String,
    pub https_port: u16,
}

fn suitable(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && ip.octets()[0] < 224
}

fn valid_network(net: &str) -> bool {
    let Some((addr, bits)) = net.split_once('/') else {
        return false;
    };
    let (Ok(ip), Ok(prefix)) = (addr.parse::<Ipv4Addr>(), bits.parse::<u32>()) else {
        return false;
    };
    prefix <= 32
        && net == format!("{ip}/{prefix}")
        && (suitable(ip) || ip.is_unspecified() && prefix == 0)
        && u32::from(ip) & u32::MAX.checked_shr(prefix).unwrap_or(0) == 0
}

impl Https {
    pub fn endpoint(&self) -> Option<Endpoint> {
        Some(Endpoint {
            ip: self.ip?,
            bind: self.bind?,
            source: self.source.clone()?,
            https_port: self.https_port?,
        })
    }
    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref().filter(|s| {
            s.len() == 64
                && s.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        })
    }
    pub fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|end| mw_core::SystemClock.now_utc().timestamp() >= end)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
pub(super) struct Approval {
    http_port: u16,
    https_port: Option<u16>,
    docker: String,
    engine_version: Option<String>,
    compose_version: Option<String>,
}

impl Approval {
    pub fn matches_ports(&self, http: u16, https: u16) -> bool {
        self.http_port == http && self.https_port.is_none_or(|selected| selected == https)
    }
}

impl Inspection {
    pub fn approval(&self) -> Result<Approval, String> {
        let http_port = self
            .http_port
            .filter(|p| matches!(*p, 8080 | 18080..=18089))
            .ok_or("occupied")?;
        if self.version != 1
            || !matches!(self.docker.as_str(), "compatible" | "missing")
            || self
                .https_port
                .is_some_and(|p| !matches!(p, 8443 | 18443..=18452))
        {
            return Err("check_failed".into());
        }
        Ok(Approval {
            http_port,
            https_port: self.https_port,
            docker: self.docker.clone(),
            engine_version: self.engine_version.clone(),
            compose_version: self.compose_version.clone(),
        })
    }

    /// Верхнеуровневые поля status описывают сохранённый выбор, а не доступность.
    pub fn staging_port_issue(&self, approval: &Approval) -> Option<Issue> {
        for (resource, selected, found) in [
            ("http", Some(approval.http_port), self.http_port),
            ("https", approval.https_port, self.https_port),
        ] {
            let Some(port) = selected else { continue };
            let taken = self.services.iter().any(|s| s.port == port);
            if taken || found != selected || self.services_status != "checked" {
                let code = if taken || found != selected {
                    "occupied"
                } else {
                    "unverified"
                };
                let mut issue = Issue::client("port", code, resource);
                issue.expected = Some(port.to_string());
                issue.actual = found.filter(|p| *p != port).map(|p| p.to_string());
                return Some(issue);
            }
        }
        None
    }

    /// Включение уже проверенных пакетов разрешено только в своей
    /// незавершённой установке с сохранённым согласием на Docker.
    pub fn can_finish_setup(&self, approval: Option<&Approval>) -> bool {
        self.docker == "compatible"
            || approval.is_some_and(|approved| approved.docker == "missing")
                && (self.docker == "missing"
                    || self.docker == "unknown" && self.docker_setup.as_deref() == Some("enable"))
    }

    pub fn can_publish(&self) -> bool {
        self.approval().is_ok()
            && self.addresses_known
            && self.services_status == "checked"
            && self.https_port.is_some()
            && self.addresses.iter().any(|a| suitable(a.address))
    }

    fn accepts(&self, ip: Ipv4Addr, target: &Endpoint) -> bool {
        self.can_publish()
            && target.ip == ip
            && suitable(ip)
            && Some(target.https_port) == self.https_port
            && suitable(target.bind)
            && self.addresses.iter().any(|a| a.address == target.bind)
            && valid_network(&target.source)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InstallChoice {
    pub review_id: String,
    pub install_docker: bool,
    pub https: Option<Endpoint>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Action {
    Diagnose,
    OpenSsh,
    Publish,
    Migrate,
    Renew,
    Allow,
    Cancel,
    Confirm,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Self::Diagnose => "diagnose",
            Self::OpenSsh => "open_ssh",
            Self::Publish => "publish",
            Self::Migrate => "migrate",
            Self::Renew => "renew",
            Self::Allow => "allow",
            Self::Cancel => "cancel",
            Self::Confirm => "confirm",
        }
    }

    pub fn command(self) -> Result<&'static str, String> {
        Ok(match self {
            Self::Publish | Self::Renew | Self::Migrate => "publish",
            Self::Allow => "allow_https",
            Self::Cancel => "cancel_https",
            Self::Confirm => "confirm_https",
            _ => return Err("invalid".into()),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    kind: Action,
    review_id: Option<String>,
    endpoint: Option<Endpoint>,
}

#[derive(Deserialize)]
#[serde(try_from = "Input")]
pub(crate) struct Selection {
    pub(super) kind: Action,
    pub(super) review_id: Option<String>,
    pub(super) endpoint: Option<Endpoint>,
}
impl TryFrom<Input> for Selection {
    type Error = &'static str;
    fn try_from(input: Input) -> Result<Self, Self::Error> {
        let Input {
            kind,
            review_id,
            endpoint,
        } = input;
        if review_id.as_deref().is_some_and(|s| !super::valid_id(s))
            || review_id.is_some() != (kind != Action::Diagnose)
            || endpoint.is_some() == matches!(kind, Action::OpenSsh | Action::Diagnose)
        {
            return Err("invalid");
        }
        Ok(Self {
            kind,
            review_id,
            endpoint,
        })
    }
}

impl Profile {
    pub fn approve(
        &mut self,
        install_docker: bool,
        endpoint: Option<Endpoint>,
    ) -> Result<(), String> {
        let report = self.inspection.as_ref().ok_or("check_failed")?;
        if install_docker != (report.docker == "missing")
            || endpoint
                .as_ref()
                .is_some_and(|e| !report.accepts(self.proof.target.ip, e))
        {
            return Err("invalid".into());
        }
        let mut approval = report.approval()?;
        // Без публикации tls_port остаётся служебным числом формата 2, как на VPS.
        approval.https_port = endpoint.as_ref().map(|e| e.https_port);
        self.tls_port = approval.https_port.unwrap_or(8443);
        self.approval = Some(approval);
        self.publish = endpoint.is_some();
        self.endpoint = endpoint;
        Ok(())
    }

    pub fn actions(&self) -> Vec<&'static str> {
        let mut actions = vec!["diagnose"];
        if !self.ssh_checked || self.phase != Phase::Active {
            return actions;
        }
        if self.route == Some(Route::Https) {
            actions.push("open_ssh");
        }
        let (Some(report), Some(h)) = (&self.inspection, &self.https) else {
            return actions;
        };
        if h.revision().is_none()
            || h.expired()
            || report.version != 1
            || report.docker != "compatible"
            || report.proxy != h.proxy
            || report.http_port != Some(self.api_port)
        {
            return actions;
        }
        if h.status == "off" && h.proxy == "none" && report.can_publish() {
            actions.push("publish");
            return actions;
        }
        let Some(endpoint) = h.endpoint() else {
            return actions;
        };
        if h.ip != Some(self.proof.target.ip)
            || h.ca_sha256.is_none()
            || h.ca_sha256 != self.root_hash()
            || h.https_port != Some(self.tls_port)
            || report.https_port != h.https_port
        {
            return actions;
        }
        if h.status == "pending"
            && h.proxy == "container"
            && h.publication_id.as_deref().is_some_and(super::valid_id)
        {
            actions.push("cancel");
            if h.local == "ok" && report.accepts(self.proof.target.ip, &endpoint) {
                if self.workstation == Workstation::Ok {
                    actions.push("confirm");
                } else if report.ufw == "active"
                    && h.rule == "available"
                    && self.workstation == Workstation::Failed
                    && self.issue.as_ref().is_some_and(|i| i.stage == "tcp")
                {
                    actions.push("allow");
                }
            }
        }
        if h.status == "confirmed" && matches!(h.proxy.as_str(), "legacy" | "container") {
            let expired = h
                .issue
                .as_ref()
                .is_some_and(|i| i.stage == "certificate" && i.code == "expired");
            if h.local == "ok" || h.local == "failed" && expired {
                actions.push("renew");
            }
            if h.proxy == "legacy"
                && h.local == "ok"
                && self.workstation == Workstation::Ok
                && h.backup_ready
                && report.can_publish()
            {
                actions.push("migrate");
            }
        }
        actions
    }

    pub fn check_target(&self, action: Action, endpoint: &Endpoint) -> Result<(), String> {
        if matches!(action, Action::Publish | Action::Migrate)
            && self
                .inspection
                .as_ref()
                .is_some_and(|i| i.https_port != Some(endpoint.https_port))
        {
            return Err("occupied".into());
        }
        if !self.actions().contains(&action.name()) {
            return Err("denied".into());
        }
        let matches = if matches!(action, Action::Publish | Action::Migrate) {
            self.inspection
                .as_ref()
                .is_some_and(|i| i.accepts(self.proof.target.ip, endpoint))
        } else {
            self.https.as_ref().and_then(|h| h.endpoint()).as_ref() == Some(endpoint)
        };
        if !matches {
            return Err("invalid".into());
        }
        Ok(())
    }

    pub fn change_request(
        &self,
        action: Action,
        endpoint: &Endpoint,
        attempt: &str,
    ) -> Result<Value, String> {
        self.check_target(action, endpoint)?;
        let h = self.https.as_ref().ok_or("check_failed")?;
        let mut request = serde_json::to_value(endpoint).map_err(|_| "invalid")?;
        request["operation_id"] = json!(attempt);
        request["install_id"] = json!(self.id);
        request["revision"] = json!(h.revision().ok_or("check_failed")?);
        if matches!(action, Action::Publish | Action::Renew | Action::Migrate) {
            request["mode"] = json!(if action == Action::Publish {
                "new"
            } else {
                action.name()
            });
            request["ca_sha256"] = json!(self.root_hash().ok_or("wrong_server")?);
        } else {
            request["publication_id"] = json!(h.publication_id.as_deref().ok_or("wrong_server")?);
        }
        Ok(request)
    }

    pub fn failure(&mut self, problem: &str, issue: Issue) {
        self.report_failure(problem, issue, false);
    }

    pub(super) fn report_failure(&mut self, problem: &str, issue: Issue, saved: bool) {
        if saved {
            issue.history("Проверка");
        } else {
            issue.record("Проверка");
            diagnostics::remember_issue(&issue);
        }
        self.issue = Some(Box::new(issue));
        self.problem = Some(problem.into());
        self.link_attempt(&crate::support::operation().unwrap_or_else(|| self.id.clone()));
    }

    pub async fn test_workstation(&mut self) {
        self.published = false;
        self.workstation = Workstation::Unchecked;
        let Some(h) = &self.https else {
            diagnostics::record(
                false,
                "HTTPS с рабочего места не проверялся · сервер не передал состояние публикации",
            );
            return;
        };
        if h.local != "ok" || !matches!(h.status.as_str(), "confirmed" | "pending") {
            let reason = if h.status == "off" {
                "публикация выключена".to_owned()
            } else {
                format!(
                    "публикация {} · проверка на сервере {} · требуется confirmed или pending и локальная проверка ok",
                    h.status, h.local
                )
            };
            diagnostics::record(
                false,
                format!("HTTPS с рабочего места не проверялся · {reason}"),
            );
            return;
        }
        let confirmed = h.status == "confirmed";
        diagnostics::record(
            false,
            format!(
                "HTTPS с рабочего места · {} · /api/v1/server-info",
                self.address()
            ),
        );
        let result = match self.public_peer() {
            Ok(peer) => peer.check_public().await,
            Err(_) => Err(Issue::client("tls", "authority", &self.address())),
        };
        match result {
            Ok(()) => {
                diagnostics::record(false, "HTTPS с рабочего места · мастерская подтверждена");
                self.workstation = Workstation::Ok;
                self.published = confirmed;
            }
            Err(issue) => {
                self.workstation = Workstation::Failed;
                self.failure("publish_failed", issue);
            }
        }
    }
}

/// Одноразовое подтверждение живёт только в сеансе владельца.
pub(super) struct Review {
    id: String,
    session: [u8; 32],
    database: String,
    installation: String,
    proof: super::ssh::HostProof,
    version: Option<String>,
    port: Option<u16>,
    revision: Option<String>,
    actions: Vec<&'static str>,
}

impl Status {
    pub(super) fn invalidate_review(&mut self) {
        self.review_id = None;
        self.actions = vec!["diagnose"];
        self.published = false;
        self.address = None;
        self.invitation = None;
        self.code = None;
        self.ssh_checked = false;
        self.workstation = Workstation::Unchecked;
    }
}

impl Controller {
    /// При отказе в праве или смене базы не показываем прошлое предложение
    /// даже при следующем успешном опросе той же сессии.
    pub(super) fn retire_stale_review(
        &self,
        token: Option<&str>,
        id: &str,
        database: Option<&str>,
    ) {
        let mut review = locked(&self.review);
        let Some(old) = review.as_ref().filter(|old| {
            old.installation == id
                && old.session == session_key(token)
                && Some(old.database.as_str()) != database
        }) else {
            return;
        };
        if let Some((_, view)) = locked(&self.progress).as_mut()
            && view.review_id.as_ref() == Some(&old.id)
        {
            view.invalidate_review();
        }
        *review = None;
    }

    pub(super) fn offer(&self, token: Option<&str>, p: &Profile) -> Result<Status, String> {
        let database = crate::support::maintenance_profile()
            .filter(|id| !id.is_empty())
            .ok_or("denied")?;
        if token.is_none_or(str::is_empty) {
            return Err("denied".into());
        }
        let mut view = p.status("ready");
        let id = new_id()?;
        view.review_id = Some(id.clone());
        view.actions = p.actions();
        *locked(&self.review) = Some(Review {
            id,
            session: session_key(token),
            database,
            installation: p.id.clone(),
            proof: p.proof.clone(),
            version: p.version.clone(),
            port: p.inspection.as_ref().and_then(|i| i.https_port),
            revision: p.https.as_ref().and_then(|h| h.revision.clone()),
            actions: view.actions.clone(),
        });
        *locked(&self.progress) = Some((session_key(token), view.clone()));
        Ok(view)
    }
}

impl Review {
    pub(super) fn consume(
        review: Option<Self>,
        token: Option<&str>,
        p: &Profile,
        id: &str,
        action: &str,
    ) -> Result<(), String> {
        let review = review.ok_or("denied")?;
        if review.session != session_key(token)
            || Some(review.database) != crate::support::maintenance_profile()
            || review.id != id
            || review.installation != p.id
            || review.proof != p.proof
            || !review.actions.contains(&action)
        {
            return Err("denied".into());
        }
        if action != "open_ssh" && review.port != p.inspection.as_ref().and_then(|i| i.https_port) {
            return Err("occupied".into());
        }
        if review.version != p.version
            || review.revision.as_deref() != p.https.as_ref().and_then(|h| h.revision.as_deref())
        {
            return Err("outdated".into());
        }
        Ok(())
    }
}
