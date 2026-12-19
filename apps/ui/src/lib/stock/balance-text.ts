export const balanceText = {
	edit: 'Остаток по точке',
	title: 'Остатки и хранение',
	total: (pieces: string) => `Всего ${pieces}`,
	less: (name: string) => `Уменьшить на 1 · ${name}`,
	more: (name: string) => `Увеличить на 1 · ${name}`,
	confirmLess: 'Уменьшить на 1',
	confirmTitle: 'Уменьшить остаток?',
	confirmCell: (point: string, cell: string, left: number) =>
		`«${point}» — из ячейки ${cell} уйдёт 1 шт. На точке останется ${left} шт.`,
	assign: 'Указать точку',
	assignTitle: 'Указать точку хранения',
	assignHint: (free: number) => `Без точки и без ячейки — ${free} шт. Общий остаток не изменится.`,
	archivedCell: 'Точка в архиве. Выберите ячейку на другой точке.',
	adjust: (name: string) => `Изменить остаток · ${name}`,
	totalHint: 'Измените количество в разделе «Остатки и хранение»',
	move: 'Переместить',
	transfer: 'Переместить между точками',
	from: 'Откуда',
	to: 'Куда',
	pickTarget: 'Выберите другую точку',
	ownThreshold: 'Свой порог для этой точки',
	override: (n: number) => (n === 0 ? 'Напоминания отключены' : `Докупить при ${n}`),
	inherited: (n: number) =>
		n === 0 ? 'По общему правилу напоминаний нет' : `Общий порог — ${n} шт.`,
	changed: 'Позиция изменилась. Проверьте обновлённые остатки и подтвердите ещё раз.',
	available: (total: number, free: number) =>
		`Сейчас на точке ${total} шт., из них без ячейки ${free} шт.`,
	reduce: (cells: string) => `Снимем из ячеек — ${cells}.`,
	transferHint: 'В пункте назначения детали останутся без ячейки.',
	cellPoint: (name: string) => `Точка назначения — ${name}`,
	route: (from: string, to: string) => `${from} → ${to}`
};
