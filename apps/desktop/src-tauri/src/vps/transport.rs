//! Для владельца без публичного порта соединяем каждый запрос с API внутри SSH.
//! Сеанс переиспользуется, пароль в network.json никогда не записывается.
use super::{secrets, ssh, valid_id};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::Mutex;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tunnel {
    pub proof: ssh::HostProof,
    pub port: u16,
    #[serde(skip)]
    client: Arc<Client>,
}

#[derive(Default)]
struct Client {
    completed: AtomicU64,
    slot: Mutex<Slot>,
}

#[derive(Default)]
struct Slot {
    session: Option<Arc<ssh::SshSession>>,
    failure: Option<(u64, String)>,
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
        let mut client = Client::default();
        client.slot.get_mut().session = Some(session);
        Self {
            proof,
            port,
            client: Arc::new(client),
        }
    }

    async fn session(&self, id: &str) -> Result<Arc<ssh::SshSession>, String> {
        let observed = self.client.completed.load(Ordering::Acquire);
        let mut slot = self.client.slot.lock().await;
        if let Some(session) = slot.session.as_ref().filter(|s| !s.closed()) {
            return Ok(session.clone());
        }
        // Запросы, ждавшие одну попытку подключения, получают её результат.
        // Первый новый запрос после отказа вправе попробовать снова.
        if let Some((number, error)) = &slot.failure
            && *number > observed
        {
            return Err(error.clone());
        }
        slot.session = None;
        let result = async {
            let credential = secrets::load(id, &self.proof).await?;
            ssh::connect(&self.proof, &credential).await.map(Arc::new)
        }
        .await;
        let number = self.client.completed.fetch_add(1, Ordering::Release) + 1;
        match &result {
            Ok(session) => {
                slot.session = Some(session.clone());
                slot.failure = None;
            }
            Err(error) => slot.failure = Some((number, error.clone())),
        }
        result
    }

    pub async fn open(
        &self,
        id: &str,
    ) -> Result<impl AsyncRead + AsyncWrite + Send + Unpin + 'static, String> {
        let session = self.session(id).await?;
        // Открытие канала может ждать тайм-аут. Остальные запросы при этом
        // могут пользоваться тем же сеансом или уже получить новый.
        match session.direct_tcpip(self.port).await {
            Ok(channel) => Ok(channel),
            Err(reason) => {
                if matches!(reason, ssh::ChannelFailure::Broken) || session.closed() {
                    self.client
                        .slot
                        .lock()
                        .await
                        .session
                        .take_if(|s| Arc::ptr_eq(s, &session));
                }
                Err(ssh::TUNNEL_UNAVAILABLE.into())
            }
        }
    }

    pub(super) async fn attach(&self, session: Arc<ssh::SshSession>) {
        if self.proof == session.proof && !session.closed() {
            let mut slot = self.client.slot.lock().await;
            slot.session = Some(session);
            slot.failure = None;
        }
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
