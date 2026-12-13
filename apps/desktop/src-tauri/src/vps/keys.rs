//! Файл OpenSSH читается локально. На VPS уходит только открытая часть управляемой пары.
use super::{
    secrets,
    ssh::{self, HostProof, SshSession},
};
use russh::keys::{Algorithm, HashAlg, PrivateKey, ssh_key::LineEnding};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

pub(super) const KEY_ERROR: &str =
    "Не получилось открыть выбранный ключ OpenSSH. Разблокируйте его или выберите другой файл.";
pub(super) const LOCKED: &str = "Выберите SSH-ключ и введите фразу для его разблокировки.";
pub(super) const CHANGED: &str = "Сохранённый ключ изменился. Выберите файл SSH-ключа заново.";
pub(super) const PUBLIC: &str =
    "Это открытая часть ключа. Выберите парный файл без окончания .pub.";
const PANEL: &str = "Перейти на ключ пока не удалось. Прежний вход сохранён. Проверьте открытый ключ в панели хостинга.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethod {
    #[default]
    Password,
    KeyFile,
    Agent,
    ManagedKey,
}

// Не реализуем Debug, Serialize и Deserialize. Обмен с окном ограничен сведениями о способе входа.
#[derive(Clone)]
pub enum Credential {
    Password(String),
    KeyFile {
        path: PathBuf,
        passphrase: Option<String>,
    },
    SavedKeyFile {
        path: PathBuf,
        fingerprint: String,
        passphrase: Option<String>,
    },
    Agent {
        fingerprint: String,
    },
    ManagedKey(String),
}

impl Credential {
    pub fn with_passphrase(mut self, mut phrase: Option<String>) -> Self {
        if let Self::SavedKeyFile { passphrase, .. } = &mut self {
            std::mem::swap(passphrase, &mut phrase);
        }
        phrase.zeroize();
        self
    }

    pub fn method(&self) -> AuthMethod {
        match self {
            Self::Password(_) => AuthMethod::Password,
            Self::KeyFile { .. } | Self::SavedKeyFile { .. } => AuthMethod::KeyFile,
            Self::Agent { .. } => AuthMethod::Agent,
            Self::ManagedKey(_) => AuthMethod::ManagedKey,
        }
    }
}

impl Drop for Credential {
    fn drop(&mut self) {
        match self {
            Self::Password(value) | Self::ManagedKey(value) => value.zeroize(),
            Self::KeyFile { passphrase, .. } | Self::SavedKeyFile { passphrase, .. } => {
                passphrase.zeroize()
            }
            _ => {}
        }
    }
}

async fn read_file(path: &Path) -> Result<PrivateKey, String> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pub"))
    {
        return Err(PUBLIC.into());
    }
    let metadata = tokio::fs::metadata(path).await.map_err(|_| KEY_ERROR)?;
    if !metadata.is_file() || metadata.len() > 256 * 1024 {
        return Err(KEY_ERROR.into());
    }
    let contents = Zeroizing::new(tokio::fs::read(path).await.map_err(|_| KEY_ERROR)?);
    PrivateKey::from_openssh(&contents).map_err(|_| KEY_ERROR.into())
}

pub async fn needs_passphrase(path: &Path) -> Result<bool, String> {
    Ok(read_file(path).await?.is_encrypted())
}

pub(super) async fn fingerprint(path: &Path) -> Result<String, String> {
    Ok(read_file(path)
        .await?
        .fingerprint(HashAlg::Sha256)
        .to_string())
}

pub(super) async fn unlocked(credential: &Credential) -> Result<PrivateKey, String> {
    let (key, passphrase) = match credential {
        Credential::KeyFile { path, passphrase } => (read_file(path).await?, passphrase.as_ref()),
        Credential::SavedKeyFile {
            path,
            fingerprint,
            passphrase,
        } => {
            let key = read_file(path).await?;
            if key.fingerprint(HashAlg::Sha256).to_string() != *fingerprint {
                return Err(CHANGED.into());
            }
            (key, passphrase.as_ref())
        }
        Credential::ManagedKey(text) => {
            (PrivateKey::from_openssh(text).map_err(|_| KEY_ERROR)?, None)
        }
        _ => return Err(KEY_ERROR.into()),
    };
    if !key.is_encrypted() {
        return Ok(key);
    }
    let phrase = Zeroizing::new(passphrase.ok_or(LOCKED)?.clone());
    tokio::task::spawn_blocking(move || key.decrypt(phrase.as_bytes()))
        .await
        .map_err(|_| KEY_ERROR)?
        .map_err(|_| LOCKED.into())
}

pub(super) fn generate() -> Result<Zeroizing<String>, String> {
    PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519)
        .and_then(|key| key.to_openssh(LineEnding::LF))
        .map_err(|_| "Не удалось создать ключ для этого компьютера.".into())
}

pub(super) fn public_line(text: &str) -> Result<String, String> {
    let key = PrivateKey::from_openssh(text).map_err(|_| KEY_ERROR)?;
    let public = key.public_key().to_openssh().map_err(|_| KEY_ERROR)?;
    Ok(format!("{} MyWork", public.trim_end()))
}

#[cfg(test)]
pub async fn managed_public_key(profile: &str, proof: &HostProof) -> Result<String, String> {
    public_line(&secrets::managed_key(profile, proof, false).await?)
}

pub async fn enroll(
    profile: &str,
    proof: &HostProof,
    session: &SshSession,
) -> Result<Credential, String> {
    if session.proof != *proof || session.method != AuthMethod::Password {
        return Err("Для настройки нового ключа войдите на этот VPS по паролю.".into());
    }
    let private = secrets::managed_key(profile, proof, true).await?;
    let request = format!("add {}\n", public_line(&private)?);
    let output = session.exec(EDIT_KEYS, request.as_bytes()).await?;
    if output.status != 0 {
        return Err(PANEL.into());
    }
    let credential = Credential::ManagedKey(private.to_string());
    ssh::connect(proof, &credential).await.map_err(|_| PANEL)?;
    Ok(credential)
}

#[cfg(test)]
pub async fn revoke(
    profile: &str,
    proof: &HostProof,
    alternative: &Credential,
) -> Result<(), String> {
    if alternative.method() == AuthMethod::ManagedKey {
        return Err("До отзыва ключа подтвердите другой способ входа на VPS.".into());
    }
    let public = managed_public_key(profile, proof).await?;
    let session = ssh::connect(proof, alternative).await?;
    let request = format!("remove {public}\n");
    if session.exec(EDIT_KEYS, request.as_bytes()).await?.status != 0 {
        return Err("Не удалось отозвать ключ. Проверьте список ключей в панели хостинга.".into());
    }
    secrets::remove_key(profile, proof).await
}

// Выполняется только на VPS от имени владельца. Сериализуем параллельные операции на
// каталоге, не идём по ссылкам и не обходим уже заданные для того же ключа ограничения.
pub(super) const EDIT_KEYS: &str = r##"python3 -I -c '
import fcntl, os, re, stat, sys, tempfile
action, line = sys.stdin.buffer.readline(256).rstrip(b"\n").split(b" ", 1)
if action not in (b"add", b"remove") or not re.fullmatch(rb"ssh-ed25519 [A-Za-z0-9+/]{68} MyWork", line):
    sys.exit(1)
os.umask(0o077)
os.chdir(os.environ["HOME"])
if action == b"add":
    os.makedirs(".ssh", mode=0o700, exist_ok=True)
directory = os.open(".ssh", os.O_DIRECTORY | os.O_NOFOLLOW)
os.fchdir(directory)
def safe(info):
    return info.st_uid == os.getuid() and not info.st_mode & 0o022
if not safe(os.fstat(directory)):
    sys.exit(1)
fcntl.flock(directory, fcntl.LOCK_EX)
name = "authorized_keys"
flags = os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_APPEND
fd = os.open(name, flags | (os.O_CREAT if action == b"add" else 0), 0o600)
fcntl.flock(fd, fcntl.LOCK_EX)
before = os.fstat(fd)
if not safe(before) or not stat.S_ISREG(before.st_mode) or before.st_nlink != 1 or before.st_size > 4194304:
    sys.exit(1)
data = os.read(fd, before.st_size + 1)
if len(data) != before.st_size:
    sys.exit(1)
rows = data.splitlines(keepends=True)
matching = [row for row in rows if line.split()[1] in row.split() and not row.lstrip().startswith(b"#")]
def unchanged():
    now = os.lstat(name)
    return os.path.samestat(before, now) and now.st_ctime_ns == before.st_ctime_ns and now.st_size == before.st_size
if action == b"add":
    if matching:
        sys.exit(0 if len(matching) == 1 and matching[0].rstrip(b"\r\n") == line else 1)
    if not unchanged():
        sys.exit(1)
    entry = (b"\n" if data and not data.endswith(b"\n") else b"") + line + b"\n"
    if os.write(fd, entry) != len(entry):
        sys.exit(1)
    os.fsync(fd)
else:
    if matching != [line + b"\n"]:
        sys.exit(1)
    with tempfile.NamedTemporaryFile(dir=".", delete=False) as tmp:
        try:
            tmp.writelines(row for row in rows if row != matching[0])
            tmp.flush()
            os.fsync(tmp.fileno())
            if not unchanged():
                sys.exit(1)
            os.replace(tmp.name, name)
        finally:
            if os.path.exists(tmp.name):
                os.unlink(tmp.name)
os.fsync(directory)
'"##;
