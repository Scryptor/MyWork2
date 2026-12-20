//! Свободные каналы одного рабочего места. В набор попадают только полностью
//! прочитанные ответы. При остановке реле его набор удаляется вместе с ним.
use axum::body::Body;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::{Instant, timeout};

pub(super) type Client = hyper::client::conn::http1::SendRequest<Body>;

const MAX_IDLE: usize = 6;
const MAX_AGE: Duration = Duration::from_secs(5);

struct Idle {
    client: Client,
    since: Instant,
}

impl Idle {
    fn available(&self) -> bool {
        self.since.elapsed() < MAX_AGE && !self.client.is_closed()
    }
}

#[derive(Clone, Default)]
pub(super) struct Pool(Arc<Mutex<Vec<Idle>>>);

impl Pool {
    pub(super) async fn take(&self) -> Option<Client> {
        let mut idle = {
            let mut list = crate::locked(&self.0);
            list.retain(Idle::available);
            list.pop()?
        };
        match timeout(Duration::from_millis(100), idle.client.ready()).await {
            Ok(Ok(())) => Some(idle.client),
            _ => None,
        }
    }

    pub(super) fn put(&self, client: Client) {
        if client.is_closed() {
            return;
        }
        let mut list = crate::locked(&self.0);
        list.retain(Idle::available);
        if list.len() < MAX_IDLE {
            list.push(Idle {
                client,
                since: Instant::now(),
            });
        }
    }
}
