import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { DiagnosticComparison } from '$api/DiagnosticComparison';
import * as api from '#lib/api/diagnostics.js';
import { downloadBlob } from '#lib/platform/download.js';
import { comparison, receipt, report, series } from './examples.test-helper.js';
import ReportView from './ReportView.svelte';

vi.mock('#lib/api/diagnostics.js', () => ({
	compareDiagnostics: vi.fn(),
	diagnosticSeries: vi.fn(),
	diagnosticOriginal: vi.fn()
}));
vi.mock('#lib/platform/download.js', () => ({ downloadBlob: vi.fn() }));

beforeAll(() => {
	Element.prototype.scrollIntoView ??= () => {};
	Element.prototype.hasPointerCapture ??= () => false;
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
	return () => vi.unstubAllGlobals();
});
beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(api.compareDiagnostics).mockResolvedValue(comparison());
	vi.mocked(api.diagnosticSeries).mockImplementation(async (id, channel) =>
		series(id === 3 ? 74 : 96, channel)
	);
});
const accepted = [receipt(1, 1050), receipt(2, 1050), receipt(4, 1051)];
const button = (name: string) => screen.getByRole('button', { name });
const choose = async (id: number, position = id) => {
	const combo = screen.getByRole('combobox', { name: 'Сравнить с отчётом' });
	combo.focus();
	await userEvent.keyboard('{Enter}{Home}' + '{ArrowDown}'.repeat(position) + '{Enter}');
	expect(combo).toHaveTextContent(new RegExp('№ ' + id + '$'));
};

it('отмечает имитацию, отсутствие серийного номера и остановку защиты до раскрытия сведений', async () => {
	const snapshot = report();
	snapshot.receipt.summary!.protected = true;
	snapshot.run = 'Остановлено при потере датчика';
	render(ReportView, { report: snapshot, orderId: null, accepted: [] });
	expect(screen.getByText('Orion N15')).toBeVisible();
	expect(screen.getByText('Серийный номер не указан')).toBeVisible();
	expect(screen.getByText('Демонстрационные данные')).toBeVisible();
	expect(screen.getByText('Сработала защита')).toBeVisible();
	expect(screen.getByText(snapshot.run)).toBeVisible();
	expect(screen.getByText(snapshot.note)).toBeVisible();
	expect(screen.queryByText('TEST-DEVICE')).toBeNull();
	await userEvent.click(button('Устройства и драйверы'));
	expect(screen.getByText('Нет драйвера')).toBeVisible();
	expect(screen.getByText('28')).toBeVisible();
	await userEvent.click(button('Исходные значения'));
	expect(screen.getByText('TEST-DEVICE')).toBeVisible();
});

it('даёт открыть одну клавиатуру без датчиков, отличает пропуск от последнего подтверждённого итога', async () => {
	const snapshot = report();
	snapshot.channels = [];
	snapshot.receipt.summary!.channels = 0;
	render(ReportView, { report: snapshot, orderId: null, accepted: [] });
	expect(screen.queryByRole('img')).toBeNull();
	expect(screen.queryByRole('combobox')).toBeNull();
	expect(screen.queryByText('Enter, F13')).toBeNull();
	await userEvent.click(button('Проверки и попытки'));
	expect(screen.getByText('Enter, F13')).toBeVisible();
	expect(screen.getByText('Последний подтверждённый результат').closest('li')).toHaveTextContent(
		'Не работает'
	);
	expect(screen.getByText('Последняя попытка').closest('li')).toHaveTextContent('Пропущено');
	expect(api.diagnosticSeries).not.toHaveBeenCalled();
});

it('выводит общую шкалу, оба пика и числовой результат, не придумывает разницу для отсутствующего датчика', async () => {
	render(ReportView, { report: report(), orderId: 1050, accepted });
	await choose(1);
	expect(await screen.findByText('−22 °C')).toBeVisible();
	expect(screen.getByText('Нет показаний второго датчика')).toBeVisible();
	expect(api.compareDiagnostics).toHaveBeenCalledWith(1, 3, 1050, expect.any(AbortSignal));
	expect(await screen.findByRole('img', { name: /Температура процессора/ })).toBeVisible();
	expect(screen.getByText('Нагрузка', { exact: false })).toBeVisible();
	expect(screen.getAllByText(/не завершена/i).length).toBeGreaterThan(0);
	await userEvent.click(button('Точные значения'));
	const exact = screen.getByRole('region', { name: 'Точные значения' });
	expect(within(exact).getAllByText('Пропуск').length).toBe(2);
	expect(within(exact).getByText('96 °C')).toBeVisible();
	expect(within(exact).getByText('74 °C')).toBeVisible();
	await userEvent.click(button('Изменения в проверках'));
	expect(screen.getByText('Нет нового результата')).toBeVisible();
});

it('показывает каждый датчик под собственным именем, если измерялись разные температуры', async () => {
	const old = series(96);
	const fresh = series(74);
	Object.assign(old.channel, { metric: 'package', label: 'CPU Package', source: 'Источник A' });
	Object.assign(fresh.channel, { metric: 'tdie', label: 'CPU Tdie', source: 'Источник B' });
	const reason = 'Измерялись разные величины';
	vi.mocked(api.compareDiagnostics).mockResolvedValue({
		...comparison(),
		metrics: [{ before: old.channel, after: fresh.channel, delta: null, reason }]
	});
	vi.mocked(api.diagnosticSeries).mockImplementation(async (id) => (id === 1 ? old : fresh));
	render(ReportView, { report: report(), orderId: 1050, accepted });
	await choose(1);
	await screen.findByText('Пиковые значения');
	await waitFor(() => expect(screen.getAllByRole('img')).toHaveLength(2));
	expect(screen.getByRole('img', { name: /CPU Package/ })).toBeVisible();
	expect(screen.getByRole('img', { name: /CPU Tdie/ })).toBeVisible();
	expect(screen.getAllByText(reason)).toHaveLength(2);
	const label = screen.getByRole('button', { name: /CPU Package/ });
	expect(label).toHaveTextContent('CPU Tdie');
	expect(label.parentElement).toHaveTextContent(/96 °C.*74 °C/);
	expect(screen.queryByText('−22 °C')).toBeNull();
});

it('при смене источника одной величины обе легенды уточняют датчик', async () => {
	const old = series(96);
	const fresh = series(74);
	old.channel.source = 'Датчик A';
	fresh.channel.source = 'Датчик B';
	vi.mocked(api.compareDiagnostics).mockResolvedValue({
		...comparison(),
		metrics: [{ before: old.channel, after: fresh.channel, delta: null, reason: 'Другой источник' }]
	});
	vi.mocked(api.diagnosticSeries).mockImplementation(async (id) => (id === 1 ? old : fresh));
	render(ReportView, { report: report(), orderId: 1050, accepted });
	await choose(1);
	await screen.findByText('Пиковые значения');
	await waitFor(() => expect(screen.getAllByRole('img')).toHaveLength(1));
	expect(screen.getAllByText('96 °C')[0]!.parentElement).toHaveTextContent(/Исходный.*Датчик A/);
	expect(screen.getAllByText('74 °C')[0]!.parentElement).toHaveTextContent(/Текущий.*Датчик B/);
});

it.each([
	[8_000_000_000, 8_010_000_000, /^8,0050?e\+9$/],
	[1.2, 1.201, '1,20025']
] as const)('при малом изменении от %s до %s деления сохраняют шаг', async (low, high, middle) => {
	const data = series(high);
	data.points[0]!.value = low;
	data.channel.min = low;
	vi.mocked(api.diagnosticSeries).mockResolvedValue(data);
	render(ReportView, { report: report(), orderId: null, accepted: [] });
	await screen.findByRole('img');
	expect(screen.getByText(middle)).toBeVisible();
});

it('при расхождении предупреждает до сравнения, подтверждение действует только на выбранную пару', async () => {
	vi.mocked(api.compareDiagnostics).mockResolvedValue({
		...comparison(),
		issues: ['Серийный номер изменился'],
		needs_confirmation: true
	});
	render(ReportView, { report: report(), orderId: 1050, accepted });
	await choose(1);
	expect(await screen.findByText('Серийный номер изменился')).toBeVisible();
	expect(screen.queryByText('−22 °C')).toBeNull();
	await userEvent.click(
		screen.getByRole('checkbox', { name: 'Показать сравнение с учётом расхождений' })
	);
	expect(await screen.findByText('−22 °C')).toBeVisible();
	await choose(2);
	expect(
		await screen.findByRole('checkbox', { name: 'Показать сравнение с учётом расхождений' })
	).not.toBeChecked();
});

it('отмена и поздний ответ первой пары не меняют текущий выбор и очищаются при переходе в другой заказ', async () => {
	let resolve!: (value: DiagnosticComparison) => void;
	vi.mocked(api.compareDiagnostics).mockReturnValueOnce(
		new Promise((done) => {
			resolve = done;
		})
	);
	vi.mocked(api.compareDiagnostics).mockResolvedValueOnce({
		...comparison(2),
		metrics: [{ ...comparison().metrics[0]!, delta: -18 }]
	});
	const view = render(ReportView, { report: report(), orderId: 1050, accepted });
	await choose(1);
	await choose(2);
	expect(await screen.findByText('−18 °C')).toBeVisible();
	expect(vi.mocked(api.compareDiagnostics).mock.calls[0]![3]?.aborted).toBe(true);
	resolve(comparison());
	await tick();
	expect(screen.queryByText('−22 °C')).toBeNull();
	await view.rerender({ orderId: 1051 });
	await waitFor(() => expect(screen.queryByText('−18 °C')).toBeNull());
	expect(api.compareDiagnostics).toHaveBeenCalledTimes(2);
	await choose(4, 1);
	expect(api.compareDiagnostics).toHaveBeenLastCalledWith(4, 3, 1051, expect.any(AbortSignal));
});

it('после сбоя позволяет повторить запрос и сохранить оригинал через штатную загрузку', async () => {
	vi.mocked(api.diagnosticSeries).mockRejectedValueOnce(new Error());
	const blob = new Blob(['mwdiag']);
	vi.mocked(api.diagnosticOriginal).mockResolvedValue({ blob, filename: 'Диагностика-3.mwdiag' });
	render(ReportView, { report: report(), orderId: null, accepted: [] });
	await userEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
	expect(await screen.findByRole('img', { name: /Температура процессора/ })).toBeVisible();
	await userEvent.click(button('Сохранить .mwdiag'));
	await waitFor(() => expect(downloadBlob).toHaveBeenCalledWith('Диагностика-3.mwdiag', blob));
});

it('сводка выборочного осмотра не дублирует причину остановки и не выводит сотни строк до раскрытия', async () => {
	const snapshot = report();
	snapshot.run = 'Прерван';
	snapshot.highlights = [
		{ label: 'Прогон', value: snapshot.run, tone: 'warning' },
		...Array.from({ length: 400 }, (_, i) => ({
			label: 'Узел ' + i,
			value: 'Нужен драйвер',
			tone: 'problem' as const
		}))
	];
	render(ReportView, { report: snapshot, orderId: null, accepted: [] });
	expect(screen.getByText('Выборочный осмотр')).toBeVisible();
	expect(screen.getAllByText('Прерван')).toHaveLength(1);
	expect(screen.getAllByText('Нужен драйвер')).toHaveLength(4);
	expect(screen.queryByText('Узел 399')).toBeNull();
	await userEvent.click(button('Остальные замечания'));
	const query = screen.getByRole('searchbox', { name: 'Поиск по разделу' });
	await userEvent.type(query, 'узел 399');
	expect(screen.getByText('Узел 399')).toBeVisible();
});

it('по отдельности выводит устройства с назначенным драйвером, без драйвера и без сведений', async () => {
	const snapshot = report();
	const device = snapshot.devices[0]!;
	snapshot.devices.push(
		{
			...device,
			number: 2,
			has_driver: true,
			name: 'Тестовая карта',
			problem_code: 0,
			status: 'Драйвер 3',
			details: []
		},
		{
			...device,
			number: 3,
			name: 'Узел без сведений',
			problem_code: null,
			status: 'Не проверено',
			details: []
		}
	);
	render(ReportView, { report: snapshot, orderId: null, accepted: [] });
	await userEvent.click(button('Устройства и драйверы'));
	const list = screen.getByRole('combobox', { name: 'Драйверы' });
	list.focus();
	await userEvent.keyboard('{Enter}{Home}{ArrowDown}{Enter}');
	expect(list).toHaveTextContent('Нет драйвера · 1');
	expect(screen.getByText(/Адаптер Bluetooth/)).toBeVisible();
	expect(screen.queryByText(/Узел без сведений/)).toBeNull();
	expect(screen.queryByText(/Тестовая карта/)).toBeNull();
	list.focus();
	await userEvent.keyboard('{Enter}{ArrowDown}{Enter}');
	expect(list).toHaveTextContent('Назначен драйвер · 1');
	expect(screen.getByText(/Тестовая карта/)).toBeVisible();
	expect(screen.queryByText(/Адаптер Bluetooth/)).toBeNull();
	list.focus();
	await userEvent.keyboard('{Enter}{End}{Enter}');
	expect(list).toHaveTextContent('Нет сведений · 1');
	expect(screen.getByText(/Узел без сведений/)).toBeVisible();
});

it('на точном отсчёте курсор показывает пропуск, после смены датчика загружает его собственную серию', async () => {
	const snapshot = report();
	snapshot.channels.push({ ...snapshot.channels[0]!, index: 1, label: 'Напряжение', unit: 'В' });
	vi.mocked(api.diagnosticSeries).mockImplementation(async (_id, index) => ({
		...series(),
		channel: snapshot.channels[index]!
	}));
	render(ReportView, { report: snapshot, orderId: null, accepted: [] });
	const slider = await screen.findByRole('slider', { name: 'Время на графике' });
	slider.focus();
	await userEvent.keyboard('{ArrowRight}');
	expect(slider).toHaveAttribute('aria-valuetext', '00:01');
	expect(screen.getByText('Пропуск')).toBeVisible();
	const menu = screen.getByRole('combobox', { name: 'Показания датчиков' });
	menu.focus();
	await userEvent.keyboard('{Enter}{End}{Enter}');
	expect(await screen.findByRole('img', { name: /Напряжение, В/ })).toBeVisible();
	expect(api.diagnosticSeries).toHaveBeenLastCalledWith(3, 1, expect.any(AbortSignal));
	expect(screen.queryByText('Пропуск')).toBeNull();
});
