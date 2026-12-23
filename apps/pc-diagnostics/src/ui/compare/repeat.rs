use super::*;
use crate::{
    CollectionMode, Event, RunMode, RunState, Workload, report::CheckpointTrigger, ui::scene::*,
};

pub(super) fn work(items: &[Workload]) -> String {
    let names = items
        .iter()
        .map(|w| match w {
            Workload::Cpu => "CPU",
            Workload::Gpu => "GPU",
            Workload::Memory => "ОЗУ",
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        "—".into()
    } else {
        names.join(" + ")
    }
}

impl ViewState {
    pub(super) fn profile_source(&self) -> Option<Arc<Report>> {
        if self.page == Page::Comparison {
            let pair = self.comparison.pair.as_ref()?;
            if !pair.confirmed {
                return None;
            }
            return pair.repeat_source().cloned();
        }
        self.current_comparison_source()
            .filter(|r| r.run.profile.is_some())
    }

    fn repeat_blocked(&self, source: &Report) -> Option<&'static str> {
        if self.disk_busy() || self.stress_busy() || self.active_check.is_some() {
            return Some("Сначала завершите проверку и дождитесь подтверждения остановки.");
        }
        if self.running() {
            let r = self.report()?;
            if r.run.mode == RunMode::Stress
                || r.run.mode == RunMode::Monitor && r.run.state != RunState::Running
                || source.report_id == r.report_id
            {
                return Some("Завершите и сохраните текущий осмотр. Повтор начнёт новый осмотр.");
            }
            if r.baseline.is_some_and(|k| k != key(source)) {
                return Some("У этого осмотра уже есть другая исходная редакция.");
            }
        } else if !self.current_saved() || self.saving() {
            return Some("Сохраните отчёт и дождитесь подтверждения записи.");
        }
        None
    }

    pub(in crate::ui) fn begin_repeat(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        let source = self
            .profile_source()
            .ok_or("У этого отчёта нет профиля для повтора.")?;
        if let Some(reason) = self.repeat_blocked(&source) {
            return Err(reason.into());
        }
        let mut start_full = false;
        if self.running() {
            let session = self.live.as_mut().unwrap();
            session.link(&source).map_err(|e| e.to_string())?;
            if session.view().collection.mode == CollectionMode::Selected {
                session
                    .apply(Event::BeginFullInspection)
                    .map_err(|e| e.to_string())?;
                start_full = true;
            }
            self.checkpoint(CheckpointTrigger::Change, effects);
        } else {
            // Отдельное подтверждение переводит окно из просмотра в новый
            // осмотр. Импортированные устройства и показания здесь не нужны.
            let mut session = Session::start(Uuid::new_v4(), self.now, CollectionMode::Full);
            session.link(&source).map_err(|e| e.to_string())?;
            session
                .apply(Event::SetStage(self.stage))
                .map_err(|e| e.to_string())?;
            let access = self.access;
            *self = Self::new(LaunchMode::Inspect, self.now);
            self.started = true;
            self.access = access;
            self.live = Some(session);
            effects.push(Effect::File(FileOp::Release));
            if access == Access::NotRequested {
                self.request(effects);
            }
            start_full = true;
        }
        if start_full {
            effects.extend([
                Effect::StartInventory,
                Effect::FindWorkshop,
                Effect::SuggestFolder,
            ]);
        }
        self.comparison = Workspace {
            baseline: Some(source.clone()),
            ..Default::default()
        };
        self.prepare_repeat(source);
        Ok(())
    }
}

pub(in crate::ui) fn repeat_panel(s: &mut Scene, v: &ViewState, b: Rect) {
    let Some(source) = v.profile_source() else {
        return;
    };
    let Some(p) = &source.run.profile else { return };
    let h = if s.compact { 23 } else { 33 };
    let font = if s.compact { 14 } else { 16 };
    let live = v.running();
    let op = if matches!(v.mode, LaunchMode::View(_)) {
        "Начнём полный опрос ПК и поиск мастерских. Запрос прав только в подписанной сборке."
    } else if live
        && v.report()
            .is_some_and(|r| r.collection.mode == CollectionMode::Full)
    {
        "Связать текущий осмотр с этой редакцией. Проверим устройства и питание заново."
    } else {
        "Начнём полный опрос ПК и поиск мастерских. Номер заказа не копируется."
    };
    let details = format!(
        "{} · {} · ред. {}    /    {}    ·    {}",
        source
            .machine
            .model
            .as_deref()
            .unwrap_or("Модель неизвестна"),
        summary::order(&source),
        source.revision,
        work(&p.requested),
        p.algorithm
    );
    let params = format!(
        "Покой {} с    ·    Нагрузка {} с    ·    Остывание {} с    ·    {}",
        p.idle_s,
        p.load_s,
        p.cooldown_s,
        charts::draw::power(source.run.power)
    );
    let reason = v.repeat_blocked(&source);
    let warning = reason.unwrap_or(if source.collection.mode == CollectionMode::Selected {
        "В файле отдельные проверки. Выберите цели заново, нужен новый допуск."
    } else {
        "Без нового допуска и проверенных местных пределов нагрузка недоступна. Можно наблюдать."
    });
    for (i, (line, color)) in [
        (details.as_str(), LIGHT),
        (params.as_str(), SOFT),
        (op, AQUA),
        (warning, AMBER),
    ]
    .into_iter()
    .enumerate()
    {
        s.label(
            b.row(i as i32 * h, h),
            line,
            font,
            color,
            i == 0,
            Align::Left,
        );
    }
    let bottom = b.row(b.h - 45, 40);
    if !live {
        for (i, stage) in [Stage::Before, Stage::After].into_iter().enumerate() {
            s.button(
                bottom.part(155 * i as i32, 148),
                start::stage(stage),
                Action::Stage(stage),
                if stage == v.stage {
                    Style::Selected
                } else {
                    Style::Normal
                },
            );
        }
    }
    s.button(
        bottom.part(b.w - 265, 265),
        if live {
            "Связать и сверить профиль"
        } else {
            "Начать новый осмотр"
        },
        Action::Apply,
        if reason.is_none() {
            Style::Primary
        } else {
            Style::Disabled
        },
    );
}
