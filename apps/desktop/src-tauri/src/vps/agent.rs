//! Агент остаётся на компьютере владельца. Подписывает только выбранная запись.
use russh::keys::agent::{
    AgentIdentity, AgentSessionBinding,
    client::{AgentClient, AgentStream},
};
use russh::keys::{HashAlg, PublicKey};
use std::time::Duration;

type Client = AgentClient<Box<dyn AgentStream + Send + Unpin>>;
pub(super) const UNAVAILABLE: &str =
    "SSH-агент недоступен. Разблокируйте агент или выберите файл закрытого ключа.";
pub(super) const EMPTY: &str =
    "В SSH-агенте нет ключей. Добавьте ключ или выберите файл на компьютере.";
pub(super) const MISSING: &str =
    "Выбранный ключ недоступен в SSH-агенте. Выберите его снова или укажите файл.";

#[cfg(unix)]
pub(super) async fn from_socket(path: std::path::PathBuf) -> Result<Client, String> {
    AgentClient::connect_uds(path)
        .await
        .map(AgentClient::dynamic)
        .map_err(|_| UNAVAILABLE.into())
}

async fn open() -> Result<Client, String> {
    #[cfg(unix)]
    {
        from_socket(std::env::var_os("SSH_AUTH_SOCK").ok_or(UNAVAILABLE)?.into()).await
    }
    #[cfg(windows)]
    {
        AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent")
            .await
            .map(AgentClient::dynamic)
            .map_err(|_| UNAVAILABLE.into())
    }
}

async fn identities(client: &mut Client) -> Result<Vec<PublicKey>, String> {
    let keys: Vec<_> = client
        .request_identities()
        .await
        .map_err(|_| UNAVAILABLE)?
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .collect();
    if keys.is_empty() {
        return Err(EMPTY.into());
    }
    Ok(keys)
}

pub async fn fingerprints() -> Result<Vec<String>, String> {
    tokio::time::timeout(Duration::from_secs(8), async {
        let keys = identities(&mut open().await?).await?;
        Ok(keys
            .iter()
            .map(|key| key.fingerprint(HashAlg::Sha256).to_string())
            .collect())
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

pub(super) fn select(keys: Vec<PublicKey>, fingerprint: &str) -> Result<PublicKey, String> {
    keys.into_iter()
        .find(|key| key.fingerprint(HashAlg::Sha256).to_string() == fingerprint)
        .ok_or_else(|| MISSING.into())
}

pub(super) async fn selected(
    fingerprint: &str,
    binding: Option<&AgentSessionBinding>,
) -> Result<(Client, PublicKey), String> {
    let mut client = open().await?;
    if let Some(binding) = binding {
        // Старые агенты не знают session-bind. Они сами решают, доступны ли записи.
        let _ = client.bind_session(binding, false).await;
    }
    let key = select(identities(&mut client).await?, fingerprint)?;
    Ok((client, key))
}
