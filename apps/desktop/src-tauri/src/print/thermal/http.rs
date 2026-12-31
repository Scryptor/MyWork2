//! Всегда обращаемся к назначенному при запуске локальному адресу MyWork.
//! Реле рабочего места само выбирает защищённое соединение с мастерской.
use super::Target;
use mw_core::{VersionedId, labels::*};
use mw_domain::permission::Permission;
use mw_thermal::Result;
use reqwest::{Client, StatusCode, Url, header, redirect};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::time::Duration;

const UNAVAILABLE: &str = "Нет ответа от сервера MyWork";
const INVALID: &str = "Некорректный ответ сервера печати";
pub(super) const REVOKED: &str = "Привязка принтера недействительна";

/// Системная привязка требует явного подтверждения поддержки драйвера.
/// Для прямого подключения и эмулятора остаётся прежний запрос.
pub(super) fn pair_request(id: &VersionedId, target: &Target) -> Result<Vec<u8>> {
    if matches!(target, Target::System { .. }) {
        serde_json::to_vec(&json!({"id": id.id, "version": id.version, "system": true}))
    } else {
        serde_json::to_vec(id)
    }
    .map_err(|_| INVALID.into())
}

pub fn random_secret() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "Не удалось создать ключ принтера")?;
    Ok(hex::encode(bytes))
}

#[derive(Clone)]
pub(super) struct Local {
    client: Client,
    base: Url,
}

enum Credential<'a> {
    User(&'a str),
    Executor(&'a str),
}

impl Local {
    pub fn new(url: &str) -> Result<Self> {
        let base = Url::parse(url).map_err(|_| INVALID)?;
        if base.scheme() != "http"
            || base.host_str() != Some("127.0.0.1")
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path() != "/"
            || base.port().is_none()
        {
            return Err(INVALID.into());
        }
        let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(4))
            .build()
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self { client, base })
    }

    async fn send(
        &self,
        auth: Credential<'_>,
        path: &'static str,
        data: Option<Vec<u8>>,
    ) -> Result<reqwest::Response> {
        let mut url = self.base.clone();
        url.set_path(&format!("/api/v1/{path}"));
        let mut req = if let Some(body) = data {
            self.client
                .post(url)
                .header(header::CONTENT_TYPE, "application/json")
                .body(body)
        } else {
            self.client.get(url)
        };
        match auth {
            Credential::User("") => {}
            Credential::User(token) => req = req.bearer_auth(token),
            Credential::Executor(key) => {
                let mut header =
                    header::HeaderValue::from_str(&format!("Label {key}")).map_err(|_| INVALID)?;
                header.set_sensitive(true);
                req = req.header(header::AUTHORIZATION, header);
            }
        }
        req.send().await.map_err(|_| UNAVAILABLE.into())
    }

    /// Разрешение конкретной передачи не является ключом подключения.
    /// Старый сервер также мог вернуть 401 для отменённого задания.
    pub async fn claim(
        &self,
        key: &str,
        claim: &LabelClaim,
        result: Option<LabelOutcome>,
    ) -> Result<bool> {
        let (path, body) = match result {
            None => ("labels/executor/start", serde_json::to_vec(claim)),
            Some(outcome) => (
                "labels/executor/finish",
                serde_json::to_vec(&json!({"claim":claim,"outcome":outcome})),
            ),
        };
        let response = self
            .send(
                Credential::Executor(key),
                path,
                Some(body.map_err(|_| INVALID)?),
            )
            .await?;
        match response.status() {
            StatusCode::NO_CONTENT => Ok(true),
            StatusCode::CONFLICT | StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED => Ok(false),
            _ => Err(UNAVAILABLE.into()),
        }
    }

    async fn request<T: DeserializeOwned>(
        &self,
        auth: Credential<'_>,
        path: &'static str,
        data: Option<Vec<u8>>,
    ) -> Result<T> {
        let executor = matches!(auth, Credential::Executor(_));
        let mut response = self.send(auth, path, data).await?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(if executor {
                REVOKED
            } else {
                "Войдите в программу"
            }
            .into());
        }
        if status == StatusCode::FORBIDDEN {
            return Err("Недостаточно прав для работы с принтером".into());
        }
        let max = if path == "labels/executor/reserve" {
            46 * 1024 * 1024
        } else {
            2 * 1024 * 1024
        };
        let mut bytes = vec![];
        while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
            if bytes.len() + chunk.len() > max {
                return Err(INVALID.into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            return Err(serde_json::from_slice::<mw_api::ErrorBody>(&bytes)
                .map(|e| e.message)
                .unwrap_or_else(|_| UNAVAILABLE.into()));
        }
        if status == StatusCode::NO_CONTENT {
            bytes.extend_from_slice(b"null");
        }
        serde_json::from_slice(&bytes).map_err(|_| INVALID.into())
    }

    pub async fn management(&self, token: &str) -> Result<()> {
        let me: mw_api::CurrentUser = self
            .request(Credential::User(token), "auth/me", None)
            .await?;
        if !me.permissions.contains(Permission::LabelsManage) {
            return Err("Требуется право управления этикетками".into());
        }
        let state: LabelState = self
            .request(Credential::User(token), "labels/state", None)
            .await?;
        if !state.enabled {
            return Err("Раздел «Этикетки» выключен".into());
        }
        Ok(())
    }
    pub async fn pairing(&self, token: &str, id: &VersionedId, target: &Target) -> Result<String> {
        self.management(token).await?;
        let available: Vec<LabelPrinter> = self
            .request(Credential::User(token), "labels/printers", None)
            .await?;
        if !available
            .iter()
            .any(|p| p.id == id.id && p.version == id.version && target.matches(p) && !p.paired)
        {
            return Err("Обновите список. Сверьте способ подключения и убедитесь, что принтер ещё не привязан".into());
        }
        self.request(
            Credential::User(token),
            "labels/pair",
            Some(pair_request(id, target)?),
        )
        .await
    }
    pub async fn post<T: DeserializeOwned>(
        &self,
        key: &str,
        path: &'static str,
        data: impl Serialize,
    ) -> Result<T> {
        self.request(
            Credential::Executor(key),
            path,
            Some(serde_json::to_vec(&data).map_err(|_| INVALID)?),
        )
        .await
    }
    pub async fn pair(&self, key: &str, ticket: &str, device_key: &str) -> Result<LabelPrinter> {
        self.post(
            key,
            "labels/executor/pair",
            json!({"ticket":ticket,"device_key":device_key}),
        )
        .await
    }
}
