//! Заливка — временная однородная поверхность. Показ цвета сам по себе
//! не подтверждает качество изображения.
use super::{scene::*, *};
use crate::RunState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fill {
    White,
    Black,
    Red,
    Green,
    Blue,
}

impl Fill {
    pub fn rgb(self) -> u32 {
        match self {
            Self::White => 0xffffff,
            Self::Black => 0,
            Self::Red => 0xff0000,
            Self::Green => 0x00ff00,
            Self::Blue => 0x0000ff,
        }
    }
}

impl ViewState {
    pub fn fill(&self) -> Option<Fill> {
        self.manual.fill
    }

    pub(super) fn may_fill(&self) -> bool {
        self.page == Page::Test(CheckId::DisplayColors)
            && self.panel.is_none()
            && self.active
            && self
                .report()
                .is_some_and(|r| r.run.state != RunState::Running)
    }
}

pub(super) fn palette(s: &mut Scene, v: &ViewState, r: Rect) {
    for (i, (fill, name)) in [
        (Fill::White, "Белый"),
        (Fill::Black, "Чёрный"),
        (Fill::Red, "Красный"),
        (Fill::Green, "Зелёный"),
        (Fill::Blue, "Синий"),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = r.column(i as i32, 5, 6);
        s.button(
            tile,
            name,
            Action::Manual(ManualAction::Fill(fill)),
            if v.may_fill() {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        let side = 16.min(r.h - 5);
        s.block(
            Rect::new(tile.x + 7, tile.y + (tile.h - side) / 2, side, side),
            fill.rgb(),
            SOFT,
            4,
        );
    }
}
