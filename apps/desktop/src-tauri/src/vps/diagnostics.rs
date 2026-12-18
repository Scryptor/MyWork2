//! Операция сохраняется в профиле. У каждого запуска свои номер и длительность.
use super::{Action, Route, Status, Workstation};
use crate::support::HttpsContext;
use std::{fmt::Display, future::Future, time::Instant};

tokio::task_local! { static ATTEMPT: String; }

// Номер запроса интерфейса нужен только для журнала. По нему нельзя выбирать профиль.
pub(super) fn request_id<'a>(support: Option<&'a str>, profile: &'a str) -> &'a str {
    support.filter(|id| super::valid_id(id)).unwrap_or(profile)
}

pub(super) fn link(profile: &super::Profile) {
    if let Some(id) = crate::support::operation() {
        record(
            false,
            format!(
                "Установка {} · попытка {id} · предыдущая попытка {}",
                profile.id,
                profile.previous_support_id.as_deref().unwrap_or("—")
            ),
        );
    }
}

pub(super) async fn cancelled(
    profile: &mut super::Profile,
    data: &std::path::Path,
) -> Result<(), String> {
    let request = super::new_id()?;
    profile.link_attempt(&request);
    profile.problem = Some("cancelled".into());
    profile.issue = None;
    crate::support::setup_attempt(
        &profile.id.clone(),
        attempt(&request, "Отмена установки", async {
            link(profile);
            profile.save(data)
        }),
    )
    .await
}

// В отладочной сборке каждый вложенный контекст Tokio увеличивает кадр
// задачи. Не встраиваем в запуск программы всю установку или восстановление.
pub(super) fn attempt<'a, T: 'a>(
    id: &'a str,
    name: &'a str,
    work: impl Future<Output = Result<T, String>> + 'a,
) -> impl Future<Output = Result<T, String>> + 'a {
    attempt_with(id, name, work, |_| None)
}

// Команда может вернуть готовую мастерскую, хотя HTTPS не прошёл проверку.
// Берём состояние после всех шагов, включая повторную проверку и откат.
pub(super) fn https_attempt<'a>(
    id: &'a str,
    name: &'a str,
    action: Action,
    work: impl Future<Output = Result<Status, String>> + 'a,
) -> impl Future<Output = Result<Status, String>> + 'a {
    attempt_with(id, name, work, move |status| {
        if action == Action::OpenSsh {
            return None;
        }
        let route = match status.route {
            Some(Route::Ssh) => "SSH",
            Some(Route::Https) => "HTTPS",
            None => "—",
        };
        let workstation = match status.workstation {
            Workstation::Ok => "ok",
            Workstation::Failed => "failed",
            Workstation::Unchecked => "unchecked",
        };
        let mut summary = format!("Маршрут {route} · HTTPS с рабочего места {workstation}");
        let mut failed = status.workstation == Workstation::Failed;
        if let Some(h) = status.https.as_ref().filter(|h| h.revision().is_some()) {
            failed |= h.local == "failed" || h.rollback == "failed";
            summary.push_str(&format!(
                " · публикация {} · HTTPS на сервере {} · откат {}",
                h.status, h.local, h.rollback
            ));
        }
        if status.support_id.as_deref() == Some(id)
            && let Some(issue) = &status.issue
        {
            failed = true;
            summary.push_str(&format!(
                " · {} {}/{}",
                issue.source, issue.stage, issue.code
            ));
        }
        let current = status.support_id.as_deref() == Some(id);
        let context = HttpsContext {
            action: action.name().to_owned(),
            previous: if current {
                status.previous_support_id.clone()
            } else {
                status.support_id.clone()
            },
            cause: if current { status.issue.clone() } else { None },
        };
        Some((failed, summary, context))
    })
}

fn attempt_with<'a, T: 'a>(
    id: &'a str,
    name: &'a str,
    work: impl Future<Output = Result<T, String>> + 'a,
    outcome: impl FnOnce(&T) -> Option<(bool, String, HttpsContext)> + 'a,
) -> impl Future<Output = Result<T, String>> + 'a {
    let work = Box::pin(work);
    async move {
        if !super::valid_id(id) {
            return work.await;
        }
        let label = format!("{name} {}", &id[..8]);
        crate::support::scope(
            id,
            ATTEMPT.scope(label, async {
                let start = Instant::now();
                record(false, "Начало");
                let result = work.await;
                let elapsed = start.elapsed().as_millis();
                match &result {
                    Ok(value) => match outcome(value) {
                        Some((failed, text, context)) => {
                            emit(failed, format!("{text} · {elapsed} мс"), Some(context))
                        }
                        None => record(false, format!("выполнено · {elapsed} мс")),
                    },
                    Err(error) => record(error != "cancelled", format!("{error} · {elapsed} мс")),
                }
                result
            }),
        )
        .await
    }
}

pub(super) fn record(failed: bool, message: impl Into<String>) {
    emit(failed, message.into(), None);
}

fn emit(failed: bool, message: String, context: Option<HttpsContext>) {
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
        if let Some(context) = context {
            crate::support::https_result(&id, failed, &message, context);
        } else {
            crate::support::vps(&id, failed, message);
        }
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
