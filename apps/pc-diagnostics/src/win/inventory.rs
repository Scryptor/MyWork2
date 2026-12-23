//! Полный осмотр в исходной учётной записи Windows. Без канала ProbeHost
//! доступны те же семь опросов, кроме отдельных защищённых свойств.
use super::{events, notifications::Notifications, pnp, power, storage, system};
use crate::{
    CollectionMode, DeviceChange, DeviceId, Event, Group, GroupState, MissingReason as Reason,
    Session, SessionError, State, Timestamp, Uuid,
    inventory::{Collector, Probe, ProbeResult, map_property},
    telemetry::ReadingStatus,
};
use std::time::Instant;
use windows_sys::Win32::Foundation::*;

pub struct WindowsInventory {
    id: Uuid,
    collector: Collector,
    notifications: Option<Result<Notifications, Reason>>,
}

impl WindowsInventory {
    pub fn start(session: &Session) -> Self {
        let start = session.view().started_at;
        let mut collector = Collector::default();
        collector.set(Group::System, |deadline| system::collect(deadline, None));
        collector.set(Group::Pnp, pnp::collect);
        collector.set(Group::Storage, storage::collect);
        collector.set(Group::Power, power::collect);
        collector.set(Group::Events, move |deadline: Instant| {
            events::collect(start, deadline)
        });
        collector.set(Group::Sensors, system::sensors);
        collector.set(Group::Network, super::network::inventory);
        let mut inventory = Self {
            id: session.view().report_id,
            collector,
            notifications: None,
        };
        inventory.subscribe(session);
        inventory
    }

    /// Передавать только после проверки пакета и установки канала ProbeLaunch.
    /// На работающей телеметрии не ждём освобождения источника.
    pub fn set_protected(
        &mut self,
        client: std::sync::Arc<std::sync::Mutex<super::sensors::ProbeClient>>,
    ) {
        self.collector.set(Group::System, move |deadline| {
            system::collect(deadline, Some(&client))
        });
    }

    pub fn set_network(&mut self, probe: impl Probe) {
        self.collector.set(Group::Network, probe);
    }

    fn subscribe(&mut self, session: &Session) {
        if self.notifications.is_none()
            && session.view().collection.mode == CollectionMode::Full
            && session.view().state == State::Running
        {
            self.notifications = Some(Notifications::subscribe());
        }
    }

    pub fn notification_error(&self) -> Option<Reason> {
        self.notifications.as_ref()?.as_ref().err().copied()
    }

    pub fn refresh(&self, session: &mut Session) -> Result<(), SessionError> {
        if self.id != session.view().report_id {
            return Err(SessionError::InvalidTransition);
        }
        for group in Group::ALL {
            session.apply(Event::Refresh(group))?;
        }
        Ok(())
    }

    /// Вызывать по таймеру окна, начиная с команды полного осмотра.
    /// Возвращённые ограничения и неоднозначные подключения показать мастеру.
    pub fn update(
        &mut self,
        session: &mut Session,
        now: Timestamp,
        mut lost: impl FnMut(&DeviceId),
    ) -> Result<Vec<DeviceChange>, SessionError> {
        if self.id != session.view().report_id || session.view().state != State::Running {
            return Ok(vec![]);
        }
        self.subscribe(session);
        let mut changes = Vec::new();
        if let Some(Ok(watcher)) = &self.notifications
            && let Some((removed, overflow)) = watcher.take()
        {
            session.apply(Event::Tick(now))?;
            if !removed.is_empty() {
                changes.extend(session.disconnect_instances(removed, &mut lost)?);
            }
            if overflow {
                changes.push(DeviceChange::Limit(crate::InventoryLimit::Source));
            }
            for group in [
                Group::Pnp,
                Group::Storage,
                Group::Power,
                Group::Sensors,
                Group::Network,
            ] {
                session.apply(Event::Refresh(group))?;
            }
        }
        changes.extend(self.collector.update(session, now, lost)?);
        // Если новое устройство распознано вторым источником, ранее прочитанный
        // драйвер остаётся только у прежнего экземпляра. Уточняем его новым PnP.
        let missing_driver = changes.iter().any(|change| {
            let DeviceChange::NeedsReview(id) = change else {
                return false;
            };
            session
                .view()
                .devices
                .iter()
                .any(|d| d.id == *id && d.kind == "disk" && d.driver.is_none())
        });
        if missing_driver {
            session.apply(Event::Refresh(Group::Pnp))?;
        }
        Ok(changes)
    }
}

pub(super) fn wide(s: &[u16]) -> Option<String> {
    let end = s.iter().position(|&n| n == 0).unwrap_or(s.len());
    let text = String::from_utf16(&s[..end]).ok()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

pub(super) fn last_error() -> Reason {
    match unsafe { GetLastError() } {
        ERROR_ACCESS_DENIED => Reason::Denied,
        ERROR_FILE_NOT_FOUND
        | ERROR_NOT_FOUND
        | ERROR_INVALID_DATA
        | ERROR_DEVICE_NOT_CONNECTED => Reason::Absent,
        ERROR_NOT_SUPPORTED | ERROR_CALL_NOT_IMPLEMENTED | ERROR_INVALID_FUNCTION => {
            Reason::Unsupported
        }
        ERROR_TIMEOUT | WAIT_TIMEOUT => Reason::Timeout,
        _ => Reason::Error,
    }
}

pub(super) fn reason(status: ReadingStatus) -> Reason {
    map_property::<()>(Err(status)).unwrap_err()
}

pub(super) fn failure(group: Group, why: Reason) -> ProbeResult {
    ProbeResult::empty(
        group,
        match why {
            Reason::Denied => GroupState::Denied,
            Reason::Unsupported | Reason::Absent => GroupState::Unsupported,
            Reason::Timeout => GroupState::Timeout,
            Reason::Error => GroupState::Error,
        },
    )
}
