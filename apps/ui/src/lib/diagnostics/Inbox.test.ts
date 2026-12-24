import { render, screen, waitFor, within, fireEvent } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import type { DiagnosticCandidate } from '$api/DiagnosticCandidate';
import type { DiagnosticPage } from '$api/DiagnosticPage';
import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
import type { DiagnosticTarget } from '$api/DiagnosticTarget';
import { ApiError } from '#lib/api/client.js';
import * as api from '#lib/api/diagnostics.js';
import { app } from '#lib/app/context.svelte.js';
import { resetSession } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { receipt, report } from './examples.test-helper.js';
import { inbox, openDiagnostics } from './inbox.svelte.js';
import Inbox from './Inbox.svelte';
import OrderDiagnostics from './OrderDiagnostics.svelte';
import Indicator from './Indicator.svelte';

vi.mock('#lib/api/diagnostics.js', () => ({
	listDiagnostics: vi.fn(),
	importDiagnostic: vi.fn(),
	diagnosticView: vi.fn(),
	diagnosticTarget: vi.fn(),
	decideDiagnostic: vi.fn(),
	diagnosticSeries: vi.fn(),
	diagnosticOriginal: vi.fn(),
	compareDiagnostics: vi.fn()
}));

const card = (id: number): DiagnosticCandidate => ({
	id,
	version: id === 1050 ? 10 : 4,
	model: 'N15',
	brand: 'Orion',
	device_type: 'Ноутбук',
	serial: 'TEST-' + id
});
const target = (row: DiagnosticReceipt, id: number | null = 1050): DiagnosticTarget => ({
	receipt: row,
	selected: id ? card(id) : null,
	current_order: row.order_id ? card(row.order_id) : null,
	matches: [card(1050)],
	more_matches: false,
	latest_revision: 1,
	warnings: ['model_mismatch']
});
const entry = (r: DiagnosticReceipt) => ({
	receipt: r,
	latest_revision: 1,
	suggested_order_id: 1050
});
const empty: DiagnosticPage = { total: 0, items: [], waiting: [] };
let current: DiagnosticReceipt;
const listing = vi.mocked(api.listDiagnostics);
const decide = vi.mocked(api.decideDiagnostic);
const loadTarget = vi.mocked(api.diagnosticTarget);
const upload = vi.mocked(api.importDiagnostic);
const button = (name: string | RegExp) => screen.getByRole('button', { name });
const accept = 'Принять в заказ № 1050';
const checked = () => screen.getByRole('checkbox', { name: 'Сверил устройство и расхождения' });
const input = () => screen.getByRole('textbox', { name: 'Номер заказа' });

function show(canMove = true) {
	const view = render(Inbox, { canMove }, { wrapper: Tooltip.Provider });
	render(Indicator, {}, { wrapper: Tooltip.Provider });
	return view;
}
async function inspect() {
	show();
	await waitFor(() => expect(inbox.total).toBe(1));
	openDiagnostics();
	await userEvent.click(await screen.findByRole('button', { name: /Открыть отчёт № 3/ }));
	await screen.findByRole('button', { name: accept });
}
beforeAll(() => {
	Element.prototype.scrollIntoView ??= () => {};
	Element.prototype.hasPointerCapture ??= () => false;
});
beforeEach(() => {
	vi.resetAllMocks();
	current = receipt();
	listing.mockImplementation(async (q = {}) => {
		const active = current.state === 'pending';
		if (q.order_id)
			return {
				...empty,
				...(q.order_id === 1050 && active ? { waiting: [entry(current)] } : {}),
				...(current.order_id && current.order_id === q.order_id
					? { items: [entry(current)], total: 1 }
					: {})
			};
		return active ? { ...empty, total: 1, items: [entry(current)] } : empty;
	});
	loadTarget.mockImplementation(async (_, id) => target(current, id ?? current.order_id ?? 1050));
	vi.mocked(api.diagnosticView).mockImplementation(async () => ({
		...report(),
		receipt: current,
		channels: []
	}));
	decide.mockImplementation(async (_, decision) => {
		const updated =
			decision.kind === 'reject'
				? { ...current, state: 'rejected' as const, summary: null, target: null }
				: {
						...current,
						state: 'accepted' as const,
						order_id: decision.order_id,
						note: decision.kind === 'accept' ? decision.note : current.note
					};
		current = { ...updated, version: current.version + 1 };
		return current;
	});
});
afterEach(() => resetSession());

it('показывает счётчик, сверяет заказ, посылает только подтверждённые предупреждения и сворачивает решение', async () => {
	await inspect();
	expect(button(accept)).toBeDisabled();
	expect(screen.getByText('Модель устройства отличается от модели в заказе.')).toBeVisible();
	await userEvent.type(
		screen.getByRole('textbox', { name: 'Пояснение к принятию' }),
		'Оставить для сравнения'
	);
	await userEvent.click(checked());
	expect(button(accept)).toBeEnabled();
	expect(button(accept)).toHaveAccessibleName(accept);
	await userEvent.click(button(accept));
	expect(decide).toHaveBeenCalledWith(3, {
		kind: 'accept',
		order_id: 1050,
		order_version: 10,
		version: 1,
		reviewed: ['model_mismatch'],
		note: 'Оставить для сравнения'
	});
	expect(await screen.findByText('Сейчас нет отчётов на проверку')).toBeVisible();
	expect(inbox.total).toBe(0);
});

it('смена номера сбрасывает сверку сразу, старый ответ не получает возможность принять в другой заказ', async () => {
	await inspect();
	await userEvent.click(checked());
	let resolve!: (t: DiagnosticTarget) => void;
	loadTarget.mockReturnValueOnce(
		new Promise((done) => {
			resolve = done;
		})
	);
	await userEvent.clear(input());
	expect(screen.queryByRole('button', { name: accept })).toBeNull();
	await userEvent.type(input(), '71');
	await userEvent.click(button('Сверить'));
	await userEvent.clear(input());
	await userEvent.type(input(), '72');
	await userEvent.click(button('Сверить'));
	const next = await screen.findByRole('button', { name: 'Принять в заказ № 72' });
	expect(next).toBeDisabled();
	resolve(target(current, 71));
	await tick();
	expect(screen.queryByText(/TEST-71/)).toBeNull();
	expect(checked()).not.toBeChecked();
	await userEvent.click(checked());
	await userEvent.click(next);
	expect(decide).toHaveBeenCalledWith(
		3,
		expect.objectContaining({ order_id: 72, order_version: 4 })
	);
});

it('после конфликта не повторяет решение, даёт перечитать новую версию без потери заметки', async () => {
	await inspect();
	await userEvent.click(checked());
	const note = 'Повторная сверка';
	await userEvent.type(screen.getByRole('textbox', { name: 'Пояснение к принятию' }), note);
	decide.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Заказ изменён', null));
	await userEvent.click(button(accept));
	expect(await screen.findByText('Заказ изменён')).toBeVisible();
	expect(button(accept)).toBeDisabled();
	loadTarget.mockResolvedValueOnce({
		...target(current),
		selected: { ...card(1050), version: 15 }
	});
	await userEvent.click(button('Обновить данные'));
	await waitFor(() => expect(checked()).not.toBeChecked());
	expect(screen.getByRole('textbox', { name: 'Пояснение к принятию' })).toHaveValue(note);
	expect(decide).toHaveBeenCalledTimes(1);
	await userEvent.click(checked());
	await userEvent.click(button(accept));
	expect(decide).toHaveBeenLastCalledWith(3, expect.objectContaining({ order_version: 15, note }));
});

it('без номера оставляет входящий без решения, предлагает совпадения штрихкода и запрашивает отдельное подтверждение отказа', async () => {
	loadTarget.mockResolvedValueOnce({
		...target(current, null),
		matches: [card(71), card(72)],
		more_matches: true,
		warnings: ['ambiguous_barcode']
	});
	show();
	await waitFor(() => expect(inbox.total).toBe(1));
	inbox.openReport(3);
	expect(await screen.findByRole('button', { name: /Выбрать заказ № 71/ })).toBeEnabled();
	expect(screen.queryByRole('button', { name: /Принять в заказ №/ })).toBeNull();
	await userEvent.click(button('Отклонить'));
	const dialog = await screen.findByRole('alertdialog');
	expect(decide).not.toHaveBeenCalled();
	await userEvent.click(within(dialog).getByRole('button', { name: 'Отклонить отчёт' }));
	expect(decide).toHaveBeenCalledWith(3, { kind: 'reject', version: 1 });
	expect(await screen.findByText('Сейчас нет отчётов на проверку')).toBeVisible();
});

it('работает из уже открытой карточки, показывает предложение и принятый отчёт отдельно', async () => {
	show();
	render(OrderDiagnostics, { orderId: 1050 }, { wrapper: Tooltip.Provider });
	await userEvent.click(
		await screen.findByRole('button', { name: 'Диагностика ПК · заказ № 1050' })
	);
	expect(await screen.findByText('Ожидают решения')).toBeVisible();
	await userEvent.click(button(/Открыть отчёт № 3/));
	await userEvent.click(
		await screen.findByRole('checkbox', { name: 'Сверил устройство и расхождения' })
	);
	await userEvent.click(button(accept));
	expect(await screen.findByText('Принятые отчёты')).toBeVisible();
	expect(screen.queryByText('Ожидают решения')).toBeNull();
	expect(await screen.findByRole('button', { name: /Открыть отчёт № 3/ })).toBeVisible();
	expect(inbox.view?.orderId).toBe(1050);
});

it('при загрузке сохраняет исходный файл и номер, отмена выбора ничего не отправляет, повтор показывает прежний результат', async () => {
	current = { ...receipt(3, 1050), version: 2 };
	show();
	openDiagnostics(1050);
	const input = await screen.findByLabelText('Выбрать файл .mwdiag');
	expect(input).toHaveAttribute('accept', '.mwdiag');
	await fireEvent.change(input, { target: { files: [] } });
	expect(upload).not.toHaveBeenCalled();
	const file = new File(['original'], 'sample.mwdiag');
	upload.mockResolvedValueOnce(current);
	await userEvent.upload(input, file);
	await waitFor(() => expect(upload).toHaveBeenCalledWith(file, 1050, expect.any(AbortSignal)));
	expect(await screen.findByText(/уже принят в заказ № 1050/i)).toBeVisible();
	expect(screen.queryByRole('button', { name: accept })).toBeNull();
	expect(decide).not.toHaveBeenCalled();
});
it.each([undefined, 1050])(
	'переход к старому отчёту не прерывает импорт в окне %s',
	async (orderId) => {
		let finish!: (r: DiagnosticReceipt) => void;
		upload.mockReturnValueOnce(
			new Promise((resolve) => {
				finish = resolve;
			})
		);
		show();
		await waitFor(() => expect(inbox.total).toBe(1));
		openDiagnostics(orderId);
		const previous = await screen.findByRole('button', { name: /Открыть отчёт № 3/ });
		await userEvent.upload(
			screen.getByLabelText('Выбрать файл .mwdiag'),
			new File(['report'], 'next.mwdiag')
		);
		await userEvent.click(previous);
		expect(upload.mock.calls[0]![2]!.aborted).toBe(false);
		expect(previous).toBeDisabled();
		current = receipt(5);
		finish(current);
		await waitFor(() => expect(inbox.view?.reportId).toBe(5));
	}
);

it('при отзыве разрешения закрывает просмотр и не показывает поздно загруженный файл следующему сотруднику', async () => {
	let resolve!: (r: DiagnosticReceipt) => void;
	upload.mockReturnValueOnce(
		new Promise((done) => {
			resolve = done;
		})
	);
	const view = show();
	openDiagnostics();
	const file = new File(['report'], 'test.mwdiag');
	await userEvent.upload(await screen.findByLabelText('Выбрать файл .mwdiag'), file);
	expect(upload).toHaveBeenCalledWith(file, null, expect.any(AbortSignal));
	view.unmount();
	expect(vi.mocked(upload).mock.calls[0]![2]!.aborted).toBe(true);
	resolve(current);
	await tick();
	expect(inbox.view).toBeNull();
	expect(toast.items).toHaveLength(0);
});

it('при решении второго сотрудника убирает кнопки и показывает принятую версию', async () => {
	await inspect();
	current = { ...receipt(3, 1050), version: 2 };
	await inbox.refresh();
	expect(await screen.findByRole('button', { name: 'Перенести в другой заказ' })).toBeVisible();
	expect(screen.queryByRole('button', { name: accept })).toBeNull();
	expect(decide).not.toHaveBeenCalled();
});

it('перенос доступен только с правом удаления, после сверки и указания причины', async () => {
	current = { ...receipt(3, 1050), version: 2 };
	const view = show(false);
	openDiagnostics(1050);
	await userEvent.click(await screen.findByRole('button', { name: /Открыть отчёт № 3/ }));
	expect(await screen.findByText('Проверить после чистки')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Перенести в другой заказ' })).toBeNull();
	await view.rerender({ canMove: true });
	await userEvent.click(button('Перенести в другой заказ'));
	expect(await screen.findByRole('dialog', { name: 'Перенос отчёта' })).toBeVisible();
	expect(screen.getByText(/Из заказа № 1050/)).toBeVisible();
	await userEvent.type(input(), '71');
	await userEvent.click(button('Сверить'));
	await userEvent.click(
		await screen.findByRole('checkbox', { name: 'Сверил устройство и расхождения' })
	);
	const move = button('Перенести в заказ № 71');
	expect(move).toBeDisabled();
	await userEvent.type(
		screen.getByRole('textbox', { name: /^Причина переноса/ }),
		'Перепутаны заказы'
	);
	await userEvent.click(move);
	expect(decide).toHaveBeenCalledWith(3, {
		kind: 'move',
		version: 2,
		from_order_id: 1050,
		from_order_version: 10,
		order_id: 71,
		order_version: 4,
		reviewed: ['model_mismatch'],
		reason: 'Перепутаны заказы'
	});
	await waitFor(() => expect(inbox.view?.reportId).toBeNull());
	expect(inbox.view?.orderId).toBe(1050);
});

it('при изменении исходного заказа отзывает сверку и требует заново проверить обе карточки', async () => {
	current = { ...receipt(3, 1050), version: 2 };
	show();
	openDiagnostics(1050);
	await userEvent.click(await screen.findByRole('button', { name: /Открыть отчёт № 3/ }));
	await userEvent.click(await screen.findByRole('button', { name: 'Перенести в другой заказ' }));
	const reason = () => screen.getByRole('textbox', { name: /^Причина переноса/ });
	await userEvent.type(input(), '71');
	await userEvent.click(button('Сверить'));
	await userEvent.click(checked());
	await userEvent.type(reason(), 'По старой карточке');
	expect(button('Перенести в заказ № 71')).toBeEnabled();
	loadTarget.mockImplementation(async (_, id) => ({
		...target(current, id ?? current.order_id),
		current_order: { ...card(1050), version: 11, serial: 'NEW-774' }
	}));
	await userEvent.click(button('Сверить'));
	await waitFor(() =>
		expect(screen.getByText(/Из заказа № 1050/).parentElement).toHaveTextContent('NEW-774')
	);
	expect(reason()).toHaveValue('');
	expect(screen.getByText(/Исходный заказ изменился/)).toBeVisible();
	expect(screen.queryByRole('button', { name: /Перенести в заказ №/ })).toBeNull();
	expect(decide).not.toHaveBeenCalled();
	await userEvent.clear(input());
	await userEvent.type(input(), '71');
	await userEvent.click(button('Сверить'));
	expect(checked()).not.toBeChecked();
	await userEvent.click(checked());
	await userEvent.type(reason(), 'После сверки');
	await userEvent.click(button('Перенести в заказ № 71'));
	expect(decide).toHaveBeenCalledWith(
		3,
		expect.objectContaining({ from_order_version: 11, reason: 'После сверки' })
	);
});

it('запрет при загрузке оригинала сразу закрывает результаты и сбрасывает счётчик', async () => {
	const update = vi.spyOn(app, 'refreshMe').mockResolvedValue();
	try {
		vi.mocked(api.diagnosticOriginal).mockRejectedValueOnce(
			new ApiError(403, 'forbidden', 'Нет права', null)
		);
		await inspect();
		await userEvent.click(button('Сохранить .mwdiag'));
		await waitFor(() => expect(inbox.view).toBeNull());
		expect(inbox.total).toBe(0);
		expect(update).toHaveBeenCalledTimes(1);
	} finally {
		update.mockRestore();
	}
});

it('не возвращает старое решение в окне после отказа другого сотрудника', async () => {
	await inspect();
	current = { ...current, version: 2, state: 'rejected', summary: null };
	vi.mocked(api.diagnosticView).mockRejectedValueOnce(
		new ApiError(404, 'not_found', 'Нет отчёта', null)
	);
	await inbox.refresh();
	expect(await screen.findByText(/уже принято решение или истёк срок/i)).toBeVisible();
	expect(screen.queryByText('Проверить после чистки')).toBeNull();
	expect(screen.queryByRole('button', { name: accept })).toBeNull();
	expect(decide).not.toHaveBeenCalled();
});

it('повторная подача отклонённого файла не создаёт предложения и даёт понять, как поступить', async () => {
	current = { ...current, version: 2, state: 'rejected', summary: null };
	upload.mockResolvedValue(current);
	show();
	openDiagnostics();
	await userEvent.upload(
		await screen.findByLabelText('Выбрать файл .mwdiag'),
		new File(['test'], 'other.mwdiag')
	);
	expect(await screen.findByText(/Эту редакцию уже отклонили/)).toBeVisible();
	expect(screen.queryByRole('button', { name: accept })).toBeNull();
	expect(inbox.total).toBe(0);
});

it('при запрете сервером показа графика больше не показывает сводку этого отчёта', async () => {
	const update = vi.spyOn(app, 'refreshMe').mockResolvedValue();
	try {
		vi.mocked(api.diagnosticView).mockResolvedValueOnce(report());
		vi.mocked(api.diagnosticSeries).mockRejectedValueOnce(
			new ApiError(403, 'forbidden', 'Нет права', null)
		);
		show();
		await waitFor(() => expect(inbox.total).toBe(1));
		inbox.openReport(3);
		await waitFor(() => expect(inbox.active).toBe(false));
		expect(screen.queryByText('Проверить после чистки')).toBeNull();
		expect(update).toHaveBeenCalledTimes(1);
	} finally {
		update.mockRestore();
	}
});

it('сообщение о принятии предыдущего отчёта не перекрывает действия следующей сверки', async () => {
	await inspect();
	await userEvent.click(checked());
	await userEvent.click(button(accept));
	expect(await screen.findByText('Сейчас нет отчётов на проверку')).toBeVisible();
	expect(toast.items.some((t) => t.message === 'Отчёт принят в заказ № 1050')).toBe(true);
	current = receipt(7);
	await inbox.refresh(false);
	inbox.openReport(7);
	await screen.findByRole('button', { name: accept });
	expect(toast.items.some((t) => t.message === 'Отчёт принят в заказ № 1050')).toBe(false);
});

const workshopTab = () => screen.getByRole('tab', { name: /Входящие всей мастерской/ });
const orderTab = () => screen.getByRole('tab', { name: 'Этот заказ' });

it('из заказа показывает обе операции и сохраняет возврат после сверки чужого отчёта', async () => {
	show();
	openDiagnostics(71);
	const order = await screen.findByRole('dialog', { name: 'Диагностика ПК · заказ № 71' });
	expect(orderTab()).toHaveAttribute('aria-selected', 'true');
	await waitFor(() => expect(workshopTab()).toHaveAccessibleName('Входящие всей мастерской 1'));
	expect(within(order).getByRole('heading', { name: 'Проверить компьютер' })).toBeVisible();
	expect(within(order).getByRole('heading', { name: 'Добавить результат' })).toBeVisible();
	expect(button('Загрузить .mwdiag')).toBeEnabled();
	expect(screen.queryByRole('button', { name: /Открыть отчёт/ })).toBeNull();
	await userEvent.click(button('Открыть входящие (1)'));
	expect(workshopTab()).toHaveAttribute('aria-selected', 'true');
	expect(workshopTab()).toHaveFocus();
	await userEvent.click(button(/Открыть отчёт № 3/));
	await screen.findByRole('button', { name: accept });
	expect(loadTarget).toHaveBeenCalledWith(3, null, expect.any(AbortSignal));
	await userEvent.click(button('К списку'));
	await screen.findByRole('tab', { name: /Входящие всей мастерской/ });
	expect(workshopTab()).toHaveAttribute('aria-selected', 'true');
	await userEvent.click(orderTab());
	expect(orderTab()).toHaveAttribute('aria-selected', 'true');
	expect(screen.getByRole('dialog')).toHaveAccessibleName('Диагностика ПК · заказ № 71');
	expect(screen.queryByRole('button', { name: /Открыть отчёт/ })).toBeNull();
	expect(decide).not.toHaveBeenCalled();
});

it('при загрузке из общих входящих не предлагает исходный заказ и не меняет вкладку до ответа', async () => {
	const importing = Promise.withResolvers<DiagnosticReceipt>();
	upload.mockReturnValueOnce(importing.promise);
	show();
	openDiagnostics(71);
	await userEvent.click(await screen.findByRole('tab', { name: /Входящие всей мастерской/ }));
	const file = new File(['report'], 'next.mwdiag');
	await userEvent.upload(screen.getByLabelText('Выбрать файл .mwdiag'), file);
	expect(upload).toHaveBeenCalledWith(file, null, expect.any(AbortSignal));
	await userEvent.click(orderTab());
	expect(workshopTab()).toHaveAttribute('aria-selected', 'true');
	importing.resolve(current);
	await screen.findByRole('button', { name: accept });
	expect(loadTarget).toHaveBeenCalledWith(3, null, expect.any(AbortSignal));
	await userEvent.click(checked());
	await userEvent.click(button(accept));
	await screen.findByText('Сейчас нет отчётов на проверку');
	expect(workshopTab()).toHaveAttribute('aria-selected', 'true');
	expect(workshopTab()).toHaveAccessibleName('Входящие всей мастерской 0');
	await userEvent.click(orderTab());
	expect(screen.queryByRole('button', { name: /Открыть отчёт/ })).toBeNull();
});

it('по ожидающему отчёту предлагает сверку без пустого состояния и оставляет доступ к программе', async () => {
	show();
	openDiagnostics(1050);
	const row = await screen.findByRole('button', { name: /Открыть отчёт № 3/ });
	expect(row).toHaveTextContent('Сверить');
	expect(screen.queryByText(/пока нет/)).toBeNull();
	expect(button('Проверить компьютер')).toHaveAttribute('aria-expanded', 'false');
	expect(button('Загрузить .mwdiag')).toBeEnabled();
	await userEvent.click(button('Проверить компьютер'));
	expect(screen.getByRole('link', { name: 'Скачать ZIP' })).toBeVisible();
});

it('из верхней панели открывает пустую очередь без привязки и позволяет получить программу', async () => {
	listing.mockResolvedValue(empty);
	show();
	await userEvent.click(await screen.findByRole('button', { name: 'Входящие диагностики · 0' }));
	const queue = await screen.findByRole('dialog', { name: 'Входящие диагностики' });
	expect(within(queue).queryByRole('tab')).toBeNull();
	expect(queue).toHaveTextContent('Входящие всей мастерской');
	expect(queue).toHaveTextContent('Сейчас нет отчётов на проверку');
	expect(queue).toHaveTextContent('14 дней');
	expect(button('Загрузить .mwdiag')).toBeEnabled();
	await userEvent.click(button('Проверить компьютер'));
	expect(screen.getByRole('link', { name: 'Скачать ZIP' })).toBeVisible();
});

it('пока ответа нет или он ошибочный, скрывает старый счётчик и не обещает пустую очередь', async () => {
	const initial = Promise.withResolvers<DiagnosticPage>();
	listing.mockReturnValueOnce(initial.promise);
	show();
	openDiagnostics(71);
	const queue = await screen.findByRole('tab', { name: 'Входящие всей мастерской' });
	await userEvent.click(queue);
	expect(screen.getByText('Загружаем отчёты…')).toBeVisible();
	expect(screen.queryByText('Сейчас нет отчётов на проверку')).toBeNull();
	initial.resolve({ ...empty, total: 1, items: [entry(current)] });
	await waitFor(() => expect(queue).toHaveAccessibleName('Входящие всей мастерской 1'));
	listing.mockRejectedValueOnce(new ApiError(0, 'network', 'Не удалось подключиться', null));
	await userEvent.click(button('Обновить'));
	expect(await screen.findByText(/Не удалось подключиться/)).toBeVisible();
	expect(queue).toHaveAccessibleName('Входящие всей мастерской');
	expect(screen.queryByText('Сейчас нет отчётов на проверку')).toBeNull();
	listing.mockResolvedValue(empty);
	await userEvent.click(button('Повторить'));
	await screen.findByText('Сейчас нет отчётов на проверку');
	expect(queue).toHaveAccessibleName('Входящие всей мастерской 0');
	await userEvent.click(orderTab());
	expect(button('Открыть входящие')).toBeEnabled();
});

it.each(['accept', 'reject'])(
	'сразу убирает решённый отчёт после %s, даже если обновление очереди не прошло',
	async (action) => {
		listing.mockResolvedValue({ ...empty, items: [entry(current), entry(receipt(7))], total: 2 });
		show();
		openDiagnostics();
		await userEvent.click(await screen.findByRole('button', { name: /Открыть отчёт № 3/ }));
		await screen.findByRole('button', { name: accept });
		const next = Promise.withResolvers<DiagnosticPage>();
		listing.mockReturnValueOnce(next.promise);
		if (action === 'accept') {
			await userEvent.click(checked());
			await userEvent.click(button(accept));
		} else {
			await userEvent.click(button('Отклонить'));
			const dialog = await screen.findByRole('alertdialog');
			await userEvent.click(within(dialog).getByRole('button', { name: 'Отклонить отчёт' }));
		}
		await screen.findByRole('button', { name: /Открыть отчёт № 7/ });
		expect(screen.queryByRole('button', { name: /Открыть отчёт № 3/ })).toBeNull();
		expect(inbox.count).toBe(1);
		next.reject(new ApiError(0, 'network', 'Не удалось подключиться', null));
		await screen.findByText(/Не удалось подключиться/);
		expect(screen.queryByRole('button', { name: /Открыть отчёт № 3/ })).toBeNull();
		expect(button(/Открыть отчёт № 7/)).toBeEnabled();
		expect(inbox.count).toBeUndefined();
	}
);
