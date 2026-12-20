//! Короткоживущие одноразовые билеты на скачивание и подписку.
use std::{collections::VecDeque, sync::Mutex};

use chrono::{DateTime, Duration, Utc};
use mw_core::CoreError;

const TICKETS_PER_USER: usize = 16;
const MAX_TICKETS: usize = 1024;

struct Ticket<T> {
    key: String,
    owner: Option<i64>,
    expires: DateTime<Utc>,
    value: T,
}

pub(crate) struct Tickets<T>(Mutex<VecDeque<Ticket<T>>>);

impl<T> Default for Tickets<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T> Tickets<T> {
    pub(crate) fn issue(
        &self,
        key: String,
        owner: Option<i64>,
        value: T,
        now: DateTime<Utc>,
    ) -> Result<(), CoreError> {
        let mut tickets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        tickets.retain(|t| t.expires > now);
        // Порядок выдачи сохраняется и при переводе часов назад.
        let mut owned = tickets.iter().enumerate().filter(|(_, t)| t.owner == owner);
        if let Some((oldest, _)) = owned.next()
            && owned.count() + 1 >= TICKETS_PER_USER
        {
            tickets.remove(oldest);
        }
        if tickets.len() >= MAX_TICKETS {
            return Err(CoreError::Unavailable(
                "Слишком много ожидающих запросов. Повторите через полминуты",
            ));
        }
        tickets.push_back(Ticket {
            key,
            owner,
            expires: now + Duration::seconds(30),
            value,
        });
        Ok(())
    }

    pub(crate) fn take(&self, key: &str, now: DateTime<Utc>) -> Option<T> {
        let mut tickets = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let index = tickets.iter().position(|t| t.key == key)?;
        tickets
            .remove(index)
            .filter(|t| t.expires > now)
            .map(|t| t.value)
    }
}
