//! Уведомления для открытых списков заказов и склада. В WebSocket передаётся только сигнал перечитать список.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use chrono::{DateTime, Utc};
use mw_core::{Core, CoreError};
use tokio::sync::watch;
use uuid::Uuid;

use crate::auth::bearer_token;
use crate::error::ApiError;
use crate::extract::Json;
use crate::state::AppState;

struct Ticket {
    session_token: String,
    expires: DateTime<Utc>,
}

/// Браузер не может поставить Authorization при открытии WebSocket. Билет живёт полминуты,
/// подходит только для одной подписки и погашается до переключения протокола.
#[derive(Default)]
pub(crate) struct Tickets(Mutex<HashMap<String, Ticket>>);

impl Tickets {
    fn issue(&self, token: &str, now: DateTime<Utc>) -> Result<String, CoreError> {
        let mut tickets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        tickets.retain(|_, t| t.expires > now);
        if tickets.len() >= 1024 {
            return Err(CoreError::Unavailable("Слишком много ожидающих подписок"));
        }
        let key = format!("mw.orders.{}", Uuid::new_v4());
        tickets.insert(
            key.clone(),
            Ticket {
                session_token: token.to_owned(),
                expires: now + chrono::Duration::seconds(30),
            },
        );
        Ok(key)
    }

    fn take(&self, key: &str, now: DateTime<Utc>) -> Result<String, CoreError> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key)
            .filter(|t| t.expires > now)
            .map(|t| t.session_token)
            .ok_or(CoreError::Unauthenticated)
    }
}

/// Одноразовый билет на подписку. Нужен токен вошедшего сотрудника, в том числе на loopback.
#[utoipa::path(post, path = "/api/v1/orders/events", tag = "Заказы", security(("bearer" = [])),
    responses((status = 200, description = "Билет для Sec-WebSocket-Protocol на ближайшие 30 секунд", content_type = "application/json", body = String)))]
pub(super) async fn ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<String>, ApiError> {
    let token = bearer_token(&headers)?.ok_or(CoreError::Unauthenticated)?;
    state.core.authenticate(token).await?;
    Ok(Json(
        state.order_tickets.issue(token, state.core.now_utc())?,
    ))
}

/// Подписка WebSocket. В Sec-WebSocket-Protocol передаётся билет от POST на тот же путь.
/// После `ready` клиент перечитывает свой список обычным GET с токеном. События `created` и
/// `updated` относятся к заказам, `stock` — к складу и требуют права на просмотр склада.
/// `photo` приходит только сеансу, открывшему камеру телефона, и предлагает перечитать вложения.
#[utoipa::path(get, path = "/api/v1/orders/events", tag = "Заказы",
    responses((status = 101, description = "Подписка на изменения заказов и склада открыта")))]
pub(super) async fn subscribe(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    let ws = ws.map_err(|_| ApiError::bad_request("Требуется подключение WebSocket"))?;
    let key = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|h| h.to_str().ok())
        .ok_or(CoreError::Unauthenticated)?;
    let token = state.order_tickets.take(key, state.core.now_utc())?;
    let actor = state.core.authenticate(&token).await?;
    let creations = state.core.subscribe_order_creations(&actor);
    let updates = state.core.subscribe_order_updates(&actor);
    let stock = state.core.subscribe_stock_changes(&actor).ok();
    let photos = state.core.subscribe_mobile_photos(&token);
    let shutdown = state.core.shutdown_token();
    Ok(ws
        .protocols([key.to_owned()])
        .read_buffer_size(1024)
        .write_buffer_size(1024)
        .max_message_size(128)
        .max_frame_size(128)
        .on_upgrade(move |socket| async move {
            // Остановка сервера прерывает и ожидание события, и медленную запись в сокет.
            tokio::select! {
                _ = shutdown.cancelled() => {},
                _ = state.config.disconnect.cancelled() => {},
                _ = stream(socket, state.core, creations, updates, stock, photos, token) => {},
            }
        }))
}

async fn stock_changed(stock: &mut Option<watch::Receiver<()>>) {
    match stock {
        Some(rx) => {
            let _ = rx.changed().await;
        }
        None => std::future::pending().await,
    }
}

async fn stream(
    mut socket: WebSocket,
    core: Core,
    mut creations: watch::Receiver<()>,
    mut updates: watch::Receiver<()>,
    mut stock: Option<watch::Receiver<()>>,
    mut photos: watch::Receiver<()>,
    token: String,
) {
    if socket.send(Message::Text("ready".into())).await.is_err() {
        return;
    }
    let heartbeat = Duration::from_secs(30);
    let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + heartbeat, heartbeat);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut awaiting_pong = false;
    loop {
        let message = tokio::select! {
            _ = creations.changed() => Message::Text("created".into()),
            _ = photos.changed() => Message::Text("photo".into()),
            _ = updates.changed() => Message::Text("updated".into()),
            _ = stock_changed(&mut stock) => Message::Text("stock".into()),
            peer = socket.recv() => match peer {
                Some(Ok(Message::Pong(_))) => {
                    awaiting_pong = false;
                    continue;
                }
                Some(Ok(Message::Ping(_))) => continue,
                _ => return,
            },
            _ = tick.tick() => {
                if awaiting_pong {
                    return;
                }
                awaiting_pong = true;
                Message::Ping(Default::default())
            }
        };
        if let Message::Text(event) = &message {
            let allowed = core.authenticate(&token).await.is_ok_and(|actor| {
                event.as_str() != "stock" || core.subscribe_stock_changes(&actor).is_ok()
            });
            if !allowed {
                let _ = socket.send(Message::Close(None)).await;
                return;
            }
        }
        if !matches!(
            tokio::time::timeout(heartbeat, socket.send(message)).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}
