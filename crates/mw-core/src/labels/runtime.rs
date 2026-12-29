//! Растры и разовые разрешения живут только до завершения работы этого сервера.
//! Записи в БД устанавливают порядок. Блокировку памяти никогда не держим при вводе-выводе.
use super::{render::Snapshot, *};
use crate::{VersionedId, auth::sessions::new_token};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const MAX_MEMORY: usize = 128 * 1024 * 1024;
const MAX_PREVIEWS: usize = 128;
const MAX_PENDING: usize = 256;
const TICKET_SECS: i64 = 45;

pub(super) struct Ticket {
    pub actor: Actor,
    pub printer: VersionedId,
    pub kind: Grant,
    pub expires: i64,
}
pub(super) enum Grant {
    Pair,
    Challenge(LabelPurpose),
    Proof(LabelPurpose, String),
    Service(Box<LabelService>),
    Working(String, bool),
}
pub(super) struct Delivery {
    pub snapshot: Arc<Snapshot>,
    pub claim: Option<String>,
}

#[derive(Default)]
pub(super) struct Memory {
    pub previews: HashMap<String, Arc<Snapshot>>,
    pub jobs: HashMap<i64, Delivery>,
    pub tickets: HashMap<String, Ticket>,
}
#[derive(Default)]
pub(crate) struct Runtime(Mutex<Memory>);

impl Runtime {
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut Memory) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn purge(&self, now: i64) {
        self.with(|m| {
            m.previews.retain(|_, s| s.expires > now);
            m.tickets.retain(|_, t| t.expires > now);
        });
    }

    pub(super) fn preview(&self, token: &str, actor: &Actor, now: i64) -> Result<Arc<Snapshot>> {
        self.with(|m| {
            m.previews
                .get(token)
                .filter(|s| s.owner == owner(actor) && s.expires > now)
                .cloned()
        })
        .ok_or_else(|| invalid("Обновите предпросмотр перед печатью"))
    }

    pub(super) fn insert(&self, now: i64, token: String, snapshot: Arc<Snapshot>) -> Result<()> {
        self.purge(now);
        self.with(|m| {
            let pending: usize = m.jobs.values().map(|j| j.snapshot.size).sum();
            let mut used =
                pending + snapshot.size + m.previews.values().map(|s| s.size).sum::<usize>();
            if pending + snapshot.size > MAX_MEMORY || m.jobs.len() >= MAX_PENDING {
                return Err(invalid(
                    "Очередь заполнена. Дождитесь завершения предыдущих заданий",
                ));
            }
            while used > MAX_MEMORY || m.previews.len() >= MAX_PREVIEWS {
                let Some(oldest) = m
                    .previews
                    .iter()
                    .min_by_key(|(_, s)| s.expires)
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                if let Some(evicted) = m.previews.remove(&oldest) {
                    used -= evicted.size;
                }
            }
            m.previews.insert(token, snapshot);
            Ok(())
        })
    }

    pub(super) fn ticket(
        &self,
        now: i64,
        actor: Actor,
        printer: VersionedId,
        kind: Grant,
    ) -> Result<String> {
        self.purge(now);
        let key = new_token()?;
        self.with(|m| {
            if m.tickets.len() >= 512 {
                return Err(invalid("Дождитесь окончания подключения"));
            }
            let ttl = if matches!(kind, Grant::Working(..)) {
                150
            } else {
                TICKET_SECS
            };
            m.tickets.insert(
                key.clone(),
                Ticket {
                    actor,
                    printer,
                    kind,
                    expires: now + ttl,
                },
            );
            Ok(key)
        })
    }

    pub(super) fn consume(&self, now: i64, key: &str) -> Result<Ticket> {
        self.with(|m| m.tickets.remove(key).filter(|t| t.expires > now))
            .ok_or(CoreError::Unauthenticated)
    }
}
