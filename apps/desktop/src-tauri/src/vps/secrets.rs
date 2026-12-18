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

// Без отдельного пароля храним прежнее значение. При замене способа
// входа или удалении доступа оба реквизита меняются одной записью ОС.
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Stored {
    WithSudo { ssh: Saved, sudo: String },
    Login(Saved),
}

pub(super) struct Access {
    pub ssh: Credential,
    pub sudo: Option<Zeroizing<String>>,
}

// До подтверждения новой установки не создаём записей в хранилище
// и не регистрируем открытый ключ. В записи для файла уже нет фразы.
pub(super) enum Pending {
    Login(Zeroizing<String>),
    Managed(Option<Zeroizing<String>>),
}

impl Access {
    pub fn sudo_password(&self) -> Option<String> {
        self.sudo.as_deref().cloned().or_else(|| match &self.ssh {
            Credential::Password(value) => Some(value.clone()),
            _ => None,
        })
    }
}

pub(super) async fn encode(
    credential: &Credential,
    sudo: Option<&str>,
) -> Result<Zeroizing<String>, String> {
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
    let record = match sudo {
        Some(password) => Stored::WithSudo {
            ssh: saved,
            sudo: password.to_owned(),
        },
        None => Stored::Login(saved),
    };
    serde_json::to_string(&record)
        .map(Zeroizing::new)
        .map_err(|_| INVALID.into())
}

pub(super) async fn decode(
    value: &str,
    source: Option<(&str, &HostProof)>,
) -> Result<Access, String> {
    let (saved, sudo) = match serde_json::from_str::<Stored>(value).map_err(|_| INVALID)? {
        Stored::WithSudo { ssh, sudo } => (ssh, Some(Zeroizing::new(sudo))),
        Stored::Login(ssh) => (ssh, None),
    };
    let ssh = match saved {
        Saved::Password(password) => Credential::Password(password),
        Saved::Agent { fingerprint } => Credential::Agent { fingerprint },
        Saved::KeyFile { path, fingerprint } => {
            if keys::fingerprint(&path).await? != fingerprint {
                return Err(keys::CHANGED.into());
            }
            Credential::SavedKeyFile {
                path,
                fingerprint,
                passphrase: None,
            }
        }
        Saved::ManagedKey => {
            let (profile, proof) = source.ok_or(MISSING)?;
            Credential::ManagedKey(managed_key(profile, proof, false).await?.to_string())
        }
    };
    Ok(Access { ssh, sudo })
}

pub async fn save(
    profile: &str,
    proof: &HostProof,
    credential: &Credential,
    sudo: Option<&str>,
) -> Result<(), String> {
    let value = encode(credential, sudo).await?;
    save_encoded(profile, proof, value).await
}

pub(super) async fn save_encoded(
    profile: &str,
    proof: &HostProof,
    value: Zeroizing<String>,
) -> Result<(), String> {
    with_entry(account(profile, proof), move |entry| {
        write(entry, &value)?;
        if read(entry)?.as_deref() != Some(&*value) {
            return Err(UNAVAILABLE.into());
        }
        Ok(())
    })
    .await
}

// Удаляем прежнюю пару SSH + sudo только после сохранения нового профиля.
// Отдельная ключевая пара и центр сертификации нужны для восстановления.
pub(super) async fn retire_login(
    current: &super::Profile,
    previous: &HostProof,
) -> Result<(), String> {
    if current.proof != *previous || !current.remembered {
        delete_login(&current.id, previous).await?;
    }
    Ok(())
}

pub(super) async fn load_access(profile: &str, proof: &HostProof) -> Result<Access, String> {
    let value = with_entry(account(profile, proof), read)
        .await?
        .ok_or(MISSING)?;
    decode(&value, Some((profile, proof))).await
}

pub(super) fn login_error(reason: String) -> &'static str {
    super::diagnostics::failure("Чтение сохранённого доступа SSH", &reason);
    match reason.as_str() {
        keys::KEY_ERROR | keys::CHANGED => "key_invalid",
        _ => "store_locked",
    }
}

pub async fn load(profile: &str, proof: &HostProof) -> Result<Credential, String> {
    Ok(load_access(profile, proof).await?.ssh)
}

pub(super) async fn delete_login(profile: &str, proof: &HostProof) -> Result<(), String> {
    with_entry(account(profile, proof), delete).await
}

pub async fn forget(profile: &str, proof: &HostProof) -> Result<(), String> {
    delete_login(profile, proof).await?;
    remove_key(profile, proof).await
}
