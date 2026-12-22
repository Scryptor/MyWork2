import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { beforeEach, expect, it, vi } from 'vitest';
import type { OrderFinance as Finance } from '$api/OrderFinance';
import type { OrderReport } from '$api/OrderReport';
import { ApiError } from '#lib/api/client.js';
import OrderFinance from './OrderFinance.svelte';

const api = vi.hoisted(() => ({ previewOrderFinance: vi.fn(), saveOrderFinance: vi.fn() }));
vi.mock('#lib/api/reports.js', () => api);
vi.mock('#lib/api/masters.js', () => ({
	listMasters: vi.fn().mockResolvedValue([{ display_name: 'Олег' }, { display_name: 'Олег' }])
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { points: [] } }));
const today = '2026-11-25';
const query = { from: '2026-11-01', to: today };
const finance: Finance = {
	expenses: 0,
	workshop: 50000,
	paid: 50000,
	categories: ['Доставка'],
	history: { version: 2, rules: [], reserves: [] },
	periods: [
		{
			...query,
			mode: 'orders',
			expenses: 0,
			profit: 100000,
			after_expenses: 100000,
			paid: 50000,
			workshop: 50000,
			reserves: [],
			payouts: [{ name: 'Олег', bps: 5000, amount: 50000 }],
			costs: [{ category: 'Доставка', amount: 12500, included: false }]
		}
	]
};
const preview = { finance: { ...finance, expenses: 12500, workshop: 37500 } };
const props = () => ({
	finance,
	query,
	today,
	onpreview: vi.fn(),
	oneditstate: vi.fn(),
	onreload: vi.fn()
});
async function open() {
	const callbacks = props();
	const view = render(OrderFinance, callbacks, { wrapper: Tooltip.Provider });
	const toggle = screen.getByRole('button', { name: /Итог за период/ });
	await fireEvent.click(toggle);
	return { callbacks, view, toggle };
}
beforeEach(() => {
	localStorage.clear();
	vi.clearAllMocks();
	api.previewOrderFinance.mockResolvedValue(preview);
	api.saveOrderFinance.mockResolvedValue({ version: 3, rules: [], reserves: [] });
});

it('расходы видны до сохранения, прошлую дату подтверждают отдельно', async () => {
	const { callbacks, toggle } = await open();
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Доставка' }));
	await waitFor(() => expect(toggle).toHaveTextContent('375 ₽'));
	expect(api.previewOrderFinance).toHaveBeenLastCalledWith(
		query,
		{
			history: {
				version: 2,
				reserves: [],
				rules: [{ start: query.from, mode: 'orders', participants: [], categories: ['Доставка'] }]
			},
			confirm_past: false
		},
		expect.any(AbortSignal)
	);
	expect(callbacks.oneditstate).toHaveBeenLastCalledWith(true, false);
	expect(api.saveOrderFinance).not.toHaveBeenCalled();
	const save = screen.getByRole('button', { name: 'Сохранить расчёт' });
	expect(save).toBeDisabled();
	await fireEvent.click(screen.getByRole('checkbox', { name: /Подтверждаю пересчёт/ }));
	const saving = Promise.withResolvers<Finance['history']>();
	api.saveOrderFinance.mockReturnValueOnce(saving.promise);
	await fireEvent.click(save);
	expect(callbacks.oneditstate).toHaveBeenLastCalledWith(true, true);
	const history = { version: 3, rules: [], reserves: [] };
	saving.resolve(history);
	await waitFor(() =>
		expect(callbacks.onreload).toHaveBeenCalledWith({
			...preview,
			finance: { ...preview.finance, history }
		})
	);
	expect(callbacks.oneditstate).toHaveBeenLastCalledWith(false, false);
	expect(api.saveOrderFinance).toHaveBeenCalledWith(
		expect.objectContaining({ confirm_past: true })
	);
});

it('повторное чтение с тем же черновиком сохраняет подтверждение, правка требует его снова', async () => {
	const { callbacks, view } = await open();
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Доставка' }));
	const confirm = screen.getByRole('checkbox', { name: /Подтверждаю пересчёт/ });
	await fireEvent.click(confirm);
	await view.rerender({ ...callbacks, finance: structuredClone(finance) });
	expect(confirm).toBeChecked();
	const save = screen.getByRole('button', { name: 'Сохранить расчёт' });
	await waitFor(() => expect(save).toBeEnabled());
	await fireEvent.click(screen.getByRole('button', { name: 'Добавить резерв' }));
	expect(confirm).not.toBeChecked();
	expect(save).toBeDisabled();
});

it('при смене правила отмечает, что список резервов относится ко всему периоду', async () => {
	const first = finance.periods[0]!;
	const split = {
		...finance,
		periods: [
			{ ...first, to: '2026-11-24' },
			{ ...first, from: today }
		]
	};
	render(OrderFinance, { ...props(), finance: split }, { wrapper: Tooltip.Provider });
	await fireEvent.click(screen.getByRole('button', { name: /Итог за период/ }));
	expect(screen.getByRole('heading', { name: 'Резервы за весь период' })).toBeVisible();
});

it('отмена прерывает предпросмотр, запоздалый ответ не меняет итог', async () => {
	const delayed = Promise.withResolvers<OrderReport>();
	api.previewOrderFinance.mockReturnValueOnce(delayed.promise);
	const { callbacks, toggle } = await open();
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Доставка' }));
	await waitFor(() => expect(api.previewOrderFinance).toHaveBeenCalledOnce());
	const signal = api.previewOrderFinance.mock.calls[0]![2] as AbortSignal;
	await fireEvent.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(signal.aborted).toBe(true);
	delayed.resolve(preview as OrderReport);
	await delayed.promise;
	expect(toggle).toHaveTextContent('500 ₽');
	expect(callbacks.oneditstate).toHaveBeenLastCalledWith(false, false);
	expect(api.saveOrderFinance).not.toHaveBeenCalled();
});

it('не даёт сохранить неполные данные и больше 100 %, сохраняет раскрытие', async () => {
	const { view } = await open();
	await fireEvent.click(screen.getByRole('radio', { name: 'По долям' }));
	const save = screen.getByRole('button', { name: 'Сохранить расчёт' });
	expect(save).toBeDisabled();
	await fireEvent.input(screen.getByRole('combobox', { name: 'Участник 1' }), {
		target: { value: 'Олег' }
	});
	await fireEvent.input(screen.getByLabelText('Доля 1'), { target: { value: '60,01' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Добавить участника' }));
	await fireEvent.input(screen.getByRole('combobox', { name: 'Участник 2' }), {
		target: { value: 'Ева' }
	});
	await fireEvent.input(screen.getByLabelText('Доля 2'), { target: { value: '40' } });
	expect(screen.getByText(/Сумма долей не может превышать/)).toBeVisible();
	expect(save).toBeDisabled();
	view.unmount();
	render(OrderFinance, props(), { wrapper: Tooltip.Provider });
	expect(screen.getByRole('button', { name: /Итог за период/ })).toHaveAttribute(
		'aria-expanded',
		'true'
	);
	expect(screen.getByRole('radio', { name: 'По заказам' })).toBeChecked();
});

it('из истории можно открыть правило, начавшееся до периода, без потери действующих сумм', async () => {
	const saved = {
		...finance,
		history: {
			version: 3,
			rules: [{ start: '2026-10-01', mode: 'orders' as const, participants: [], categories: [] }],
			reserves: []
		}
	};
	render(OrderFinance, { ...props(), finance: saved }, { wrapper: Tooltip.Provider });
	await fireEvent.click(screen.getByRole('button', { name: /Итог за период/ }));
	await fireEvent.click(screen.getByText(/История правил/));
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить' }));
	expect(screen.getByText('Доставка')).toBeVisible();
	expect(screen.getByText('Олег')).toBeVisible();
	expect(api.saveOrderFinance).not.toHaveBeenCalled();
});

it('поля резерва можно свернуть без удаления и изменения суммы', async () => {
	const saved = {
		...finance,
		history: {
			version: 4,
			rules: [],
			reserves: [{ day: today, name: 'Аренда', amount: 5000, point_id: 0 }]
		}
	};
	render(OrderFinance, { ...props(), finance: saved }, { wrapper: Tooltip.Provider });
	await fireEvent.click(screen.getByRole('button', { name: /Итог за период/ }));
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить резерв «Аренда»' }));
	expect(screen.getByLabelText('Сумма резерва')).toBeVisible();
	await fireEvent.click(screen.getByRole('button', { name: 'Свернуть поля резерва' }));
	expect(screen.queryByLabelText('Сумма резерва')).toBeNull();
	expect(screen.getByText('Аренда')).toBeVisible();
	expect(api.previewOrderFinance).not.toHaveBeenCalled();
	expect(api.saveOrderFinance).not.toHaveBeenCalled();
});

it('фоновое обновление без изменения правил сохраняет открытые поля резерва', async () => {
	const saved = {
		...finance,
		history: {
			version: 3,
			rules: [],
			reserves: [{ day: today, name: 'Аренда', amount: 5000, point_id: 0 }]
		}
	};
	const callbacks = props();
	const view = render(
		OrderFinance,
		{ ...callbacks, finance: saved },
		{ wrapper: Tooltip.Provider }
	);
	await fireEvent.click(screen.getByRole('button', { name: /Итог за период/ }));
	await fireEvent.click(screen.getByRole('button', { name: 'Изменить резерв «Аренда»' }));
	await view.rerender({ ...callbacks, finance: structuredClone(saved) });
	expect(screen.getByLabelText('Сумма резерва')).toBeVisible();
});

it('при ручном вводе даты загружает действовавшее правило после неполной даты', async () => {
	const saved = {
		...finance,
		history: {
			version: 3,
			rules: [
				{
					start: '2026-11-01',
					mode: 'orders' as const,
					participants: [],
					categories: ['Доставка']
				},
				{ start: '2026-11-20', mode: 'orders' as const, participants: [], categories: [] }
			],
			reserves: []
		}
	};
	render(OrderFinance, { ...props(), finance: saved }, { wrapper: Tooltip.Provider });
	await fireEvent.click(screen.getByRole('button', { name: /Итог за период/ }));
	const input = screen.getByLabelText('Применять с');
	await fireEvent.focus(input);
	await fireEvent.input(input, { target: { value: '10.11.20' } });
	await fireEvent.input(input, { target: { value: '10.11.2026' } });
	await fireEvent.blur(input);
	expect(screen.getByRole('checkbox', { name: 'Доставка' })).toBeChecked();
	expect(screen.queryByRole('button', { name: 'Сохранить расчёт' })).toBeNull();
});

it('подсказывает одинаковое имя только один раз', async () => {
	await open();
	await fireEvent.click(screen.getByRole('radio', { name: 'По долям' }));
	await fireEvent.click(screen.getByRole('combobox', { name: 'Участник 1' }));
	expect(await screen.findAllByRole('option', { name: 'Олег' })).toHaveLength(1);
});

it('ошибка ввода доли объясняет точность процента', async () => {
	await open();
	await fireEvent.click(screen.getByRole('radio', { name: 'По долям' }));
	const share = screen.getByLabelText('Доля 1');
	await fireEvent.focus(share);
	await fireEvent.input(share, { target: { value: '33,333' } });
	await fireEvent.blur(share);
	expect(screen.getByText(/двух знаков после запятой.*33,33/)).toBeVisible();
});

it('отмена сбрасывает неверный текст даты вместе с ошибкой', async () => {
	await open();
	const input = screen.getByLabelText('Применять с');
	await fireEvent.focus(input);
	await fireEvent.input(input, { target: { value: '32.11.2026' } });
	await fireEvent.blur(input);
	expect(input).toHaveAttribute('aria-invalid', 'true');
	await fireEvent.click(screen.getByRole('button', { name: 'Отменить' }));
	const restored = screen.getByLabelText('Применять с');
	expect(restored).toHaveValue('01.11.2026');
	expect(restored).not.toHaveAttribute('aria-invalid', 'true');
	expect(screen.queryByRole('button', { name: 'Сохранить расчёт' })).toBeNull();
});

it('устаревшую версию предлагает перечитать без перезаписи', async () => {
	api.previewOrderFinance.mockRejectedValueOnce(
		new ApiError(409, 'conflict', 'Версия изменилась', null)
	);
	const { callbacks } = await open();
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Доставка' }));
	const reload = await screen.findByRole('button', { name: 'Обновить отчёт' });
	expect(screen.getByRole('button', { name: 'Сохранить расчёт' })).toBeDisabled();
	await fireEvent.click(reload);
	expect(callbacks.onreload).toHaveBeenCalledOnce();
	expect(api.saveOrderFinance).not.toHaveBeenCalled();
});
