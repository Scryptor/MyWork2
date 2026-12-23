use sha2::{Digest, Sha256};
use std::{fmt::Write as _, net::SocketAddr};

#[derive(Clone, Debug)]
pub struct Recipient {
    pub(super) address: SocketAddr,
    #[cfg(feature = "transport")]
    pub(super) socket: SocketAddr,
    pub(super) cert: Vec<u8>,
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
}
