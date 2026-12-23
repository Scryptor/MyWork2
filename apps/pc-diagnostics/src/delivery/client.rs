//! Соединение возможно только по явному выбору адресата. Сертификат живёт
//! в памяти осмотра, его никогда не восстанавливаем из записи очереди.
mod http;
mod tls;

use super::{
    DeliveryError as Error, DeliveryState, PendingSend, Receipt, Transport, Workshop, reconcile,
    wire::{self, Descriptor, Grant, Offer, Rejection, Reply, Submission},
};
use rustls::pki_types::CertificateDer;
use sha2::{Digest, Sha256};
use std::{fmt::Write as _, net::SocketAddr};

#[derive(Clone, Debug)]
pub struct Recipient {
    address: SocketAddr,
    socket: SocketAddr,
    cert: CertificateDer<'static>,
}

/// Проба без HTTP. Перед вызовом send/status мастер сверяет показанный код с MyWork.
pub fn inspect_recipient(address: SocketAddr) -> Result<Recipient, Error> {
    inspect(address, address)
}

/// Для сквозного теста с настоящим сервером на той же машине. В сборки
/// для мастерской переадресация не входит.
#[cfg(feature = "loopback-tests")]
pub fn inspect_loopback(address: SocketAddr, socket: SocketAddr) -> Result<Recipient, Error> {
    if !socket.ip().is_loopback() {
        return Err(Error::WrongRecipient);
    }
    inspect(address, socket)
}

fn inspect(address: SocketAddr, socket: SocketAddr) -> Result<Recipient, Error> {
    if !Workshop::is_local_address(address) {
        return Err(Error::WrongRecipient);
    }
    let cert = tls::observe(socket)?;
    Ok(Recipient {
        address,
        socket,
        cert,
    })
}

impl Recipient {
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn fingerprint(&self) -> String {
        let mut text = String::with_capacity(64);
        for b in Sha256::digest(&self.cert) {
            let _ = write!(text, "{b:02X}");
        }
        text
    }

    pub fn code(&self) -> String {
        let hash = self.fingerprint();
        format!(
            "{} {} {} {}",
            &hash[..4],
            &hash[4..8],
            &hash[8..12],
            &hash[12..16]
        )
    }

    pub fn status(&self, receipt: &Receipt) -> Result<Receipt, Error> {
        if receipt.address != self.address {
            return Err(Error::WrongRecipient);
        }
        let proof = receipt.proof();
        if !proof.valid() {
            return Err(Error::InvalidIntent);
        }
        let reply: Reply = self.json(wire::STATUS, &proof)?;
        if reply.proof() != proof {
            return Err(Error::Unconfirmed);
        }
        let mut current = receipt.clone();
        current.status = reply.status;
        if current != *receipt
            && reconcile(&DeliveryState::Received(receipt.clone()), current.clone())
                != DeliveryState::Received(current.clone())
        {
            return Err(Error::Unconfirmed);
        }
        Ok(current)
    }
}

impl Transport for Recipient {
    fn send(&self, item: &PendingSend) -> Result<Receipt, Error> {
        if item.target.workshop.address != self.address {
            return Err(Error::WrongRecipient);
        }
        let archive = item.read_verified()?;
        let submission = Submission {
            offer: Offer::current(),
            size: archive.len() as u64,
            report: Descriptor {
                key: item.snapshot.key,
                sha256: item.snapshot.sha256,
                stage: item.stage,
                target_order: item.target.target_order.clone(),
            },
        };
        let prefix = submission.prefix()?;
        let grant: Grant = self.json(wire::OFFER, &submission.offer)?;
        if grant.offer != submission.offer {
            return Err(Error::Incompatible);
        }
        if !grant.valid() {
            return Err(Error::Untrusted);
        }
        let reply: Reply = self.post(wire::UPLOAD, &prefix, Some((grant.id, &archive)))?;
        if !reply.proof().valid() || reply.report != submission.report {
            return Err(Error::Unconfirmed);
        }
        Ok(Receipt {
            id: reply.id,
            key: reply.report.key,
            sha256: reply.report.sha256,
            stage: reply.report.stage,
            target_order: reply.report.target_order,
            address: self.address,
            status: reply.status,
        })
    }
}

impl From<Rejection> for Error {
    fn from(value: Rejection) -> Self {
        match value {
            Rejection::Version => Self::Incompatible,
            Rejection::Intent => Self::InvalidIntent,
            Rejection::Archive => Self::InvalidPayload,
            Rejection::ContentConflict => Self::ContentConflict,
            Rejection::OrderConflict => Self::OrderConflict,
            Rejection::Full => Self::Full,
            Rejection::Busy => Self::Busy,
            Rejection::Denied => Self::Denied,
            Rejection::Unknown => Self::Unknown,
        }
    }
}
