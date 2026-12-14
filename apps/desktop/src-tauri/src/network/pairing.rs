//! Одноразовая проверка сертификата главного компьютера. Сотрудник входит отдельно.
//! Роль A принадлежит рабочему месту, B — хосту. Знание цифр подтверждает только
//! хост: он не доверяет рабочему месту и ничего ему не разрешает по результату.
use super::{Network, Peer, relay};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use mw_core::Core;
use serde::Serialize;
use sha2::Sha256;
use spake2::{Ed25519Group, Group, Identity, Password, Spake2};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Mutex, time::timeout};
use zeroize::Zeroizing;

const PATH: &str = "/desktop-pairing/v1";
const BINARY: &str = "application/octet-stream";
const TTL: i64 = 90;
const MESSAGE: usize = 33; // роль и точка Ed25519
const RESPONSE: usize = MESSAGE + 32; // сообщение хоста и HMAC-SHA256
const UNAVAILABLE: &str = "Не удалось создать код. Попробуйте ещё раз.";
const INVALID: &str =
    "Код не подошёл, истёк или уже использован. Получите новый код на главном компьютере.";
const UNSUPPORTED: &str = "Хост не поддерживает подключение по цифрам. Обновите программу на нём или выберите ручную сверку.";
const TIMEOUT: &str = "Главный компьютер не ответил. Проверьте соединение и получите новый код.";

#[derive(Serialize)]
pub(crate) struct Ticket {
    pub(super) id: String,
    pub(super) pin: String,
    pub(super) ttl_seconds: i64,
}

struct Pending {
    id: String,
    pin: Zeroizing<String>,
    // Только в памяти хоста. При попытке ядро заново проверяет исходный сеанс.
    issuer: Zeroizing<String>,
    issued: DateTime<Utc>,
}

impl Pending {
    fn valid_at(&self, now: DateTime<Utc>) -> bool {
        let age = now - self.issued;
        age >= chrono::Duration::zero() && age < chrono::Duration::seconds(TTL)
    }
}

#[derive(Clone)]
pub(super) struct Pairing {
    core: Core,
    fingerprint: String,
    pending: Arc<Mutex<Option<Pending>>>,
}

impl Pairing {
    pub fn new(core: &Core, fingerprint: &str) -> Self {
        Self {
            core: core.clone(),
            fingerprint: fingerprint.to_owned(),
            pending: Arc::default(),
        }
    }

    pub async fn issue(&self, token: &str) -> Result<Ticket, String> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|_| UNAVAILABLE)?;
        let id = hex::encode(bytes);
        // Отбрасываем неполный диапазон, чтобы все шесть цифр были равновероятны.
        let pin = loop {
            let value = getrandom::u32().map_err(|_| UNAVAILABLE)?;
            if value < u32::MAX - u32::MAX % 1_000_000 {
                break format!("{:06}", value % 1_000_000);
            }
        };
        *self.pending.lock().await = Some(Pending {
            id: id.clone(),
            pin: Zeroizing::new(pin.clone()),
            issuer: Zeroizing::new(token.to_owned()),
            issued: self.core.now_utc(),
        });
        // Удаляем секреты и без следующего запроса, если окно уже закрыто.
        // Таймер старого приглашения не должен отозвать новое или удерживать хост.
        let pending = Arc::downgrade(&self.pending);
        let original = id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(TTL as u64)).await;
            if let Some(pending) = pending.upgrade() {
                let mut slot = pending.lock().await;
                slot.take_if(|t| t.id == original);
            }
        });
        Ok(Ticket {
            id,
            pin,
            ttl_seconds: TTL,
        })
    }

    async fn current(&self) -> tokio::sync::MutexGuard<'_, Option<Pending>> {
        let mut slot = self.pending.lock().await;
        slot.take_if(|ticket| !ticket.valid_at(self.core.now_utc()));
        slot
    }

    pub async fn active(&self, id: &str, token: &str) -> bool {
        self.current()
            .await
            .as_ref()
            .is_some_and(|t| t.id == id && t.issuer.as_str() == token)
    }

    pub async fn cancel(&self, id: &str) {
        self.current().await.take_if(|t| t.id == id);
    }

    pub fn route(&self, router: Router) -> Router {
        let pairing = self.clone();
        router.route(PATH, post(move |req| pairing.clone().exchange(req)))
    }

    async fn exchange(self, req: Request<Body>) -> Result<Response, StatusCode> {
        let headers = req.headers();
        if req.uri().query().is_some()
            || headers.contains_key(header::ORIGIN)
            || headers.contains_key(header::AUTHORIZATION)
            || headers.contains_key(header::COOKIE)
            || headers
                .get(header::CONTENT_TYPE)
                .is_none_or(|v| v != BINARY)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Пока читаем тело, администратор может отменить или заменить код.
        let id = self
            .current()
            .await
            .as_ref()
            .ok_or(StatusCode::GONE)?
            .id
            .clone();
        let request = timeout(Duration::from_secs(3), to_bytes(req.into_body(), MESSAGE))
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
            .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
        if request.len() != MESSAGE {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Списываем под блокировкой до проверки, в том числе при неверных цифрах.
        let ticket = self
            .current()
            .await
            .take_if(|t| t.id == id)
            .ok_or(StatusCode::GONE)?;
        // При выходе окно уже может потерять токен и не успеть отменить код.
        let _access = timeout(
            Duration::from_secs(3),
            Network::manager_access(&self.core, &ticket.issuer),
        )
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::GONE)?;
        if !ticket.valid_at(self.core.now_utc()) {
            return Err(StatusCode::GONE);
        }
        let proof = answer(&self.fingerprint, &ticket.pin, &request)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        Ok(([(header::CACHE_CONTROL, "no-store")], proof).into_response())
    }
}

type Exchange = Spake2<Ed25519Group>;

fn identities(fingerprint: &str) -> (Identity, Identity) {
    (
        Identity::new(format!("mywork/desktop-pairing/v1/client/{fingerprint}").as_bytes()),
        Identity::new(format!("mywork/desktop-pairing/v1/host/{fingerprint}").as_bytes()),
    )
}

fn challenge(fingerprint: &str, pin: &str) -> Result<(Exchange, Vec<u8>), &'static str> {
    if pin.len() != 6 || !pin.bytes().all(|n| n.is_ascii_digit()) {
        return Err("Введите шесть цифр с главного компьютера.");
    }
    let (a, b) = identities(fingerprint);
    Ok(Exchange::start_a(&Password::new(pin), &a, &b))
}

// Ключ SPAKE2 уже связан с обеими ролями, полным SHA-256 сертификата и обоими
// случайными сообщениями. Применяем его только для подтверждения со стороны хоста.
fn host_mac(state: Exchange, incoming: &[u8]) -> Result<Hmac<Sha256>, &'static str> {
    // spake2 0.4 проверяет длину, роль и распаковку. Дополнительно требуем
    // каноническую ненулевую точку подгруппы простого порядка с обеих сторон.
    let bytes = incoming.get(1..).ok_or(INVALID)?;
    let point = Ed25519Group::bytes_to_element(bytes).ok_or(INVALID)?;
    if point.compress().as_bytes() != bytes || point.is_small_order() || !point.is_torsion_free() {
        return Err(INVALID);
    }
    let key = Zeroizing::new(state.finish(incoming).map_err(|_| INVALID)?);
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|_| INVALID)?;
    mac.update(b"mywork/desktop-pairing/v1/host-confirmation");
    Ok(mac)
}

fn answer(fingerprint: &str, pin: &str, request: &[u8]) -> Result<Vec<u8>, &'static str> {
    let (a, b) = identities(fingerprint);
    let (host, mut response) = Exchange::start_b(&Password::new(pin), &a, &b);
    response.extend_from_slice(&host_mac(host, request)?.finalize().into_bytes());
    Ok(response)
}

fn confirm(client: Exchange, response: &[u8]) -> Result<(), &'static str> {
    if response.len() != RESPONSE {
        return Err(INVALID);
    }
    let (message, proof) = response.split_at(MESSAGE);
    host_mac(client, message)?
        .verify_slice(proof)
        .map_err(|_| INVALID)
}

pub(super) async fn verify(peer: &Peer, pin: &str) -> Result<(), String> {
    if peer.vps.is_some() {
        return Err(UNSUPPORTED.into());
    }
    let (client, message) = challenge(&peer.pin, pin)?;
    let request = Request::post(PATH)
        .header(header::CONTENT_TYPE, BINARY)
        .body(Body::from(message))
        .map_err(|_| INVALID)?;
    // У relay тот же строгий TLS по полному отпечатку. До проверки разрешён
    // ровно этот запрос, без токена и без переходов на другие адреса.
    timeout(Duration::from_secs(8), async {
        let response = relay::send(peer, request).await?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND
            | StatusCode::METHOD_NOT_ALLOWED
            | StatusCode::UNSUPPORTED_MEDIA_TYPE => return Err(UNSUPPORTED.into()),
            _ => return Err(INVALID.into()),
        }
        let bytes = to_bytes(response.into_body(), RESPONSE)
            .await
            .map_err(|_| INVALID)?;
        confirm(client, &bytes).map_err(String::from)
    })
    .await
    .map_err(|_| TIMEOUT)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn vps_requires_explicit_manual_confirmation_before_any_request() {
        let peer = Peer {
            address: "127.0.0.1:1".into(),
            pin: "AB".repeat(32),
            vps: Some(crate::vps::Transport::Public {
                install_id: "ab".repeat(16),
                root: vec![],
            }),
        };
        assert_eq!(verify(&peer, "000015").await.unwrap_err(), UNSUPPORTED);
    }

    #[test]
    fn host_refuses_points_outside_the_prime_order_subgroup_and_the_identity() {
        let fingerprint = "AB".repeat(32);
        let mut request = [0; 33];
        request[0] = b'A';
        assert!(answer(&fingerprint, "001234", &request).is_err());
        request[1] = 1;
        assert!(answer(&fingerprint, "001234", &request).is_err());

        let torsion = Ed25519Group::bytes_to_element(&[0; 32]).unwrap();
        let mixed = Ed25519Group::const_m() + torsion;
        request[1..].copy_from_slice(mixed.compress().as_bytes());
        assert!(answer(&fingerprint, "001234", &request).is_err());
    }

    #[test]
    fn leading_zeroes_survive_and_the_proof_is_bound_to_the_full_certificate_and_challenge() {
        let fingerprint = "AB".repeat(32);
        let changed = format!("{}AC", "AB".repeat(31));
        let (client, request) = challenge(&fingerprint, "001234").unwrap();
        let proof = answer(&fingerprint, "001234", &request).unwrap();
        assert_eq!(request.len(), 33);
        assert_eq!(proof.len(), 65);
        let (another, _) = challenge(&fingerprint, "001234").unwrap();
        assert!(confirm(another, &proof).is_err());
        confirm(client, &proof).unwrap();
        for server in [fingerprint.as_str(), &changed] {
            let (client, request) = challenge(&fingerprint, "001234").unwrap();
            let mut proof = answer(server, "001234", &request).unwrap();
            if server == fingerprint {
                proof[64] ^= 1;
            }
            assert!(confirm(client, &proof).is_err());
        }
        for size in [0, 32, 33, 64, 66] {
            let (client, _) = challenge(&fingerprint, "001234").unwrap();
            assert!(confirm(client, &vec![0; size]).is_err());
        }
    }
}
