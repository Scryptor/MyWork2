//! Для владельца без публичного порта соединяем каждый запрос с API внутри SSH.
//! Сеанс переиспользуется, пароль в network.json никогда не записывается.
use super::{secrets, ssh, valid_id};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tunnel {
    pub proof: ssh::HostProof,
    pub port: u16,
    #[serde(skip)]
    client: Arc<Mutex<Option<Arc<ssh::SshSession>>>>,
}

impl Tunnel {
    pub(super) fn new(proof: ssh::HostProof, port: u16) -> Self {
        Self {
            proof,
            port,
            client: Arc::default(),
        }
    }

    pub(super) fn with_session(
        proof: ssh::HostProof,
        port: u16,
        session: Arc<ssh::SshSession>,
    ) -> Self {
        Self {
            proof,
            port,
            client: Arc::new(Mutex::new(Some(session))),
        }
    }
    pub async fn open(
        &self,
        id: &str,
    ) -> Result<impl AsyncRead + AsyncWrite + Send + Unpin + 'static, String> {
        let mut slot = self.client.lock().await;
        if let Some(session) = slot.as_ref().filter(|s| !s.closed()) {
            // Не подменяем только что введённый способ входа сохранённым
            // при отказе открыть порт. Следующий запрос сможет подключиться заново.
            let channel = session.direct_tcpip(self.port).await;
            if channel.is_err() {
                *slot = None;
            }
            return channel;
        }
        *slot = None;
        let credential = secrets::load(id, &self.proof).await?;
        let session = ssh::connect(&self.proof, &credential).await?;
        let channel = session.direct_tcpip(self.port).await?;
        *slot = Some(Arc::new(session));
        Ok(channel)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Transport {
    Private { install_id: String, tunnel: Tunnel },
    Public { install_id: String, root: Vec<u8> },
}
impl Transport {
    pub fn id(&self) -> &str {
        match self {
            Self::Public { install_id, .. } | Self::Private { install_id, .. } => install_id,
        }
    }
    pub fn valid(&self, address: &str, pin: &str) -> bool {
        if !valid_id(self.id()) {
            return false;
        }
        match self {
            Self::Private { tunnel, .. } => {
                address
                    .parse::<std::net::SocketAddrV4>()
                    .is_ok_and(|a| a.ip() == &tunnel.proof.target.ip)
                    && pin == crate::network::fingerprint(tunnel.proof.fingerprint.as_bytes())
            }
            Self::Public { root, .. } => {
                root.len() <= 8192 && crate::network::fingerprint(root) == pin
            }
        }
    }
}
impl Tunnel {
    pub(super) async fn attach(&self, session: Arc<ssh::SshSession>) {
        *self.client.lock().await = Some(session);
    }
}
