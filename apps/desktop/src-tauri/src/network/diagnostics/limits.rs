//! Таблицы живут до смены настройки и ограничены даже при множестве адресов.
use chrono::{DateTime, Duration, Utc};
use pcd::{
    Uuid,
    delivery::wire::{GRANT_TTL, Grant, Offer, Rejection},
};
use std::{collections::HashMap, net::Ipv4Addr};

const ATTEMPTS: u8 = 30;
const PER_PEER: usize = 8;
const CAPACITY: usize = 128;

#[derive(Default)]
pub(super) struct Limits {
    clients: HashMap<Ipv4Addr, (DateTime<Utc>, u8)>,
    grants: HashMap<Uuid, (Ipv4Addr, DateTime<Utc>)>,
}

impl Limits {
    pub fn charge(&mut self, ip: Ipv4Addr, now: DateTime<Utc>) -> Result<(), Rejection> {
        self.clients.retain(|_, (first, _)| {
            (Duration::zero()..Duration::minutes(1)).contains(&(now - *first))
        });
        if self.clients.len() >= CAPACITY && !self.clients.contains_key(&ip) {
            return Err(Rejection::Busy);
        }
        let (_, used) = self.clients.entry(ip).or_insert((now, 0));
        if *used >= ATTEMPTS {
            return Err(Rejection::Busy);
        }
        *used += 1;
        Ok(())
    }

    fn expire(&mut self, now: DateTime<Utc>) {
        self.grants
            .retain(|_, (_, issued)| (now - *issued).to_std().is_ok_and(|age| age < GRANT_TTL));
    }

    pub fn issue(&mut self, ip: Ipv4Addr, now: DateTime<Utc>) -> Result<Grant, Rejection> {
        self.expire(now);
        if self.grants.len() >= CAPACITY
            || self.grants.values().filter(|(peer, _)| *peer == ip).count() >= PER_PEER
        {
            return Err(Rejection::Busy);
        }
        let id = Uuid::new_v4();
        self.grants.insert(id, (ip, now));
        Ok(Grant {
            offer: Offer::current(),
            id,
        })
    }

    pub fn take(&mut self, ip: Ipv4Addr, id: Uuid, now: DateTime<Utc>) -> Result<(), Rejection> {
        self.expire(now);
        if self.grants.get(&id).is_none_or(|(peer, _)| *peer != ip) {
            return Err(Rejection::Denied);
        }
        self.grants.remove(&id);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
