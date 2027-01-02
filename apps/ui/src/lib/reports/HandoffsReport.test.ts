import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { menuCommand } from './menu.test-helper.js';
import { tick } from 'svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { HandoffReport } from '$api/HandoffReport';
import type { HandoffPage } from '$api/HandoffPage';
import HandoffsReport from './HandoffsReportHarness.test-helper.svelte';
import type { ReportView } from './view.js';

const api = vi.hoisted(() => ({ handoffReport: vi.fn(), handoffDetails: vi.fn() }));
vi.mock('#lib/api/reports.js', () => api);
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));

const summary: HandoffReport = {
	received: 6,
	issued: 5,
	rows: [
		{ person: { user_id: 3, name: 'Яна' }, received: 0, issued: 3 },
		{ person: { user_id: 2, name: 'Антон' }, received: 3, issued: 1 },
		{ person: { user_id: 1, name: 'Антон' }, received: 3, issued: 1 }
	]
};
function page(device: string, total: number): HandoffPage {
	return {
		total,
		items: [{ id: 15, kind: 'intake', order_id: 21, at: '2026-12-01T14:35:00', device }]
	};
}
const view: ReportView = {
	tab: 'handoffs',
	period: 'month',
	from: null,
	to: null,
	groupBy: 'master'
};
function show(initial: ReportView = view) {
	const onchange = vi.fn();
	const onorder = vi.fn();
	const result = render(HandoffsReport, {
		view: initial,
		revision: 0,
		today: '2026-12-12',
		onorder,
		onchange
	});
	const next = () => onchange.mock.calls.at(-1)![0](initial) as ReportView;
	return { ...result, next, onorder, onchange };
}

beforeEach(() => {
	api.handoffReport.mockReset().mockResolvedValue(summary);
	api.handoffDetails.mockReset().mockResolvedValue(page('Часы', 4));
});

it('позволяет отдельно скопировать устройство, действие и номер из расшифровки', async () => {
	userEvent.setup();
	show();
	const row = within(await screen.findByRole('button', { name: /Часы.*Приём.*№ 21/ }));
	for (const value of ['Часы', 'Приём', '№ 21']) {
		const copy = await menuCommand(row.getByText(value), 'Скопировать значение ячейки');
		await copy();
		expect(await navigator.clipboard.readText()).toBe(value);
	}
});

it('по умолчанию сортирует по числу приёмов, имени и номеру, показывает итоги и различает тёзок', async () => {
	const { next, rerender, onorder } = show();
	const team = within(await screen.findByRole('table', { name: 'Сотрудники' }));
	expect(
		team
			.getAllByRole('rowheader')
			.map((el) => el.querySelector('button')?.getAttribute('aria-label'))
	).toEqual(['Антон № 1', 'Антон № 2', 'Яна', undefined]);
	expect(team.getByRole('button', { name: 'Антон № 1' })).toHaveAttribute('aria-pressed', 'true');
	expect(
		within(team.getByRole('row', { name: /Итого/ }))
			.getAllByRole('cell')
			.map((el) => el.textContent)
	).toEqual(['6', '5']);
	expect(screen.getByRole('radio', { name: 'Все 4' })).toBeChecked();
	const row = await screen.findByRole('button', { name: /Часы.*Приём.*№ 21/ });
	await fireEvent.click(row);
	expect(onorder).toHaveBeenCalledWith(21, [21]);
	expect(row).toHaveFocus();
	await fireEvent.click(team.getByRole('button', { name: 'Выдал' }));
	await rerender({ view: next() });
	expect(team.getAllByRole('rowheader')[0]).toHaveTextContent('Яна');
	expect(team.getByRole('button', { name: 'Антон № 1' })).toHaveAttribute('aria-pressed', 'true');
	expect(api.handoffReport).toHaveBeenCalledTimes(1);
});

it('выбирает страницу по пять операций и сбрасывает её при смене стороны', async () => {
	api.handoffReport.mockResolvedValue({ ...summary, rows: [{ ...summary.rows[2]!, received: 5 }] });
	api.handoffDetails
		.mockResolvedValueOnce(page('Телефон', 6))
		.mockResolvedValueOnce(page('Планшет', 6))
		.mockResolvedValueOnce(page('Аппарат', 1));
	const { next, rerender } = show({ ...view, person: '1', handoffPage: 2 });
	await screen.findByText('6–6 из 6');
	expect(api.handoffDetails).toHaveBeenCalledWith(
		{ from: '2026-12-01', to: '2026-12-12', person: '1', limit: 5, offset: 5 },
		expect.any(AbortSignal)
	);
	await fireEvent.click(screen.getByRole('button', { name: 'Предыдущая страница' }));
	await rerender({ view: next() });
	await screen.findByText('Планшет');
	expect(api.handoffDetails).toHaveBeenLastCalledWith(
		expect.objectContaining({ offset: 0 }),
		expect.any(AbortSignal)
	);
	await fireEvent.click(screen.getByRole('radio', { name: 'Выдача 1' }));
	const changed = next();
	expect(changed.handoffPage).toBeUndefined();
	await rerender({ view: changed });
	expect(await screen.findByText('Аппарат')).toBeVisible();
	expect(api.handoffDetails).toHaveBeenLastCalledWith(
		expect.objectContaining({ side: 'issue', offset: 0 }),
		expect.any(AbortSignal)
	);
	expect(api.handoffReport).toHaveBeenCalledTimes(1);
});

it('сразу скрывает предыдущие операции и игнорирует запоздалый ответ', async () => {
	const first = Promise.withResolvers<HandoffPage>();
	const second = Promise.withResolvers<HandoffPage>();
	api.handoffDetails
		.mockResolvedValueOnce(page('Первый', 4))
		.mockReturnValueOnce(first.promise)
		.mockReturnValueOnce(second.promise);
	const { rerender } = show();
	await screen.findByText('Первый');
	await rerender({ view: { ...view, person: '2' } });
	expect(screen.queryByText('Первый')).toBeNull();
	const signal = api.handoffDetails.mock.calls[1]![1] as AbortSignal;
	await rerender({ view: { ...view, person: '3' } });
	expect(signal.aborted).toBe(true);
	second.resolve(page('Новый', 3));
	await screen.findByText('Новый');
	first.resolve(page('Старый', 4));
	await tick();
	expect(screen.queryByText('Старый')).toBeNull();
});

it('обновляет итоги после отмены на другом рабочем месте и возвращается на последнюю страницу', async () => {
	const row = summary.rows[2]!;
	api.handoffReport
		.mockResolvedValueOnce({ rows: [{ ...row, received: 5 }], received: 5, issued: 1 })
		.mockResolvedValueOnce({ rows: [{ ...row, received: 5, issued: 0 }], received: 5, issued: 0 });
	api.handoffDetails
		.mockResolvedValueOnce({ items: [], total: 5 })
		.mockResolvedValueOnce(page('Аппарат', 5));
	const { next, rerender, onchange } = show({ ...view, person: '1', handoffPage: 2 });
	await waitFor(() => expect(onchange).toHaveBeenCalled());
	expect(next().handoffPage).toBeUndefined();
	await rerender({ view: next() });
	expect(await screen.findByText('Аппарат')).toBeVisible();
	expect(screen.getByRole('radio', { name: 'Все 5' })).toBeChecked();
	expect(api.handoffReport).toHaveBeenCalledTimes(2);
});

it('для пустого периода очищает выбор и не запрашивает операции', async () => {
	api.handoffReport.mockResolvedValue({ received: 0, issued: 0, rows: [] });
	const { next } = show({ ...view, person: '3', handoffPage: 2 });
	await screen.findByText('За этот период приёмов и выдач нет');
	expect(next().person).toBeUndefined();
	expect(next().handoffPage).toBeUndefined();
	expect(api.handoffDetails).not.toHaveBeenCalled();
});

it('позволяет повторить запрос операций после ошибки', async () => {
	api.handoffDetails.mockRejectedValueOnce(new Error('Ошибка сети'));
	show();
	await fireEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
	expect(await screen.findByText('Часы')).toBeVisible();
});

it('после закрытия панели обновляет итоги и строку с тем же номером операции, не теряя фокус', async () => {
	const changed = Promise.withResolvers<HandoffPage>();
	api.handoffDetails
		.mockResolvedValueOnce(page('До правки', 4))
		.mockReturnValueOnce(changed.promise);
	const { rerender } = show({ ...view, person: '1' });
	const row = await screen.findByRole('button', { name: /До правки/ });
	await fireEvent.click(row);
	await rerender({ revision: 1 });
	expect(row).toHaveFocus();
	changed.resolve(page('После правки', 4));
	expect(await screen.findByRole('button', { name: /После правки/ })).toHaveFocus();
	expect(api.handoffReport).toHaveBeenCalledTimes(2);
});

it('при обновлении с другого места сначала получает итоги, затем актуальную страницу без повторного запроса итогов', async () => {
	const received = Promise.withResolvers<HandoffReport>();
	api.handoffReport.mockResolvedValueOnce(summary).mockReturnValueOnce(received.promise);
	api.handoffDetails
		.mockResolvedValueOnce(page('Старое устройство', 4))
		.mockResolvedValueOnce(page('Новое устройство', 5));
	const { rerender } = show({ ...view, person: '1' });
	await screen.findByText('Старое устройство');
	await rerender({ revision: 1 });
	expect(api.handoffDetails).toHaveBeenCalledTimes(1);
	received.resolve({ received: 7, issued: 5, rows: [{ ...summary.rows[2]!, received: 4 }] });
	await screen.findByText('Новое устройство');
	expect(api.handoffReport).toHaveBeenCalledTimes(2);
	expect(api.handoffDetails).toHaveBeenCalledTimes(2);
});
