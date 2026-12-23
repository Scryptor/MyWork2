//! Разрешение действует один раз, только в памяти текущего осмотра.
//! Номер и этап берём из неизменяемого снимка именно выбранного события.
use super::Workshop;
use crate::{Milestone, Order};
use std::net::SocketAddr;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Destination {
    pub workshop: Workshop,
    pub target_order: Order,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SendRequest {
    pub address: SocketAddr,
}

#[derive(Default)]
pub struct Consent(Option<(Milestone, SendRequest)>);

impl Consent {
    pub fn new(event: Milestone, address: SocketAddr) -> Option<Self> {
        (event != Milestone::RunEnded).then_some(Self(Some((event, SendRequest { address }))))
    }

    pub fn event(&self) -> Option<Milestone> {
        self.0.map(|(event, _)| event)
    }
}

pub fn on_milestone(event: Milestone, consent: &mut Consent) -> Option<SendRequest> {
    if consent.event() == Some(event) {
        consent.0.take().map(|(_, request)| request)
    } else {
        if event == Milestone::InspectionCompleted {
            *consent = Consent::default();
        }
        None
    }
}

/// Линейный код акта не заменяется ссылкой из клиентского QR статуса.
/// Правила чтения уже сохранённых архивов от этого не меняются.
pub(crate) fn valid_order(order: &Order) -> bool {
    order.is_valid()
        && !matches!(order, Order::Barcode(value) if
            value.trim_start().split_once("://").is_some_and(|(scheme,_)|
                scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
            )
        )
}
