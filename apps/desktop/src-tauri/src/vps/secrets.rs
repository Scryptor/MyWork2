//! Записи доступны только текущему пользователю ОС. При отказе системного хранилища
//! вызывающий код может продолжать работу с реквизитами текущего сеанса.
use super::{
    keys::{self, Credential},
    ssh::HostProof,
};
use keyring::{Entry, Error};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use zeroize::Zeroizing;

const SERVICE: &str = "MyWork.VPS";
const UNAVAILABLE: &str =
    "Системное хранилище недоступно. Разблокируйте его или продолжите без сохранения.";
const MISSING: &str = "На этом компьютере нет сохранённого доступа. Введите реквизиты SSH.";
const INVALID: &str = "Не удалось прочитать сохранённый способ входа. Укажите реквизиты снова.";

#[cfg(test)]
tokio::task_local! { pub(super) static TEST_ENTRY: (String, std::sync::Arc<Entry>); }

pub(super) fn account(profile: &str, proof: &HostProof) -> String {
    // Поля переменной длины разделены длиной. ОС дополнительно изолирует свои хранилища.
    let mut digest = Sha256::new();
    for field in [
        std::env::consts::OS,
        profile,
        &proof.target.login,
        &proof.fingerprint,
    ] {
        digest.update((field.len() as u64).to_be_bytes());
        digest.update(field.as_bytes());
    }
    digest.update(proof.target.ip.octets());
    digest.update(proof.target.port.to_be_bytes());
    hex::encode(digest.finalize())
}

fn ca_account(profile: &str) -> String {
    format!("ca-{}", hex::encode(Sha256::digest(profile.as_bytes())))
}

async fn with_entry<T: Send + 'static>(
    name: String,
    operation: impl FnOnce(&Entry) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    #[cfg(test)]
    if let Ok((account, entry)) = TEST_ENTRY.try_with(Clone::clone) {
        return if name == account {
            operation(&entry)
        } else {
            Err(MISSING.into())
        };
    }
    tokio::task::spawn_blocking(move || {
        let entry = Entry::new(SERVICE, &name).map_err(|_| UNAVAILABLE)?;
        operation(&entry)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

pub(super) fn write(entry: &Entry, value: &str) -> Result<(), String> {
    entry
        .set_secret(value.as_bytes())
        .map_err(|_| UNAVAILABLE.into())
}

fn read(entry: &Entry) -> Result<Option<Zeroizing<String>>, String> {
    match entry.get_secret() {
        Ok(value) => Ok(Some(Zeroizing::new(
            String::from_utf8(value).map_err(|_| INVALID)?,
        ))),
        Err(Error::NoEntry) => Ok(None),
        Err(_) => Err(UNAVAILABLE.into()),
    }
}

fn delete(entry: &Entry) -> Result<(), String> {
    match entry.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(_) => Err(UNAVAILABLE.into()),
    }
}

pub async fn store_value(profile: &str, value: &str) -> Result<(), String> {
    let value = Zeroizing::new(value.to_owned());
    with_entry(ca_account(profile), move |entry| write(entry, &value)).await
}

pub async fn read_value(profile: &str) -> Result<String, String> {
    with_entry(ca_account(profile), read)
        .await?
        .map(|value| value.to_string())
        .ok_or_else(|| "На этом компьютере нет ключа подписи для этой мастерской.".into())
}

// Отдельная запись позволяет проверить второй вход, не меняя действующий способ.
pub(super) async fn managed_key(
    profile: &str,
    proof: &HostProof,
    create: bool,
) -> Result<Zeroizing<String>, String> {
    let name = format!("key-{}", account(profile, proof));
    with_entry(name, move |entry| {
        if let Some(key) = read(entry)? {
            return Ok(key);
        }
        if !create {
            return Err(MISSING.into());
        }
        let key = keys::generate()?;
        write(entry, &key)?;
        if read(entry)?.as_deref() != Some(&*key) {
            return Err(UNAVAILABLE.into());
        }
        Ok(key)
    })
    .await
}

pub(super) async fn remove_key(profile: &str, proof: &HostProof) -> Result<(), String> {
    with_entry(format!("key-{}", account(profile, proof)), delete).await
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Saved {
    Password(String),
    KeyFile { path: PathBuf, fingerprint: String },
    Agent { fingerprint: String },
    ManagedKey,
}

pub(super) async fn encode(credential: &Credential) -> Result<Zeroizing<String>, String> {
    let saved = match credential {
        Credential::Password(password) => Saved::Password(password.clone()),
        Credential::KeyFile { path, .. } => Saved::KeyFile {
            path: path.clone(),
            fingerprint: keys::fingerprint(path).await?,
        },
        Credential::SavedKeyFile {
            path, fingerprint, ..
        } => Saved::KeyFile {
            path: path.clone(),
            fingerprint: fingerprint.clone(),
        },
        Credential::Agent { fingerprint } => Saved::Agent {
            fingerprint: fingerprint.clone(),
        },
        Credential::ManagedKey(_) => Saved::ManagedKey,
    };
    serde_json::to_string(&saved)
        .map(Zeroizing::new)
        .map_err(|_| INVALID.into())
}

pub(super) async fn decode(value: &str) -> Result<Credential, String> {
    match serde_json::from_str::<Saved>(value).map_err(|_| INVALID)? {
        Saved::Password(password) => Ok(Credential::Password(password)),
        Saved::Agent { fingerprint } => Ok(Credential::Agent { fingerprint }),
        Saved::KeyFile { path, fingerprint } => {
            if keys::fingerprint(&path).await? != fingerprint {
                return Err(keys::CHANGED.into());
            }
            Ok(Credential::SavedKeyFile {
                path,
                fingerprint,
                passphrase: None,
            })
        }
        Saved::ManagedKey => Err(MISSING.into()),
    }
}

pub async fn save(profile: &str, proof: &HostProof, credential: &Credential) -> Result<(), String> {
    let value = encode(credential).await?;
    with_entry(account(profile, proof), move |entry| write(entry, &value)).await
}

pub async fn load(profile: &str, proof: &HostProof) -> Result<Credential, String> {
    let value = with_entry(account(profile, proof), read)
        .await?
        .ok_or(MISSING)?;
    if matches!(serde_json::from_str::<Saved>(&value), Ok(Saved::ManagedKey)) {
        let private = managed_key(profile, proof, false).await?;
        return Ok(Credential::ManagedKey(private.to_string()));
    }
    decode(&value).await
}

pub async fn forget(profile: &str, proof: &HostProof) -> Result<(), String> {
    with_entry(account(profile, proof), delete).await?;
    remove_key(profile, proof).await
}
