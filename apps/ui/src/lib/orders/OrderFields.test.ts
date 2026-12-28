import { settlement } from './payments.test-helper.js';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { createRawSnippet, type ComponentProps } from 'svelte';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import type { Order } from '$api/Order';
import type { ServicePoint } from '$api/ServicePoint';
import { listStockRacks } from '#lib/api/stock.js';
import { client, order, POINTS } from '#lib/app/fixtures.test-helper.js';
import { rack } from '#lib/stock/places.test-helper.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createAutosave } from './autosave.js';
import type { Conflict, OrderField, OrderValues } from './editor.svelte.js';
import OrderFields from './OrderFields.svelte';

const permissions = vi.hoisted(() => new Set(['orders_edit']));
const features = vi.hoisted(() => ({ serialKind: true }));
const points = vi.hoisted(() => [] as ServicePoint[]);
const settings = vi.hoisted(() => ({
	client_part_warranty: 'За качество установки отвечает мастерская.',
	show_partner_order_number: true
}));
vi.mock('#lib/api/stock.js', async (original) => ({
	...(await original<typeof import('#lib/api/stock.js')>()),
	listStockRacks: vi.fn()
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		get serialKindSupported() {
			return features.serialKind;
		},
		can: (p: string) => permissions.has(p),
		me: { user_id: 3 },
		settings,
		points,
		get activePoints() {
			return points.filter((p) => !p.archived);
		},
		statusById: (id: number) => (id === 4 ? { kind: 'issued' } : undefined)
	}
}));

it('пояснение снимается сразу при отмене получения без изменения срока', async () => {
	const { autosave, pending } = show(null, '', false, {
		client_part: 'Дисплей',
		client_part_info: { pending: false, name: 'Дисплей' },
		warranty: '90 дней'
	});
	expect(screen.getByText(/За качество установки отвечает мастерская/)).toBeVisible();
	expect(screen.getByRole('combobox', { name: 'Срок гарантии на работы' })).toHaveValue('90 дней');
	autosave.edit('client_part_info', null);
	await waitFor(() =>
		expect(screen.queryByText(/За качество установки отвечает мастерская/)).toBeNull()
	);
	expect(screen.getByRole('combobox', { name: 'Срок гарантии' })).toHaveValue('90 дней');
	pending.resolve();
	autosave.dispose();
});

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

const requests = vi.fn<(url: string, init: RequestInit) => Promise<Response>>();
beforeEach(() => {
	vi.stubGlobal(
		'fetch',
		requests.mockReset().mockImplementation(async () => Response.json([]))
	);
});

afterEach(() => {
	features.serialKind = true;
	vi.unstubAllGlobals();
	toast.clear();
	settings.show_partner_order_number = true;
	permissions.delete('stock_view');
	permissions.delete('clients_view');
	points.length = 0;
});

function show(
	masterId: number | null,
	master: string,
	conflict = false,
	values: Partial<Order> = {},
	{
		works = [],
		...options
	}: Partial<
		Pick<ComponentProps<typeof OrderFields>, 'editDevice' | 'comments' | 'client' | 'readonly'>
	> & { works?: string[] } = {}
) {
	const pending = Promise.withResolvers<void>();
	const save = vi.fn(() => pending.promise);
	const autosave = createAutosave<OrderValues>({ save, delayMs: 600 });
	const ontake = vi.fn();
	const conflicts = new Map<OrderField, Conflict>();
	if (conflict) conflicts.set('master_user_id', { mine: 3, theirs: masterId });
	if (conflict && values.partner_order_number)
		conflicts.set('partner_order_number', {
			mine: values.partner_order_number,
			theirs: 'Орбита-9'
		});
	if (conflict && values.device_password)
		conflicts.set('device_password', { mine: values.device_password, theirs: 'новое' });
	const masters = [
		{ id: 3, display_name: 'Антон', active: true },
		{ id: 5, display_name: 'Борис', active: true }
	];
	const { rerender } = render(
		OrderFields,
		{
			order: order(7, { master_user_id: masterId, master, ...values }),
			autosave,
			dictionaries: { masters, warranty: [], work_done: works },
			payments: null,
			client: null,
			...options,
			warrantyCases: { items: [], active: undefined, failed: false, retry: vi.fn() },
			onwarranty: vi.fn(),
			conflicts,
			ontake
		},
		{ wrapper: Tooltip.Provider }
	);
	return {
		rerender,
		field: screen.getByRole('combobox', { name: 'Мастер' }),
		save,
		pending,
		ontake,
		autosave
	};
}

const partner = { name: 'Номер заказа партнёра' };
const editPartner = { name: 'Изменить номер заказа партнёра' };

it('сначала выбирает тип пустого номера без записи, затем отправляет номер и тип вместе', async () => {
	const { pending, autosave, save } = show(null, '', false, { serial: '' }, { editDevice: true });
	const sn = screen.getByRole('button', { name: 'S/N', pressed: false });
	await userEvent.click(sn);
	expect(sn).toHaveAttribute('aria-pressed', 'true');
	expect(autosave.pending).toEqual({});
	const input = screen.getByRole('textbox', { name: 'IMEI/серийный' });
	await fireEvent.input(input, { target: { value: '00123000' } });
	expect(autosave.pending).toEqual({ serial: '00123000', serial_kind: 'sn' });
	const saved = autosave.flush();
	expect(save).toHaveBeenCalledWith({ serial: '00123000', serial_kind: 'sn' });
	pending.resolve();
	await saved;
	autosave.dispose();
});

it('после очистки в заказе нет типа, следующий номер получает прежний выбор', async () => {
	const { pending, autosave, save, rerender } = show(
		null,
		'',
		false,
		{ serial: '123', serial_kind: 'sn' },
		{ editDevice: true }
	);
	const input = screen.getByRole('textbox', { name: 'IMEI/серийный' });
	await userEvent.clear(input);
	const saved = autosave.flush();
	expect(save).toHaveBeenCalledWith({ serial: '', serial_kind: null });
	await rerender({ order: order(7, { serial: '', serial_kind: null, version: 2 }) });
	pending.resolve();
	await saved;
	expect(screen.getByRole('button', { name: 'S/N', pressed: true })).toBeVisible();
	await userEvent.type(input, '00222');
	expect(input).toHaveValue('00222');
	expect(autosave.pending).toEqual({ serial: '00222', serial_kind: 'sn' });
	autosave.dispose();
});

it('повторное нажатие снимает выбор без правки самого номера', async () => {
	const { pending, autosave, save } = show(
		null,
		'',
		false,
		{ serial: '00123000', serial_kind: 'imei' },
		{ editDevice: true }
	);
	await userEvent.click(screen.getByRole('button', { name: 'IMEI', pressed: true }));
	expect(save).toHaveBeenCalledWith({ serial_kind: null });
	expect(screen.getByRole('textbox', { name: 'IMEI/серийный' })).toHaveValue('00123000');
	pending.resolve();
	autosave.dispose();
});

it('старому серверу сохраняет только обычный номер', async () => {
	features.serialKind = false;
	const { pending, autosave, save } = show(
		null,
		'',
		false,
		{ serial: '', serial_kind: undefined },
		{ editDevice: true }
	);
	expect(screen.queryByRole('group', { name: 'Тип номера' })).toBeNull();
	await fireEvent.input(screen.getByRole('textbox', { name: 'IMEI/серийный' }), {
		target: { value: '00011' }
	});
	const saved = autosave.flush();
	expect(save).toHaveBeenCalledWith({ serial: '00011' });
	pending.resolve();
	await saved;
	autosave.dispose();
});

it('без права редактирования показывает тип, но запрещает его менять', () => {
	const { autosave } = show(
		null,
		'',
		false,
		{ serial: '00123000', serial_kind: 'sn' },
		{ editDevice: true, readonly: true }
	);
	expect(screen.getByRole('button', { name: 'S/N', pressed: true })).toBeDisabled();
	expect(screen.getByRole('button', { name: 'IMEI' })).toBeDisabled();
	autosave.dispose();
});

it('у удалённого заказа можно прочесть номер партнёра, правка недоступна', () => {
	show(null, '', false, { partner_order_number: '1220', deleted_at: '2026-12-16T10:00:00' });
	expect(screen.getByText('Заказ партнёра № 1220')).toBeVisible();
	expect(screen.queryByRole('button', editPartner)).toBeNull();
});

it.each([true, false])(
	'сохраняет номер партнёра общей очередью, полная карточка — %s',
	async (editDevice) => {
		const { pending, autosave, save } = show(null, '', false, {}, { editDevice });
		await userEvent.click(screen.getByRole('button', { name: 'Указать номер заказа партнёра' }));
		const field = screen.getByRole('textbox', partner);
		expect(field).toHaveFocus();
		await userEvent.type(field, 'СЦ-007/26');
		await userEvent.tab();
		await waitFor(() => expect(save).toHaveBeenCalledWith({ partner_order_number: 'СЦ-007/26' }));
		pending.resolve();
		autosave.dispose();
	}
);

it('сохранённый номер можно очистить, при споре виден номер с другого рабочего места', async () => {
	const { pending, autosave, save } = show(null, '', true, { partner_order_number: '1220' });
	expect(screen.getByText('Заказ партнёра № 1220')).toBeVisible();
	expect(screen.getByText(/Орбита-9/)).toBeVisible();
	await userEvent.click(screen.getByRole('button', editPartner));
	const field = screen.getByRole('textbox', partner);
	expect(field).toHaveValue('1220');
	await userEvent.clear(field);
	await userEvent.tab();
	await waitFor(() => expect(save).toHaveBeenCalledWith({ partner_order_number: null }));
	pending.resolve();
	autosave.dispose();
});

it.each([true, false])(
	'сохранённый номер остаётся виден при скрытом вводе или только чтении, чтение — %s',
	(readonly) => {
		settings.show_partner_order_number = readonly;
		show(null, '', false, { partner_order_number: '1220' }, { readonly });
		expect(screen.getByText('Заказ партнёра № 1220')).toBeVisible();
		expect(screen.queryByRole('button', editPartner)).toBeNull();
		expect(screen.queryByRole('textbox', partner)).toBeNull();
	}
);

it('при скрытом поле в карточке нет кнопки добавления', () => {
	settings.show_partner_order_number = false;
	show(null, '');
	expect(screen.queryByRole('button', { name: 'Указать номер заказа партнёра' })).toBeNull();
});

it.each([true, false])(
	'типовые работы дополняют свой текст до окончания сохранения, полная карточка — %s',
	async (editDevice) => {
		const works = ['Диагностика', 'Чистка разъёма', 'Замена шлейфа'];
		const { autosave, pending, save } = show(null, '', false, {}, { editDevice, works });
		const field = screen.getByRole('textbox', { name: 'Выполненные работы' });
		expect(field).toHaveAttribute('aria-keyshortcuts', 'Alt+2');
		await userEvent.type(field, 'Проверено{Enter}диагностика{Enter}');
		await userEvent.click(screen.getByRole('button', { name: 'Типовые работы' }));
		// В jsdom нет размеров окна, поэтому bits-ui скрывает содержимое всплывающего списка.
		const popup = within(await screen.findByRole('dialog', { hidden: true }));
		const search = popup.getByLabelText('Найти работу');
		expect(popup.getByText('Диагностика')).toBeDisabled();
		await userEvent.type(search, 'кабель');
		expect(popup.getByText('Ничего не найдено')).toBeInTheDocument();
		await userEvent.clear(search);
		await userEvent.type(search, 'РАЗЪЕМ');
		expect(popup.queryByText('Замена шлейфа')).toBeNull();
		const cleaning = popup.getByText('Чистка разъёма');
		await userEvent.click(cleaning);
		expect(cleaning).toBeDisabled();
		await userEvent.click(cleaning);
		await userEvent.clear(search);
		await userEvent.click(popup.getByText('Замена шлейфа'));
		const work_done = 'Проверено\nдиагностика\nЧистка разъёма\nЗамена шлейфа';
		expect(field).toHaveValue(work_done);
		expect(autosave.pending.work_done).toBe(work_done);
		pending.resolve();
		await waitFor(() => expect(save).toHaveBeenLastCalledWith({ work_done }));
	}
);

async function openWorks() {
	await userEvent.click(screen.getByRole('button', { name: 'Типовые работы' }));
	return within(await screen.findByRole('dialog', { hidden: true }));
}

it('показывает пять частых работ из справочника без повторов, а при поиске сохраняет его порядок', async () => {
	const works = [
		'Замена кнопки',
		'Замена экрана',
		'Чистка',
		'Осмотр',
		'Прошивка',
		'Ремонт',
		'Пайка'
	];
	requests.mockResolvedValueOnce(
		Response.json([
			'Чистка',
			'Чистка',
			'Чужой текст',
			'Замена экрана',
			'Ремонт',
			'Осмотр',
			'Пайка',
			'Прошивка'
		])
	);
	const { save, pending } = show(
		null,
		'',
		false,
		{ device_type: 'ТВ + звук', work_done: 'чистка' },
		{ works: [...works, 'ЧИСТКА', 'замена экрана'] }
	);
	const popup = await openWorks();
	const top = within(await popup.findByLabelText('Частые'));
	expect(requests).toHaveBeenCalledWith(
		'/api/v1/orders/frequent-works?device_type=' +
			encodeURIComponent('ТВ') +
			'+%2B+' +
			encodeURIComponent('звук'),
		expect.objectContaining({ method: 'GET' })
	);
	expect(
		top.getAllByRole('button', { hidden: true }).map((button) => button.textContent?.trim())
	).toEqual(['Чистка', 'Замена экрана', 'Ремонт', 'Осмотр', 'Пайка']);
	expect(popup.getAllByRole('button', { hidden: true })).toHaveLength(works.length);
	expect(popup.getByLabelText('Остальные')).toHaveTextContent('Замена кнопки');
	expect(popup.queryByText('Чужой текст')).toBeNull();
	expect(top.getByText('Чистка')).toBeDisabled();
	await userEvent.click(top.getByText('Замена экрана'));
	expect(top.getByText('Замена экрана')).toBeDisabled();
	await userEvent.click(top.getByText('Замена экрана'));
	expect(save).toHaveBeenCalledExactlyOnceWith({ work_done: 'чистка\nЗамена экрана' });
	const search = popup.getByLabelText('Найти работу');
	await userEvent.type(search, 'замена');
	expect(popup.queryByText('Частые')).toBeNull();
	expect(
		popup.getAllByRole('button', { hidden: true }).map((button) => button.textContent?.trim())
	).toEqual(['Замена кнопки', 'Замена экрана']);
	await userEvent.clear(search);
	expect(popup.getByText('Частые')).toBeInTheDocument();
	expect(requests).toHaveBeenCalledTimes(1);
	pending.resolve();
});

it('после правки типа берёт ещё не сохранённое значение и игнорирует запоздалый ответ', async () => {
	const slow = Promise.withResolvers<Response>();
	requests.mockReturnValueOnce(slow.promise).mockResolvedValueOnce(Response.json(['Осмотр']));
	const { autosave } = show(null, '', false, {}, { works: ['Пайка', 'Осмотр'] });
	const popup = await openWorks();
	expect(popup.getByText('Пайка')).toBeEnabled();
	autosave.edit('device_type', 'Планшет');
	expect(await popup.findByLabelText('Частые')).toHaveTextContent('Осмотр');
	expect(requests.mock.calls[0]?.[1].signal?.aborted).toBe(true);
	expect(requests.mock.calls[1]?.[0]).toContain(encodeURIComponent('Планшет'));
	slow.resolve(Response.json(['Пайка']));
	await userEvent.click(popup.getByLabelText('Найти работу'));
	expect(popup.getByLabelText('Частые')).toHaveTextContent('Осмотр');
	autosave.dispose();
});

it('при переходе между заказами того же типа без истории или на старом сервере остаётся обычный список', async () => {
	requests
		.mockResolvedValueOnce(Response.json(['Осмотр']))
		.mockResolvedValueOnce(Response.json([]))
		.mockResolvedValueOnce(Response.json(['Пайка']))
		.mockResolvedValueOnce(new Response(null, { status: 404 }));
	const { rerender } = show(null, '', false, {}, { works: ['Пайка', 'Осмотр'] });
	const popup = await openWorks();
	expect(await popup.findByLabelText('Частые')).toHaveTextContent('Осмотр');
	await rerender({ order: order(8) });
	await waitFor(() => expect(popup.queryByText('Частые')).toBeNull());
	expect(popup.getByText('Осмотр')).toBeEnabled();
	await rerender({ order: order(9) });
	expect(await popup.findByLabelText('Частые')).toHaveTextContent('Пайка');
	await rerender({ order: order(10) });
	await waitFor(() => expect(popup.queryByText('Частые')).toBeNull());
	expect(popup.getByText('Пайка')).toBeEnabled();
	expect(popup.getByText('Осмотр')).toBeEnabled();
	expect(requests).toHaveBeenCalledTimes(4);
});

it('первый выбор сразу сохраняется без пустой строки, после правки отметки пересчитываются', async () => {
	const { save, pending } = show(null, '', false, {}, { works: ['Чистка'] });
	const button = screen.getByRole('button', { name: 'Типовые работы' });
	await userEvent.click(button);
	const popup = within(await screen.findByRole('dialog', { hidden: true }));
	await userEvent.type(popup.getByLabelText('Найти работу'), 'чис');
	await userEvent.click(popup.getByText('Чистка'));
	expect(save).toHaveBeenCalledExactlyOnceWith({ work_done: 'Чистка' });
	await userEvent.keyboard('{Escape}');
	await userEvent.clear(screen.getByRole('textbox', { name: 'Выполненные работы' }));
	await userEvent.click(button);
	const next = within(await screen.findByRole('dialog', { hidden: true }));
	expect(next.getByLabelText('Найти работу')).toHaveValue('');
	expect(next.getByText('Чистка')).toBeEnabled();
	pending.resolve();
});

it('выполненную многострочную работу нельзя добавить в акт повторно', async () => {
	const work = 'Замена дисплея\nПроклейка';
	const { save } = show(null, '', false, { work_done: work }, { works: [work, 'Проклейка'] });
	await userEvent.click(screen.getByRole('button', { name: 'Типовые работы' }));
	const popup = within(await screen.findByRole('dialog', { hidden: true }));
	const added = popup.getByText('Замена дисплея Проклейка');
	expect(added).toBeDisabled();
	expect(added).toHaveAttribute('aria-pressed', 'true');
	expect(popup.getByText('Проклейка')).toBeEnabled();
	await userEvent.click(added);
	expect(save).not.toHaveBeenCalled();
});

it('в режиме чтения типовые работы недоступны', () => {
	const { save } = show(null, '', false, {}, { readonly: true, works: ['Диагностика'] });
	expect(screen.getByRole('textbox', { name: 'Выполненные работы' })).toBeDisabled();
	expect(screen.queryByRole('button', { name: 'Типовые работы' })).toBeNull();
	expect(save).not.toHaveBeenCalled();
});

it('с пустым справочником можно ввести работы вручную', async () => {
	const { autosave } = show(null, '');
	expect(screen.queryByRole('button', { name: 'Типовые работы' })).toBeNull();
	await userEvent.type(screen.getByRole('textbox', { name: 'Выполненные работы' }), 'Чистка');
	expect(autosave.pending.work_done).toBe('Чистка');
	autosave.dispose();
});

it('полная карточка разделяет контакт, ремонт, деньги, редактируемое устройство и записи сервиса', () => {
	permissions.add('clients_view');
	const comments = createRawSnippet(() => ({ render: () => '<div>Записи мастеров</div>' }));
	show(null, '', false, { serial: 'TEST-7' }, { editDevice: true, client: client(1007), comments });
	const names = ['Клиент', 'Ремонт', 'Деньги', 'Устройство', 'Для сервиса'];
	expect(
		screen
			.getAllByRole('region')
			.map((region) => within(region).getByRole('heading').textContent?.trim())
	).toEqual(names);
	const contact = within(screen.getByRole('region', { name: 'Клиент' }));
	expect(contact.getByRole('link', { name: /^\+7/ })).toHaveAttribute('href', 'tel:+79007654321');
	expect(contact.getByRole('link', { name: 'открыть' })).toBeVisible();
	const device = within(screen.getByRole('region', { name: 'Устройство' }));
	expect(device.getByRole('textbox', { name: 'IMEI/серийный' })).toHaveValue('TEST-7');
	expect(device.getByRole('combobox', { name: 'Комплектность' })).toBeEnabled();
	const service = within(screen.getByRole('region', { name: 'Для сервиса' }));
	expect(service.getByRole('switch', { name: 'Позвонить' })).toBeEnabled();
	expect(service.getByRole('textbox', { name: /только для сервиса/ })).toBeEnabled();
	expect(service.getByText('Записи мастеров')).toBeVisible();
});

it('в полной карточке все три списка идут над работами, гарантия под ними, названия видны полностью', async () => {
	permissions.add('stock_view');
	points.push(...POINTS);
	vi.mocked(listStockRacks).mockResolvedValue([
		{ ...rack(9, 'B', 2, 4), label: 'Мониторы', service_point_id: 1 }
	]);
	show(
		8,
		'Прежний мастер',
		false,
		{ service_point_id: 1, storage_cell: { rack_id: 9, shelf: 2, cell: 4 } },
		{ editDevice: true }
	);
	await screen.findByRole('combobox', { name: 'Место устройства' });
	const repair = within(screen.getByRole('region', { name: 'Ремонт' }));
	const fields = [
		repair.getByRole('textbox', { name: 'Неисправность' }),
		repair.getByRole('combobox', { name: 'Мастер' }),
		repair.getByRole('combobox', { name: 'Точка' }),
		repair.getByRole('combobox', { name: 'Место устройства' }),
		repair.getByRole('textbox', { name: 'Выполненные работы' }),
		repair.getByRole('combobox', { name: 'Срок гарантии' })
	];
	for (const [i, field] of fields.slice(1).entries()) {
		expect(
			fields[i]!.compareDocumentPosition(field) & Node.DOCUMENT_POSITION_FOLLOWING
		).toBeTruthy();
	}
	expect(fields[1]).toHaveTextContent('Прежний мастер (отключён)');
	expect(fields[3]).toHaveTextContent('B-2-4 · Мониторы · Центр');
});

it('в сводке видны устройство и номер, после сворачивания пароль опять скрыт', async () => {
	show(null, '', false, { device_password: 'пример', serial: 'TEST-7', completeness: 'Кабель' });
	const toggle = screen.getByRole('button', { name: 'Сведения об устройстве' });
	expect(toggle).toHaveTextContent('Смартфон · Тест · Модель');
	expect(toggle).toHaveTextContent('TEST-7');
	expect(toggle).toHaveAttribute('aria-expanded', 'false');
	expect(screen.queryByRole('button', { name: 'Показать пароль' })).toBeNull();
	await userEvent.click(toggle);
	expect(screen.getByText('Комплектность: Кабель')).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Показать пароль' }));
	expect(screen.getByText('Пароль пример')).toBeVisible();
	await userEvent.click(toggle);
	await userEvent.click(toggle);
	expect(screen.getByText('Пароль ••••')).toBeVisible();
	expect(screen.queryByText(/пример/)).toBeNull();
});

it('в карточке пароль с другого компьютера можно показать и скрыть при разрешении спора', async () => {
	const { ontake } = show(5, 'Борис', true, { device_password: 'пример' }, { editDevice: true });
	const dispute = screen.getByRole('group', { name: /^Пароль:/ });
	expect(dispute).toHaveTextContent('Там: ••••');
	await userEvent.click(within(dispute).getByRole('button', { name: 'Показать пароль' }));
	expect(dispute).toHaveTextContent('Там: новое');
	expect(within(dispute).getByRole('button', { name: 'Скрыть пароль' })).toBeVisible();
	await userEvent.click(within(dispute).getByRole('button', { name: 'Взять новое' }));
	expect(ontake).toHaveBeenCalledWith('device_password');
	expect(dispute).toHaveTextContent('Там: ••••');
});

it('спор о пароле виден и разрешается при закрытых сведениях об устройстве', async () => {
	const { ontake } = show(5, 'Борис', true, { device_password: 'пример' });
	expect(screen.getByRole('button', { name: 'Сведения об устройстве' })).toHaveAttribute(
		'aria-expanded',
		'false'
	);
	const dispute = screen.getByRole('group', { name: /^Пароль:/ });
	expect(dispute).toHaveTextContent('Там: ••••');
	await userEvent.click(within(dispute).getByRole('button', { name: 'Взять новое' }));
	expect(ontake).toHaveBeenCalledWith('device_password');
});

it('без точек и склада между неисправностью и работами остаётся только мастер', () => {
	const { field } = show(8, 'Прежний мастер');
	const repair = within(screen.getByRole('region', { name: 'Ремонт' }));
	expect(repair.getByText('отключён')).toBeVisible();
	expect(field).toHaveTextContent(/^Прежний мастер$/);
	expect(field).toBeDisabled();
	expect(repair.queryByRole('combobox', { name: 'Точка' })).toBeNull();
	expect(repair.queryByRole('combobox', { name: 'Место устройства' })).toBeNull();
	const fault = repair.getByRole('textbox', { name: 'Неисправность' });
	const work = repair.getByRole('textbox', { name: 'Выполненные работы' });
	expect(fault.compareDocumentPosition(field) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	expect(field.compareDocumentPosition(work) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	expect(repair.getByRole('combobox', { name: 'Срок гарантии' })).toBeEnabled();
});

it('краткий код в панели сохраняет полное название стеллажа в списке', async () => {
	permissions.add('stock_view');
	vi.mocked(listStockRacks).mockResolvedValue([{ ...rack(9, 'B', 2, 4), label: 'Мониторы' }]);
	show(null, '', false, { storage_cell: { rack_id: 9, shelf: 2, cell: 4 } });
	const place = await screen.findByRole('combobox', { name: 'Место устройства' });
	expect(place).toHaveTextContent(/^B-2-4$/);
	expect(place).toHaveAccessibleDescription('B-2-4 · Мониторы');
	expect(within(place).getByTitle('B-2-4 · Мониторы')).toBeVisible();
	place.focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	expect(options.some((o) => o.textContent?.trim() === 'B-2-4 · Мониторы')).toBe(true);
});

it('если отметку мастера сняли, отказ не мешает сохранить выполненные работы', async () => {
	const { field, save, pending, autosave } = show(null, '-');
	autosave.edit('work_done', 'Чистка');
	autosave.commit('master_user_id', 3);
	const message = 'Мастер не найден или отключён';
	save.mockResolvedValue(undefined);
	pending.reject(
		new ApiError(422, 'validation', message, {
			code: 'validation',
			message,
			fields: [{ field: 'master_user_id', code: 'invalid', message }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		})
	);
	await waitFor(() => expect(autosave.pending).toEqual({}));
	expect(field).toHaveTextContent('Не выбран');
	expect(toast.items.at(-1)?.message).toBe(message);
	expect(save).toHaveBeenLastCalledWith({ work_done: 'Чистка' });
});

it('мастер может взять свободный заказ только на себя и не может сразу снять назначение', async () => {
	const { field, save, pending } = show(null, '-');
	field.focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	expect(options.map((o) => o.textContent?.trim())).toEqual(['Не выбран', 'Антон']);
	await userEvent.click(options[1]!);
	expect(save).toHaveBeenCalledWith({ master_user_id: 3 });
	expect(field).toBeDisabled();
	pending.resolve();
});

it.each([
	[3, 'Антон'],
	[5, 'Борис'],
	[null, 'Ⅲ'],
	[null, 'Указанный в старой базе']
] as const)('мастер видит назначение %s «%s», но не может его изменить', (id, name) => {
	const { field } = show(id, name);
	expect(field).toHaveTextContent(name);
	expect(field).toBeDisabled();
	expect(screen.getByRole('textbox', { name: 'Выполненные работы' })).toBeEnabled();
});

it('после одновременного назначения можно только принять нового мастера', async () => {
	const { ontake } = show(5, 'Борис', true);
	expect(screen.queryByRole('button', { name: 'Оставить моё' })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Взять новое' }));
	expect(ontake).toHaveBeenCalledWith('master_user_id');
});

it('при выкупе ячейка остаётся занятой, освободить её можно только явно', async () => {
	permissions.add('stock_view');
	vi.mocked(listStockRacks).mockResolvedValue([rack(2, 'B', 2, 4)]);
	const { save } = show(null, '', false, {
		status_id: 4,
		settlement: settlement('buyout', { buyout: 400_000 }),
		storage_cell: { rack_id: 2, shelf: 2, cell: 4 }
	});
	const release = await screen.findByRole('button', { name: /Освободить ячейку B-2-4/ });
	expect(save).not.toHaveBeenCalled();
	await userEvent.click(release);
	await waitFor(() => expect(save).toHaveBeenCalledWith({ storage_cell: null }));
});
