//! Запись перехода переживает перезапуск. В ней нет токенов, паролей и закрытых ключей.
use super::{Https, Inspection, Issue, Transport};
use super::{identity, new_id, remote::Reply, ssh::HostProof, valid_id};
use crate::network::{Peer, code, fingerprint};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Write};
use std::path::Path;

pub(super) const PROFILE: &str = "vps.json";

#[derive(Clone, Copy, Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Route {
    Ssh,
    Https,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize, Debug, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Workstation {
    #[default]
    Unchecked,
    Ok,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Pending,
    Preparing,
    Staging,
    Activating,
    Active,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct ExpectedCertificate {
    pub publication_id: String,
    pub endpoint: super::inspection::Endpoint,
    pub expires: i64,
    pub ca_sha256: String,
}

/// Подтверждённое состояние на сервере в момент отказа команды.
/// Местная фаза Preparing может предшествовать уже записанному staging.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum FailureTarget {
    Empty,
    Staging,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    pub id: String,
    pub proof: HostProof,
    pub transfer: bool,
    pub publish: bool,
    pub phase: Phase,
    pub attempt: String,
    // Между reset и prepare сервер ещё хранит номер отменённого снимка.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_attempt: Option<String>,
    pub remembered: bool,
    pub api_port: u16,
    pub tls_port: u16,
    pub root: Option<Vec<u8>>,
    pub expires: Option<i64>,
    pub expected_certificate: Option<Box<ExpectedCertificate>>,
    pub published: bool,
    pub version: Option<String>,
    pub free_bytes: Option<u64>,
    pub backup_at: Option<String>,
    pub problem: Option<String>,
    pub route: Option<Route>,
    #[serde(default)]
    pub workstation: Workstation,
    pub https: Option<Box<Https>>,
    pub issue: Option<Box<Issue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_target: Option<FailureTarget>,
    pub support_id: Option<String>,
    pub previous_support_id: Option<String>,
    pub approval: Option<super::inspection::Approval>,
    pub endpoint: Option<super::inspection::Endpoint>,
    #[serde(skip)]
    pub inspection: Option<Box<Inspection>>,
    #[serde(skip)]
    pub ssh_checked: bool,
    #[serde(skip)]
    pub ssh_restart_required: bool,
}

impl Profile {
    pub fn new(proof: HostProof, transfer: bool, publish: bool) -> Result<Self, String> {
        Ok(Self {
            id: new_id()?,
            proof,
            transfer,
            publish,
            phase: Phase::Pending,
            attempt: new_id()?,
            reset_attempt: None,
            remembered: false,
            api_port: 8080,
            tls_port: 8443,
            root: None,
            expires: None,
            expected_certificate: None,
            published: false,
            version: None,
            free_bytes: None,
            backup_at: None,
            problem: None,
            route: None,
            workstation: Workstation::Unchecked,
            https: None,
            issue: None,
            failure_target: None,
            support_id: None,
            previous_support_id: None,
            approval: None,
            endpoint: None,
            inspection: None,
            ssh_checked: false,
            ssh_restart_required: false,
        })
    }
    pub fn expired(&self) -> bool {
        use mw_core::Clock;
        self.expires
            .is_some_and(|expiry| expiry <= mw_core::SystemClock.now_utc().timestamp())
    }

    pub fn link_attempt(&mut self, id: &str) {
        if self.support_id.as_deref() != Some(id) {
            self.previous_support_id = self.support_id.replace(id.to_owned());
        }
    }

    pub fn renewal_due(&self, now: i64) -> bool {
        self.phase == Phase::Active
            && (self.published || self.https.as_ref().is_none_or(|h| h.status == "confirmed"))
            && self.root.is_some()
            && self
                .expires
                .is_some_and(|expiry| expiry <= now.saturating_add(30 * 86400))
    }

    pub fn begin(&mut self) -> Result<(), String> {
        if self.phase == Phase::Pending {
            self.phase = Phase::Preparing;
        }
        self.link_attempt(&new_id()?);
        self.problem = None;
        self.issue = None;
        self.failure_target = None;
        Ok(())
    }

    pub fn editing(&self, id: Option<&str>) -> bool {
        self.phase != Phase::Pending && id == Some(self.id.as_str())
    }

    /// После отмены в профиле остаётся номер попытки, включая промежуток
    /// между сбросом и загрузкой нового снимка. Номер сам по себе недостаточен.
    pub fn adopt_server(&mut self, reply: &Reply) -> bool {
        if !self.can_cancel() || reply.install_id != self.id {
            return false;
        }
        let previous = self.phase;
        if previous == Phase::Pending {
            self.phase = Phase::Preparing;
        }
        if self.matches_staging(reply) || !self.transfer && reply.state == "active" {
            return true;
        }
        self.phase = previous;
        false
    }

    pub fn can_reinspect(&self) -> bool {
        self.phase == Phase::Preparing && self.failure_target == Some(FailureTarget::Empty)
    }

    pub fn verify_staging(&self) -> bool {
        matches!(
            self.phase,
            Phase::Preparing | Phase::Staging | Phase::Activating
        ) && self.failure_target == Some(FailureTarget::Staging)
    }

    pub fn matches_staging(&self, reply: &Reply) -> bool {
        if reply.state != "staging"
            || reply.install_id != self.id
            || reply.public
            || reply.api_port != Some(self.api_port)
            || reply.tls_port != Some(self.tls_port)
            || self
                .approval
                .as_ref()
                .is_some_and(|a| !a.matches_ports(self.api_port, self.tls_port))
            || self.phase == Phase::Activating && (!self.transfer || reply.step != "verify")
        {
            return false;
        }
        if !self.transfer {
            return reply.operation_id.is_none()
                && matches!(
                    reply.step.as_str(),
                    "prepare" | "database" | "initialize" | "verify"
                );
        }
        if !matches!(
            reply.step.as_str(),
            "prepare" | "database" | "transfer" | "verify" | "resetting" | "cancelled"
        ) {
            return false;
        }
        let Some(id) = reply.operation_id.as_deref() else {
            return false;
        };
        id == self.attempt
            || self.phase == Phase::Preparing
                && reply.step == "cancelled"
                && self.reset_attempt.as_deref() == Some(id)
    }

    pub fn can_cancel(&self) -> bool {
        matches!(
            self.phase,
            Phase::Pending | Phase::Preparing | Phase::Staging
        )
    }
    pub fn address(&self) -> String {
        format!("{}:{}", self.proof.target.ip, self.tls_port)
    }
    pub fn read(dir: &Path) -> Result<Option<Self>, String> {
        let path = dir.join(PROFILE);
        let raw = match std::fs::read(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("check_failed".into()),
        };
        let mut p: Self = serde_json::from_slice(&raw).map_err(|_| "check_failed")?;
        // У профиля 0.2.2 выбор маршрута совпадал с признаком публикации.
        if p.phase == Phase::Active && p.route.is_none() {
            p.route = Some(if p.published {
                Route::Https
            } else {
                Route::Ssh
            });
        }
        if !valid_id(&p.id)
            || !valid_id(&p.attempt)
            || p.reset_attempt
                .as_ref()
                .is_some_and(|id| !valid_id(id) || id == &p.attempt || !p.transfer)
            || !matches!(p.api_port, 8080 | 18080..=18089)
            || !matches!(p.tls_port, 8443 | 18443..=18452)
            || p.root.as_ref().is_some_and(|r| r.len() > 8192)
        {
            return Err("check_failed".into());
        }
        Ok(Some(p))
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|_| "invalid")?;
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "no_space")?;
        temp.write_all(&bytes)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "no_space")?;
        temp.persist(dir.join(PROFILE)).map_err(|_| "no_space")?;
        #[cfg(unix)]
        std::fs::File::open(dir)
            .and_then(|f| f.sync_all())
            .map_err(|_| "no_space")?;
        Ok(())
    }

    pub fn update(&mut self, reply: &Reply) -> Result<(), String> {
        if reply.install_id != self.id
            && !(reply.state == "empty" && reply.install_id.is_empty() && self.can_cancel())
        {
            return Err("wrong_server".into());
        }
        // На пустой цели status проверяет только IPv4 bind. Выбор из inspect
        // учитывает и слушателей IPv6 и остаётся в силе до ответа установщика.
        if reply.state == "empty" && reply.inspection.is_none() && self.approval.is_some() {
            return Ok(());
        }
        let api_port = reply
            .api_port
            .filter(|p| matches!(*p, 8080 | 18080..=18089))
            .ok_or("occupied")?;
        let tls_port = reply
            .tls_port
            .filter(|p| matches!(*p, 8443 | 18443..=18452))
            .ok_or("occupied")?;
        if !self.can_cancel() && api_port != self.api_port
            || tls_port != self.tls_port
                && (self.route == Some(Route::Https)
                    || self.https.as_ref().is_some_and(|h| h.status == "confirmed"))
        {
            return Err("wrong_server".into());
        }
        if let Some(report) = &reply.inspection {
            if report.version != 1 {
                return Err("outdated".into());
            }
            self.inspection = Some(Box::new(report.clone()));
        }
        if let Some(h) = &reply.https {
            if reply.public
                && (h.ip != Some(self.proof.target.ip)
                    || h.https_port != Some(tls_port)
                    || self.root.is_none()
                    || h.ca_sha256 != self.root_hash())
            {
                return Err("wrong_server".into());
            }
            // Состояние из status/backup не заменяет последнюю проверку с компьютера.
            if !reply.public || h.status != "confirmed" || self.tls_port != tls_port {
                self.published = false;
            }
            if h.revision.is_some() || self.https.is_none() {
                self.https = Some(Box::new(h.clone()));
            }
        }
        self.api_port = api_port;
        self.tls_port = tls_port;
        self.free_bytes = Some(reply.free_bytes);
        self.version = reply.version.clone();
        self.backup_at = reply
            .last_backup
            .as_ref()
            .and_then(|b| b.local_time.clone());
        Ok(())
    }

    pub fn root_hash(&self) -> Option<String> {
        self.root
            .as_deref()
            .map(|der| fingerprint(der).to_ascii_lowercase())
    }

    pub fn public_peer(&self) -> Result<Peer, String> {
        let root = self.root.clone().ok_or("publish_failed")?;
        Ok(Peer {
            address: self.address(),
            pin: fingerprint(&root),
            vps: Some(Transport::Public {
                install_id: self.id.clone(),
                root,
            }),
        })
    }
    /// Программа могла оставаться открытой до истечения срока. Снимаем только
    /// прежнее подтверждение HTTPS, сохраняя маршрут владельца и данные продления.
    pub fn check_expiry(&self, mut status: super::Status) -> super::Status {
        if self.expired() {
            status.published = false;
            status.address = None;
            status.code = None;
            status.invitation = None;
            if status.workstation == Workstation::Ok {
                status.workstation = Workstation::Unchecked;
            }
            if let Some(h) = &mut status.https
                && h.local == "ok"
            {
                h.local = "unchecked".into();
            }
        }
        status
    }

    pub fn status(&self, stage: &str) -> super::Status {
        let peer = self.published.then(|| self.public_peer().ok()).flatten();
        let invitation = peer
            .as_ref()
            .and_then(|p| identity::invite(&self.id, &p.address, &p.pin).ok());
        self.check_expiry(super::Status {
            operation_id: self.id.clone(),
            ip: self.proof.target.ip.to_string(),
            stage: stage.into(),
            can_cancel: self.can_cancel(),
            can_reinspect: stage == "paused" && self.can_reinspect(),
            verify_staging: stage == "paused" && self.verify_staging(),
            remembered: self.remembered,
            published: peer.is_some(),
            address: peer.as_ref().map(|p| p.address.clone()),
            code: peer.as_ref().map(|p| code(&p.pin)),
            invitation,
            certificate_expires: self.expires,
            version: self.version.clone(),
            free_bytes: self.free_bytes,
            sent_bytes: None,
            total_bytes: None,
            problem: self.problem.clone(),
            inspection: self.inspection.clone(),
            https: self.https.clone(),
            issue: self.issue.clone(),
            support_id: self.support_id.clone(),
            previous_support_id: self.previous_support_id.clone(),
            route: self.route,
            ssh_checked: self.ssh_checked,
            ssh_restart_required: self.ssh_restart_required,
            workstation: self.workstation,
            review_id: None,
            actions: if self.phase == Phase::Active {
                vec!["diagnose"]
            } else {
                Vec::new()
            },
            backup_at: self.backup_at.clone(),
            update_version: self
                .version
                .as_deref()
                .and_then(|v| super::maintenance::update(v, mw_domain::product_version())),
        })
    }
}
