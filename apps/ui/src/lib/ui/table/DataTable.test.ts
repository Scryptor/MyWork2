import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { createRawSnippet, tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { prefs } from '#lib/design/prefs.svelte.js';
import { menuRuntime } from '#lib/context-menu/runtime.svelte.js';
import DataTable from './DataTableHarness.test-helper.svelte';
import SelectionHarness from './DataTableSelectionHarness.test-helper.svelte';
import type { Column } from './types.js';

interface Item {
	id: number;
	name: string;
}

const ROWS: Item[] = Array.from({ length: 5 }, (_, i) => ({ id: i + 1, name: `Строка ${i + 1}` }));
const nameCell = createRawSnippet<[unknown]>((item) => ({
	render: () => `<span>${(item() as Item).name}</span>`
}));
const COLUMNS: Column<unknown>[] = [{ id: 'name', header: 'Имя', width: 160, cell: nameCell }];

// jsdom has no layout: the virtualizer reads the scroller's client size, give it one.
beforeEach(() => {
	vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400);
	vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
});
afterEach(() => {
	vi.restoreAllMocks();
	localStorage.clear();
});

function setup(selectable: boolean) {
	render(DataTable, {
		props: {
			rows: ROWS,
			columns: COLUMNS,
			rowId: (r: unknown) => (r as Item).id,
			storageKey: 'test',
			ariaLabel: 'Тест',
			selectable,
			activeId: 2
		}
	});
	return screen.getByRole('grid', { name: 'Тест' });
}

async function bodyRows(): Promise<HTMLElement[]> {
	const rows = await screen.findAllByRole('row');
	return rows.slice(1); // the first one is the header row
}

it('a view can set visible columns over device preferences and hear a visibility change', async () => {
	const ui = userEvent.setup();
	const oncolumnschange = vi.fn();
	const columns = [
		...COLUMNS,
		{ ...COLUMNS[0]!, id: 'paid', header: 'Оплачено', hiddenByDefault: true }
	];
	const props = {
		rows: ROWS,
		columns,
		rowId: (r: unknown) => (r as Item).id,
		storageKey: 'test',
		ariaLabel: 'Тест',
		visibleColumns: ['paid'],
		oncolumnschange
	};
	const table = render(DataTable, { props });
	expect(screen.getByRole('columnheader', { name: 'Оплачено' })).toBeInTheDocument();
	expect(screen.queryByRole('columnheader', { name: 'Имя' })).toBeNull();
	await ui.click(screen.getByRole('button', { name: 'Колонки' }));
	expect(screen.queryByLabelText('Поиск по колонкам')).toBeNull();
	// В jsdom всплывающее меню не получает координат, подпись флажка уже доступна.
	await ui.click(await screen.findByLabelText('Имя'));
	expect(oncolumnschange).toHaveBeenCalledExactlyOnceWith(['name', 'paid']);
	await table.rerender({ ...props, visibleColumns: ['name'] });
	expect(screen.queryByRole('columnheader', { name: 'Оплачено' })).toBeNull();
});

it('передаёт ключ колонки общему шаблону ячейки', async () => {
	const cell = createRawSnippet<[unknown, string]>((row, id) => ({
		render: () => `<span>${id()} ${(row() as Item).id}</span>`
	}));
	render(DataTable, {
		props: {
			rows: ROWS,
			columns: [{ ...COLUMNS[0]!, cell }],
			rowId: (r: unknown) => (r as Item).id,
			storageKey: 'test',
			ariaLabel: 'Тест'
		}
	});
	expect((await bodyRows())[0]).toHaveTextContent('name 1');
});

it('длинное меню ищет по словам заголовка, сохраняет выбор и сбрасывает поиск при закрытии', async () => {
	const ui = userEvent.setup();
	const columns = [
		...COLUMNS,
		...Array.from({ length: 25 }, (_, i) => ({
			...COLUMNS[0]!,
			id: String(i),
			header: 'Поле ' + i,
			hiddenByDefault: true
		})),
		{ ...COLUMNS[0]!, id: 'method', header: 'Способ последнего платежа', hiddenByDefault: true }
	];
	const oncolumnschange = vi.fn();
	render(DataTable, {
		props: {
			rows: ROWS,
			columns,
			rowId: (r: unknown) => (r as Item).id,
			storageKey: 'test',
			ariaLabel: 'Тест',
			oncolumnschange
		}
	});
	const trigger = screen.getByRole('button', { name: 'Колонки' });
	await ui.click(trigger);
	const search = await screen.findByLabelText('Поиск по колонкам');
	await ui.type(search, 'ПЛАТ способ');
	expect(screen.queryByLabelText('Имя')).toBeNull();
	await ui.click(screen.getByLabelText('Способ последнего платежа'));
	expect(oncolumnschange).toHaveBeenCalledExactlyOnceWith(['name', 'method']);
	await ui.clear(search);
	expect(screen.getByLabelText('Имя')).toBeChecked();
	await ui.type(search, 'неизвестное');
	expect(screen.getByText('Колонки не найдены')).toBeInTheDocument();
	await ui.keyboard('{Escape}');
	await ui.click(trigger);
	expect(await screen.findByLabelText('Поиск по колонкам')).toHaveValue('');
	expect(screen.getByLabelText('Способ последнего платежа')).toBeChecked();
});

it('наследует прежние настройки и разделяет их при смене пользователя без перезагрузки', async () => {
	localStorage.setItem(
		'mw.table.orders',
		JSON.stringify({
			v: 2,
			order: ['profit', 'name', 'work'],
			hidden: ['work'],
			widths: { profit: 218 }
		})
	);
	const profit = { ...COLUMNS[0]!, id: 'profit', header: 'Прибыль', hiddenByDefault: true };
	const work = { ...COLUMNS[0]!, id: 'work', header: 'Работы', hiddenByDefault: true };
	const props = {
		rows: ROWS,
		columns: [...COLUMNS, work, profit],
		rowId: (r: unknown) => (r as Item).id,
		storageKey: 'orders.1',
		fallbackStorageKey: 'orders',
		ariaLabel: 'Тест'
	};
	const table = render(DataTable, { props });
	const headers = () =>
		screen
			.getAllByRole('columnheader')
			.map((c) => c.textContent?.trim())
			.filter(Boolean);
	expect(headers()).toEqual(['Прибыль', 'Имя']);
	const restricted = { ...props, storageKey: 'orders.2', columns: [...COLUMNS, work] };
	await table.rerender(restricted);
	expect(headers()).toEqual(['Имя']);
	await userEvent.click(screen.getByRole('button', { name: 'Колонки' }));
	expect(screen.queryByLabelText('Прибыль')).toBeNull();
	await userEvent.click(await screen.findByLabelText('Работы'));
	await userEvent.keyboard('{Escape}');
	expect(headers()).toEqual(['Имя', 'Работы']);
	await table.rerender(props);
	expect(headers()).toEqual(['Прибыль', 'Имя']);
	expect(
		table.container.querySelector<HTMLElement>('.mw-table')?.style.getPropertyValue('--cols')
	).toBe('218px 160px minmax(var(--control-lg), 1fr)');
	await table.rerender(restricted);
	expect(headers()).toEqual(['Имя', 'Работы']);
});

describe('DataTable rows for assistive technology', () => {
	it.each([
		{ activeId: 3, key: 'ArrowDown', next: 4 },
		{ activeId: 3, key: 'ArrowUp', next: 2 },
		{ activeId: 50, key: 'ArrowDown', next: 1 }
	])(
		'после исчезновения активной строки $activeId клавиша $key выбирает $next',
		async ({ activeId, key, next }) => {
			const view = render(DataTable, {
				props: {
					rows: ROWS,
					columns: COLUMNS,
					rowId: (r: unknown) => (r as Item).id,
					storageKey: 'cursor',
					ariaLabel: 'Тест',
					activeId
				}
			});
			await bodyRows();
			await view.rerender({ rows: ROWS.filter((row) => row.id !== 3) });
			await fireEvent.keyDown(screen.getByRole('grid'), { key });
			expect(screen.getByRole('row', { name: 'Строка ' + next })).toHaveAttribute(
				'aria-current',
				'true'
			);
		}
	);

	it('not selectable: the current row is aria-current, no row carries aria-selected', async () => {
		const grid = setup(false);
		const rows = await bodyRows();
		expect(rows).toHaveLength(5);
		expect(grid).not.toHaveAttribute('aria-multiselectable');
		for (const row of rows) expect(row).not.toHaveAttribute('aria-selected');
		expect(rows[1]).toHaveAttribute('aria-current', 'true');
		expect(rows[0]).not.toHaveAttribute('aria-current');
		expect(grid).toHaveAttribute('aria-activedescendant', rows[1]!.id);
	});

	it('selectable: multiselectable grid, aria-selected follows the checkbox, not the cursor', async () => {
		const grid = setup(true);
		const rows = await bodyRows();
		expect(grid).toHaveAttribute('aria-multiselectable', 'true');
		for (const row of rows) expect(row).toHaveAttribute('aria-selected', 'false');

		await userEvent.click(within(rows[3]!).getByRole('checkbox', { name: 'Выбрать строку' }));
		expect(rows[3]).toHaveAttribute('aria-selected', 'true');
		expect(rows[3]).not.toHaveAttribute('aria-current');
		expect(rows[1]).toHaveAttribute('aria-current', 'true');
		expect(rows[1]).toHaveAttribute('aria-selected', 'false');
	});
});

describe('DataTable row height follows the UI scale', () => {
	const MANY: Item[] = Array.from({ length: 30 }, (_, i) => ({
		id: i + 1,
		name: `Строка ${i + 1}`
	}));
	function renderMany() {
		render(DataTable, {
			props: {
				rows: MANY,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-many',
				ariaLabel: 'Тест'
			}
		});
	}
	afterEach(() => prefs.set({ scale: 'auto', density: 'comfortable' }));

	it('comfortable at 1.1: 35px rows, the 10th row at 9 rows down', async () => {
		prefs.set({ scale: 1.1, density: 'comfortable' });
		renderMany();
		const rows = await bodyRows();
		expect(rows[0]!.style.height).toBe('35px');
		expect(rows[9]!.style.transform).toBe('translateY(315px)');
	});

	it('compact at 0.9: 25px rows, the 10th row at 9 rows down', async () => {
		prefs.set({ scale: 0.9, density: 'compact' });
		renderMany();
		const rows = await bodyRows();
		expect(rows[0]!.style.height).toBe('25px');
		expect(rows[9]!.style.transform).toBe('translateY(225px)');
	});
});

describe('DataTable columns fill the width', () => {
	const textCell = createRawSnippet<[unknown]>(() => ({ render: () => '<span></span>' }));
	const MIXED: Column<unknown>[] = [
		{ id: 'id', header: '№', width: 80, cell: textCell },
		{ id: 'client', header: 'Клиент', width: 200, minWidth: 120, flex: true, cell: textCell },
		{ id: 'device', header: 'Устройство', width: 180, minWidth: 100, flex: true, cell: textCell },
		{ id: 'status', header: 'Статус', width: 150, cell: textCell }
	];
	function renderMixed(selectable = false) {
		const { container } = render(DataTable, {
			props: {
				rows: ROWS,
				columns: MIXED,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-fill',
				ariaLabel: 'Тест',
				selectable
			}
		});
		const table = container.querySelector<HTMLElement>('.mw-table')!;
		return {
			cols: () => table.style.getPropertyValue('--cols'),
			min: () => table.style.getPropertyValue('--table-min')
		};
	}
	afterEach(() => prefs.set({ scale: 'auto' }));

	it('text columns share the spare width down to their minimum; the others keep their px', () => {
		const { cols, min } = renderMixed();
		expect(cols()).toBe('80px minmax(120px, 200fr) minmax(100px, 180fr) 150px var(--control-lg)');
		expect(min()).toBe('calc(450px + 1 * var(--control-lg))');
	});

	it('the minimums and fixed widths follow the UI scale', () => {
		prefs.set({ scale: 1.25 });
		const { cols, min } = renderMixed(true);
		expect(cols()).toBe(
			'var(--control-lg) 100px minmax(150px, 200fr) minmax(125px, 180fr) 188px var(--control-lg)'
		);
		expect(min()).toBe('calc(563px + 2 * var(--control-lg))');
	});

	it('a column the user resized is fixed at its width', () => {
		localStorage.setItem(
			'mw.table.test-fill',
			JSON.stringify({ v: 2, order: [], hidden: [], widths: { client: 260 } })
		);
		const { cols, min } = renderMixed();
		expect(cols()).toBe('80px 260px minmax(100px, 180fr) 150px var(--control-lg)');
		expect(min()).toBe('calc(590px + 1 * var(--control-lg))');
	});

	it('without a flexible column the last one takes the rest', () => {
		localStorage.setItem(
			'mw.table.test-fill',
			JSON.stringify({ v: 2, order: [], hidden: [], widths: { client: 260, device: 190 } })
		);
		const { cols } = renderMixed();
		expect(cols()).toBe('80px 260px 190px 150px minmax(var(--control-lg), 1fr)');
	});
});

describe('DataTable without a parent of its own height', () => {
	it('the table is capped by the window, so it scrolls instead of growing with its rows', () => {
		const { container } = render(DataTable, {
			props: {
				rows: ROWS,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-cap',
				ariaLabel: 'Тест'
			}
		});
		expect(container.querySelector<HTMLElement>('.mw-table')!.style.maxHeight).toBe('100vh');
	});
});

describe('DataTable selection follows the data', () => {
	const MANY: Item[] = Array.from({ length: 30 }, (_, i) => ({
		id: i + 1,
		name: `Строка ${i + 1}`
	}));
	function renderSelectable(rows: Item[], selected: Set<number>) {
		return render(SelectionHarness, {
			props: {
				rows,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-sel',
				ariaLabel: 'Тест',
				selectable: true,
				selected
			}
		});
	}

	it('a new data set (another filter) drops the selected rows that are no longer there', async () => {
		const view = renderSelectable(MANY.slice(0, 10), new Set([2, 5]));
		expect(screen.getByTestId('selected')).toHaveTextContent('2,5');
		await view.rerender({ rows: MANY.slice(4, 14) });
		expect(screen.getByTestId('selected')).toHaveTextContent('5');
		await view.rerender({ rows: MANY.slice(20, 25) });
		expect(screen.getByTestId('selected').textContent).toBe('');
	});

	it('more rows of the same list (the next page) keep the selection', async () => {
		const view = renderSelectable(MANY.slice(0, 10), new Set([2, 5]));
		await view.rerender({ rows: MANY.slice(0, 20) });
		expect(screen.getByTestId('selected')).toHaveTextContent('2,5');
	});
});

describe('DataTable selection while a bulk action runs', () => {
	function renderLocked(selected: Set<number>) {
		return render(SelectionHarness, {
			props: {
				rows: ROWS,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-lock',
				ariaLabel: 'Тест',
				selectable: true,
				selectionLocked: true,
				selected
			}
		});
	}

	it('the checkboxes are off: a click, Shift+click, Space and «Выбрать все видимые» change nothing', async () => {
		const view = renderLocked(new Set([2]));
		const rows = await bodyRows();
		const boxes = rows.map((r) => within(r).getByRole('checkbox', { name: 'Выбрать строку' }));
		for (const box of boxes) expect(box).toBeDisabled();
		const all = screen.getByRole('checkbox', { name: 'Выбрать все видимые' });
		expect(all).toBeDisabled();
		await userEvent.click(boxes[3]!);
		await userEvent.click(all);
		await userEvent.keyboard('{Shift>}');
		await userEvent.click(within(rows[4]!).getByText('Строка 5'));
		await userEvent.keyboard('{/Shift}');
		const grid = screen.getByRole('grid');
		grid.focus();
		await userEvent.keyboard('{ArrowDown}{ }');
		expect(screen.getByTestId('selected')).toHaveTextContent('2');
		expect(screen.getByTestId('selected').textContent).toBe('2');

		// The action is over: the rows can be picked again.
		await view.rerender({ selectionLocked: false });
		expect(boxes[3]).toBeEnabled();
		await userEvent.click(boxes[3]!);
		expect(screen.getByTestId('selected')).toHaveTextContent('2,4');
	});
});

describe('DataTable asks for more once per rows array', () => {
	const MANY: Item[] = Array.from({ length: 25 }, (_, i) => ({
		id: i + 1,
		name: `Строка ${i + 1}`
	}));
	it('новая выборка начинается сверху только после ответа, обновление сохраняет прокрутку', async () => {
		const view = render(DataTable, {
			props: {
				rows: MANY,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'scroll',
				ariaLabel: 'Тест',
				viewKey: 'номер'
			}
		});
		await bodyRows();
		const grid = screen.getByRole('grid');
		grid.scrollTop = 700;
		await view.rerender({ rows: [...MANY] });
		expect(grid.scrollTop).toBe(700);
		await view.rerender({ viewKey: 'сумма' });
		expect(grid.scrollTop).toBe(700);
		await view.rerender({ loading: true, rows: [...MANY] });
		expect(grid.scrollTop).toBe(700);
		await view.rerender({ loading: false, rows: MANY.toReversed() });
		expect(grid.scrollTop).toBe(0);
		grid.scrollTop = 700;
		await view.rerender({ rows: [...MANY] });
		expect(grid.scrollTop).toBe(700);
	});

	it('ошибка следующей страницы оставляет кнопку повтора', async () => {
		const onendreached = vi.fn();
		const onretry = vi.fn();
		const props = {
			rows: MANY,
			columns: COLUMNS,
			rowId: (r: unknown) => (r as Item).id,
			storageKey: 'test-end',
			ariaLabel: 'Тест',
			onendreached,
			onretry
		};
		const view = render(DataTable, { props });
		await bodyRows();
		const loadError = 'Не удалось загрузить заказы';
		await view.rerender({ loading: true, loadError });
		expect(screen.queryByRole('alert')).toBeNull();
		await view.rerender({ loading: false });
		expect(onendreached).toHaveBeenCalledOnce();
		expect(screen.getByRole('alert')).toHaveTextContent(loadError);
		await userEvent.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(onretry).toHaveBeenCalledOnce();
	});

	it('scrolling does not ask again; a new array may', async () => {
		const onendreached = vi.fn();
		const view = render(DataTable, {
			props: {
				rows: MANY,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-end',
				ariaLabel: 'Тест',
				onendreached
			}
		});
		await bodyRows();
		expect(onendreached).toHaveBeenCalledTimes(1);
		const grid = screen.getByRole('grid', { name: 'Тест' });
		grid.scrollTop = 200;
		grid.dispatchEvent(new Event('scroll'));
		await view.rerender({ rows: MANY });
		await bodyRows();
		expect(onendreached).toHaveBeenCalledTimes(1);
		await view.rerender({ rows: [...MANY] });
		await bodyRows();
		expect(onendreached).toHaveBeenCalledTimes(2);
	});
});

describe('DataTable keeps the first visible row when the row height changes', () => {
	const MANY: Item[] = Array.from({ length: 60 }, (_, i) => ({
		id: i + 1,
		name: `Строка ${i + 1}`
	}));
	afterEach(() => prefs.set({ scale: 'auto', density: 'comfortable' }));

	it('a denser table keeps its place, a looser one too', async () => {
		prefs.set({ scale: 1.1, density: 'comfortable' }); // 35px rows
		render(DataTable, {
			props: {
				rows: MANY,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-keep',
				ariaLabel: 'Тест'
			}
		});
		await bodyRows();
		const grid = screen.getByRole('grid', { name: 'Тест' });
		grid.scrollTop = 35 * 12; // the 13th row is on top
		prefs.set({ scale: 0.9, density: 'compact' }); // 25px rows
		await tick();
		await tick();
		expect(grid.scrollTop).toBe(25 * 12);
		prefs.set({ scale: 1.1, density: 'comfortable' });
		await tick();
		await tick();
		expect(grid.scrollTop).toBe(35 * 12);
	});
});

describe('DataTable column edge', () => {
	const STORED = JSON.stringify({ v: 2, order: ['name'], hidden: [], widths: { name: 200 } });
	function renderWide() {
		localStorage.setItem('mw.table.test-edge', STORED);
		render(DataTable, {
			props: {
				rows: ROWS,
				columns: COLUMNS,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'test-edge',
				ariaLabel: 'Тест'
			}
		});
		return document.querySelector<HTMLElement>('.resize')!;
	}
	const pointer = (target: EventTarget, type: string, clientX: number) =>
		target.dispatchEvent(
			new PointerEvent(type, { button: 0, bubbles: true, cancelable: true, clientX, pointerId: 1 })
		);

	it('a click with a jitter under 4px keeps the stored widths as they were', () => {
		const edge = renderWide();
		pointer(edge, 'pointerdown', 100);
		pointer(window, 'pointermove', 103);
		pointer(window, 'pointerup', 103);
		expect(localStorage.getItem('mw.table.test-edge')).toBe(STORED);
	});

	it('ширина в сохранённом виде не меняет обычный набор колонок', async () => {
		const columns = [...COLUMNS, { ...COLUMNS[0]!, id: 'paid', header: 'Оплачено' }];
		const stored = { v: 2, order: ['name', 'paid'], hidden: ['paid'], widths: { paid: 200 } };
		localStorage.setItem('mw.table.original', JSON.stringify(stored));
		render(DataTable, {
			props: {
				rows: ROWS,
				columns,
				rowId: (r: unknown) => (r as Item).id,
				storageKey: 'view',
				fallbackStorageKey: 'original',
				ariaLabel: 'Тест',
				visibleColumns: ['paid']
			}
		});
		const edge = document.querySelector<HTMLElement>('.resize')!;
		pointer(edge, 'pointerdown', 100);
		pointer(window, 'pointermove', 140);
		pointer(window, 'pointerup', 140);
		await tick();
		expect(screen.getByRole('columnheader', { name: 'Оплачено' })).toBeInTheDocument();
		expect(JSON.parse(localStorage.getItem('mw.table.view')!)).toEqual({
			...stored,
			widths: { paid: 240 }
		});
	});

	it('a drag of 4px or more saves the width', () => {
		const edge = renderWide();
		pointer(edge, 'pointerdown', 100);
		pointer(window, 'pointermove', 140);
		pointer(window, 'pointerup', 140);
		expect(JSON.parse(localStorage.getItem('mw.table.test-edge')!).widths.name).toBe(240);
	});
});

it('обновление соседней строки сохраняет меню, смена суммы без смены версии отменяет команду', async () => {
	const open = vi.fn();
	const props = {
		rows: ROWS.map((row) => ({ ...row, version: 1, paid: 0 })),
		columns: COLUMNS,
		rowId: (r: unknown) => (r as Item).id,
		storageKey: 'orders',
		ariaLabel: 'Заказы',
		contextMenu: () => ({
			section: 'orders' as const,
			fields: {},
			commands: { open: { run: open } }
		})
	};
	const { rerender } = render(DataTable, { props });
	const cell = within((await bodyRows())[1]!).getByText('Строка 2');
	await fireEvent.contextMenu(cell);
	const menu = menuRuntime.current!;
	const changed = (id: number) => props.rows.map((r) => ({ ...r, paid: r.id === id ? 5500 : 0 }));
	await rerender({ ...props, rows: changed(3) });
	expect(menu.valid()).toBe(true);
	await rerender({ ...props, rows: changed(2) });
	expect(menu.valid()).toBe(false);
	await menuRuntime.select(
		menu,
		menu.items.find((i) => i.label === 'Открыть заказ')!
	);
	expect(open).not.toHaveBeenCalled();
});

it('ПКМ выбирает ровно строку под указателем и оставляет галочки и открытый заказ на месте', async () => {
	const contextMenu = vi.fn(() => null);
	const onopen = vi.fn();
	const selected = new Set([1, 2]);
	const props = {
		rows: ROWS,
		columns: COLUMNS,
		rowId: (r: unknown) => (r as Item).id,
		storageKey: 'orders',
		ariaLabel: 'Заказы',
		selectable: true,
		selected,
		activeId: 2,
		onopen,
		contextMenu
	};
	render(DataTable, { props });
	const rows = await bodyRows();
	await fireEvent.contextMenu(within(rows[3]!).getByText('Строка 4'));
	expect(contextMenu).toHaveBeenCalledExactlyOnceWith(ROWS[3], 'name');
	expect(onopen).not.toHaveBeenCalled();
	expect(rows[1]).toHaveAttribute('aria-current', 'true');
	expect(rows.filter((r) => r.getAttribute('aria-selected') === 'true')).toEqual(rows.slice(0, 2));
	const grid = screen.getByRole('grid');
	grid.focus();
	contextMenu.mockClear();
	await fireEvent.contextMenu(grid);
	expect(contextMenu).not.toHaveBeenCalled();
	await fireEvent.keyDown(grid, { key: 'F10', shiftKey: true });
	expect(contextMenu).toHaveBeenCalledExactlyOnceWith(ROWS[1], undefined);
	expect(onopen).not.toHaveBeenCalled();
});
