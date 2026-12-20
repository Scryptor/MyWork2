//! Ограничиваем паузу в передаче, пока обработчик читает тело и записывает файл.
use axum::body::{Body, Bytes, HttpBody};
use http_body::{Frame, SizeHint};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::time::Instant;

pub const TRANSFER_SILENCE: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Progress(Arc<Mutex<Instant>>);

impl Progress {
    fn last(&self) -> std::sync::MutexGuard<'_, Instant> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Tracked {
    body: Body,
    progress: Progress,
}

impl HttpBody for Tracked {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(cx);
        if matches!(frame, Poll::Ready(Some(Ok(_)))) {
            *self.progress.last() = Instant::now();
        }
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

pub fn track(body: Body) -> (Body, Progress) {
    let progress = Progress(Arc::new(Mutex::new(Instant::now())));
    (
        Body::new(Tracked {
            body,
            progress: progress.clone(),
        }),
        progress,
    )
}

pub async fn until_silent<F: Future>(
    progress: &Progress,
    silence: Duration,
    work: F,
) -> Option<F::Output> {
    tokio::pin!(work);
    // Таймер переставляем только при срабатывании, не на каждом блоке.
    loop {
        let deadline = *progress.last() + silence;
        tokio::select! {
            result = &mut work => return Some(result),
            () = tokio::time::sleep_until(deadline) => {
                if *progress.last() + silence <= Instant::now() {
                    return None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    #[tokio::test]
    async fn tracking_preserves_the_body_size_and_end() {
        let (mut body, _) = track(Body::from("hello"));
        assert!(!body.is_end_stream());
        assert_eq!(body.size_hint().exact(), Some(5));
        assert!(body.frame().await.is_some());
        assert!(body.is_end_stream());
        assert_eq!(body.size_hint().exact(), Some(0));
    }
}
