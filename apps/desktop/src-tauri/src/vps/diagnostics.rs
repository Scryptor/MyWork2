//! Операция сохраняется в профиле. У каждого запуска свои номер и длительность.
use std::{fmt::Display, future::Future, time::Instant};

tokio::task_local! { static ATTEMPT: String; }

// Номер запроса интерфейса нужен только для журнала. По нему нельзя выбирать профиль.
pub(super) fn request_id<'a>(support: Option<&'a str>, profile: &'a str) -> &'a str {
    support.filter(|id| super::valid_id(id)).unwrap_or(profile)
}

// В отладочной сборке каждый вложенный контекст Tokio увеличивает кадр
// задачи. Не встраиваем в запуск программы всю установку или восстановление.
pub(super) fn attempt<'a, T: 'a>(
    id: &'a str,
    name: &'a str,
    work: impl Future<Output = Result<T, String>> + 'a,
) -> impl Future<Output = Result<T, String>> + 'a {
    let work = Box::pin(work);
    async move {
        if !super::valid_id(id) {
            return work.await;
        }
        let tag = super::new_id().unwrap_or_default();
        let label = format!("{name} {}", tag.get(..8).unwrap_or_default());
        crate::support::scope(
            id,
            ATTEMPT.scope(label, async {
                let start = Instant::now();
                record(false, "Начало");
                let result = work.await;
                let status = result
                    .as_ref()
                    .err()
                    .map(String::as_str)
                    .unwrap_or("выполнено");
                record(
                    result.is_err() && status != "cancelled",
                    format!("{status} · {} мс", start.elapsed().as_millis()),
                );
                result
            }),
        )
        .await
    }
}

pub(super) fn record(failed: bool, message: impl Into<String>) {
    let message = mw_api::support_store::scrub(&message.into());
    #[cfg(test)]
    if CAPTURE.with_borrow_mut(|slot| {
        if let Some(events) = slot {
            events.push((failed, message.clone()));
            return true;
        }
        false
    }) {
        return;
    }
    if let Some(id) = crate::support::operation() {
        let message = ATTEMPT
            .try_with(|tag| format!("{tag} · {message}"))
            .unwrap_or(message);
        crate::support::vps(&id, failed, message);
    }
}

pub(super) fn failure(stage: &str, error: &impl Display) {
    record(true, format!("{stage} · {error}"));
}

pub(super) fn activated(transfer: bool) {
    record(
        false,
        if transfer {
            "Перенос завершён · мастерская проверена по SSH"
        } else {
            "Установка завершена · мастерская проверена по SSH"
        },
    );
}

#[cfg(test)]
type Events = Vec<(bool, String)>;
#[cfg(test)]
thread_local! { static CAPTURE: std::cell::RefCell<Option<Events>> = const { std::cell::RefCell::new(None) }; }
#[cfg(test)]
pub(super) async fn capture(work: impl Future<Output = ()>) -> Events {
    CAPTURE.set(Some(vec![]));
    work.await;
    CAPTURE.take().unwrap_or_default()
}
