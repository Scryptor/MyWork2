//! Ограничитель тяжёлых вычислений (хэши паролей, рендер документов): не больше заданного числа
//! одновременно и вне рабочих потоков async-рантайма.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::CoreError;

/// Дёшево клонируется; разрешение живёт до конца вычисления, даже если вызывающий отказался ждать.
#[derive(Clone)]
pub(crate) struct BlockingGate {
    permits: Arc<Semaphore>,
    /// Текст внутренней ошибки, если вычисление оборвалось (паника).
    failure: &'static str,
}

impl BlockingGate {
    pub(crate) fn new(permits: usize, failure: &'static str) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(permits)),
            failure,
        }
    }

    /// Ждёт свободное разрешение и выполняет `work` вне рабочего потока async-рантайма.
    pub(crate) async fn run<R: Send + 'static>(
        &self,
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Result<R, CoreError> {
        self.run_with_start(|| (), work).await
    }

    /// Вызывает `on_start` после ожидания, перед передачей работы в пул. Между этими
    /// действиями нет `.await`, а переданную в пул работу отмена запроса не остановит.
    pub(crate) async fn run_with_start<R: Send + 'static>(
        &self,
        on_start: impl FnOnce(),
        work: impl FnOnce() -> R + Send + 'static,
    ) -> Result<R, CoreError> {
        self.run_with_permit(on_start, move |_permit| work()).await
    }

    /// Подготовка занимает только место у `workers`, построение — ещё и у `self`.
    /// Если запрос отменён за время запуска или в очереди на рендер, готовое
    /// задание будет сброшено без вызова, а процесс вернётся в пул.
    pub(crate) async fn run_prepared<R, E, F>(
        &self,
        workers: &Self,
        prepare: impl FnOnce() -> Result<F, E> + Send + 'static,
    ) -> Result<Result<R, E>, CoreError>
    where
        R: Send + 'static,
        E: Send + 'static,
        F: FnOnce() -> Result<R, E> + Send + 'static,
    {
        let (ready, slot) = workers
            .run_with_permit(|| (), move |slot| (prepare(), slot))
            .await?;
        let work = match ready {
            Ok(work) => work,
            Err(error) => return Ok(Err(error)),
        };
        self.run(move || {
            let _slot = slot;
            work()
        })
        .await
    }

    async fn run_with_permit<R: Send + 'static>(
        &self,
        on_start: impl FnOnce(),
        work: impl FnOnce(OwnedSemaphorePermit) -> R + Send + 'static,
    ) -> Result<R, CoreError> {
        let permit = Arc::clone(&self.permits)
            .acquire_owned()
            .await
            .map_err(|_| CoreError::Internal("ограничитель вычислений закрыт".into()))?;
        on_start();
        tokio::task::spawn_blocking(move || work(permit))
            .await
            .map_err(|_| CoreError::Internal(self.failure.into()))
    }

    #[cfg(test)]
    pub(crate) fn available(&self) -> usize {
        self.permits.available_permits()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_finished_computation_releases_its_permit_before_the_result_is_collected() {
        let gate = BlockingGate::new(1, "сбой");
        let (start, wait) = std::sync::mpsc::channel();
        let mut first = std::pin::pin!(gate.run(move || wait.recv_timeout(Duration::from_secs(3))));
        tokio::select! {
            biased;
            _ = &mut first => panic!("вычисление не дождалось запуска"),
            _ = std::future::ready(()) => {}
        }
        start.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(1), gate.run(|| ()))
            .await
            .unwrap()
            .unwrap();
        first.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn cancelled_startup_keeps_only_the_worker_slot_and_never_renders() {
        let workers = BlockingGate::new(1, "запуск");
        let renders = BlockingGate::new(2, "рендер");
        let (ready, started) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let (render, rendered) = tokio::sync::oneshot::channel();
        let request = tokio::spawn({
            let (workers, renders) = (workers.clone(), renders.clone());
            async move {
                renders
                    .run_prepared(&workers, move || {
                        ready.send(()).unwrap();
                        wait.recv_timeout(Duration::from_secs(3)).unwrap();
                        Ok::<_, ()>(move || {
                            render.send(()).unwrap();
                            Ok(())
                        })
                    })
                    .await
            }
        });
        started.await.unwrap();
        assert_eq!(renders.available(), 2);
        assert_eq!(workers.available(), 0);
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert_eq!(workers.available(), 0);
        finish.send(()).unwrap();
        assert!(rendered.await.is_err());
        workers.run(|| ()).await.unwrap();
        assert_eq!(renders.available(), 2);
    }

    #[tokio::test]
    async fn prepared_work_holds_both_slots_until_done() {
        let workers = BlockingGate::new(2, "запуск");
        let renders = BlockingGate::new(2, "рендер");
        let (w, r) = (workers.clone(), renders.clone());
        let result = renders
            .run_prepared(&workers, move || {
                assert_eq!(w.available(), 1);
                assert_eq!(r.available(), 2);
                Ok::<_, ()>(move || Ok((w.available(), r.available())))
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result, (1, 1));
        assert_eq!(workers.available(), 2);
        assert_eq!(renders.available(), 2);
    }

    #[tokio::test]
    async fn cancellation_while_waiting_does_not_signal_start() {
        let gate = BlockingGate::new(1, "сбой");
        let held = gate.permits.acquire().await.unwrap();
        let mut started = false;
        tokio::select! {
            biased;
            _ = gate.run_with_start(|| started = true, || ()) => panic!("разрешение занято"),
            _ = std::future::ready(()) => {}
        }
        assert!(!started);
        drop(held);
        gate.run_with_start(|| started = true, || ()).await.unwrap();
        assert!(started);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gate_limits_concurrent_work() {
        let gate = BlockingGate::new(2, "сбой");
        let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let (gate, now, peak) = (gate.clone(), now.clone(), peak.clone());
                tokio::spawn(async move {
                    gate.run(move || {
                        let n = now.fetch_add(1, SeqCst) + 1;
                        peak.fetch_max(n, SeqCst);
                        std::thread::sleep(Duration::from_millis(30));
                        now.fetch_sub(1, SeqCst);
                    })
                    .await
                })
            })
            .collect();
        for t in tasks {
            t.await.unwrap().unwrap();
        }
        assert!(peak.load(SeqCst) <= 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn permit_is_held_until_work_ends_even_if_caller_gives_up() {
        let gate = BlockingGate::new(1, "сбой");
        let g = gate.clone();
        let caller = tokio::spawn(async move {
            g.run(|| std::thread::sleep(Duration::from_millis(200)))
                .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        caller.abort();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(gate.available(), 0);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(gate.available(), 1);
    }

    #[tokio::test]
    async fn a_panic_in_the_work_is_an_internal_error_with_the_gates_text() {
        let gate = BlockingGate::new(1, "сбой построения документа");
        let result = gate.run(|| -> u8 { panic!("тестовый сбой") }).await;
        assert!(
            matches!(&result, Err(CoreError::Internal(m)) if m == "сбой построения документа"),
            "{result:?}"
        );
        assert_eq!(gate.available(), 1);
    }
}
