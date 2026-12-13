//! Запись перехода переживает перезапуск. В ней нет токенов, паролей и закрытых ключей.
use super::Transport;
use super::{identity, new_id, remote::Reply, ssh::HostProof, valid_id};
use crate::network::{Peer, code, fingerprint};
use serde::{Deserialize, Serialize};
use std::io::{ErrorKind, Write};
use std::path::Path;

pub(super) const PROFILE: &str = "vps.json";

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
pub(super) struct Profile {
    pub id: String,
    pub proof: HostProof,
    pub transfer: bool,
    pub publish: bool,
    pub phase: Phase,
    pub attempt: String,
    pub remembered: bool,
    pub api_port: u16,
    pub tls_port: u16,
    pub root: Option<Vec<u8>>,
    pub expires: Option<i64>,
    pub published: bool,
    pub version: Option<String>,
    pub free_bytes: Option<u64>,
    pub backup_at: Option<String>,
    pub problem: Option<String>,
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
            remembered: false,
            api_port: 8080,
            tls_port: 8443,
            root: None,
            expires: None,
            published: false,
            version: None,
            free_bytes: None,
            backup_at: None,
            problem: None,
        })
    }
    pub fn renewal_due(&self, now: i64) -> bool {
        self.phase == Phase::Active
            && self.published
            && self.root.is_some()
            && self
                .expires
                .is_some_and(|expiry| expiry <= now.saturating_add(30 * 86400))
    }

    pub fn begin(&mut self) {
        if self.phase == Phase::Pending {
            self.phase = Phase::Preparing;
        }
        self.problem = None;
    }

    pub fn editing(&self, id: Option<&str>) -> bool {
        self.phase != Phase::Pending && id == Some(self.id.as_str())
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
        let p: Self = serde_json::from_slice(&raw).map_err(|_| "check_failed")?;
        if !valid_id(&p.id)
            || !valid_id(&p.attempt)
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
        self.api_port = reply
            .api_port
            .filter(|p| matches!(*p, 8080 | 18080..=18089))
            .ok_or("occupied")?;
        self.tls_port = reply
            .tls_port
            .filter(|p| matches!(*p, 8443 | 18443..=18452))
            .ok_or("occupied")?;
        self.free_bytes = Some(reply.free_bytes);
        self.version = reply.version.clone();
        self.backup_at = reply
            .last_backup
            .as_ref()
            .and_then(|b| b.local_time.clone());
        Ok(())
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
    pub fn status(&self, stage: &str) -> super::Status {
        let peer = self.published.then(|| self.public_peer().ok()).flatten();
        let invitation = peer
            .as_ref()
            .and_then(|p| identity::invite(&self.id, &p.address, &p.pin).ok());
        super::Status {
            operation_id: self.id.clone(),
            ip: self.proof.target.ip.to_string(),
            stage: stage.into(),
            remembered: self.remembered,
            published: peer.is_some(),
            address: peer.as_ref().map(|p| p.address.clone()),
            code: peer.as_ref().map(|p| code(&p.pin)),
            invitation,
            version: self.version.clone(),
            free_bytes: self.free_bytes,
            sent_bytes: None,
            total_bytes: None,
            problem: self.problem.clone(),
            backup_at: self.backup_at.clone(),
            update_version: self
                .version
                .as_deref()
                .and_then(|v| super::maintenance::update(v, mw_domain::product_version())),
        }
    }
}
