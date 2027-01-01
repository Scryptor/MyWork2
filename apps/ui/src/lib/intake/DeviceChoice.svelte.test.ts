import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { DeviceVisit } from '$api/DeviceVisit';
import { deviceHistory } from '#lib/api/devices.js';
import { device } from '#lib/app/fixtures.test-helper.js';
import { applyDevice, emptyDraft, parseDraft, type IntakeDraft } from './draft.js';
import DeviceChoice from './DeviceChoice.svelte';

vi.mock('#lib/api/devices.js', () => ({ deviceHistory: vi.fn() }));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { can: () => true } }));

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
afterEach(() => vi.mocked(deviceHistory).mockReset());

const previous: DeviceVisit = {
	order_id: 16,
	version: 4,
	received_at: '2026-10-10T12:00:00',
	issued_at: '2026-10-14T10:00:00',
	status: 'Выдан',
	other_client: true,
	can_reference: true,
	warranty_until: null,
	related_order_id: null,
	warranty_state: null,
	details: {
		malfunction: 'Чужая жалоба',
		work_done: 'Чужой ремонт',
		warranty: 'Чужой срок',
		conclusion: '',
		price: null
	}
};
const own = {
	...previous,
	order_id: 18,
	other_client: false,
	details: { ...previous.details!, work_done: 'Дисплей' }
};
const settings = { default_master_user_id: null, default_warranty: '' } as AppSettings;
function show(visits: DeviceVisit[], stored?: IntakeDraft) {
	const d = device();
	const state = $state({
		draft: stored ? parseDraft(JSON.stringify(stored), settings, []) : emptyDraft(settings, [])
	});
	if (!stored) {
		state.draft.clientId = 7;
		applyDevice(state.draft, d);
	}
	vi.mocked(deviceHistory).mockResolvedValue({
		device: d,
		visits,
		note: '',
		serial_matches: visits.includes(own)
			? [
					{
						device_id: 'other',
						order_id: 19,
						version: 1,
						received_at: own.received_at,
						device_type: d.device_type,
						brand: d.brand,
						model: d.model,
						serial: d.serial,
						malfunction: 'Другая карточка',
						work_done: ''
					}
				]
			: []
	});
	render(
		DeviceChoice,
		{
			get draft() {
				return state.draft;
			},
			set draft(next) {
				state.draft = next;
			},
			revision: 1,
			onopen: vi.fn()
		},
		{ wrapper: Tooltip.Provider }
	);
	return state.draft;
}

const reason = { name: 'Причина обращения' };
const source = { name: /^Исходный заказ/ };
const option = (text: string | RegExp) => screen.getByText(text, { selector: '[role="option"]' });
async function choose(label: string) {
	await userEvent.click(await screen.findByRole('combobox', reason));
	await userEvent.click(option(label));
}

it('единственный ремонт прежнего владельца доступен только для явного выбора по гарантии', async () => {
	const draft = show([previous]);
	await userEvent.click(await screen.findByRole('combobox', reason));
	expect(option('Повтор неисправности')).toHaveAttribute('data-disabled');
	await userEvent.click(option('Проверка гарантии'));
	const select = screen.getByRole('combobox', source);
	expect(select).toHaveTextContent('Выберите ремонт');
	expect(draft.needsSource).toBe(true);
	expect(draft.device?.related_order_id).toBeNull();
	await userEvent.click(select);
	await userEvent.click(option(/Другой клиент · № 16/));
	expect(screen.queryByText(/Чуж/)).toBeNull();
	expect(draft.device).toMatchObject({ warranty: true, related_order_id: 16, related_version: 4 });
	expect(draft.needsSource).toBe(false);
	expect(draft.confirmedSource).toEqual({ clientId: 7, deviceId: device().id, orderId: 16 });
});

it('при переходе от гарантии по чужому заказу к повтору подставляет только ремонт текущего клиента', async () => {
	const draft = show([previous, own]);
	await choose('Проверка гарантии');
	await userEvent.click(screen.getByRole('combobox', source));
	expect(screen.queryByText(/№ 19/, { selector: '[role="option"]' })).toBeNull();
	await userEvent.click(option(/Другой клиент · № 16/));
	await choose('Повтор неисправности');
	expect(draft.device).toMatchObject({ warranty: false, related_order_id: 18 });
	expect(draft.confirmedSource).toBeNull();
	expect(screen.getByRole('combobox', source)).toHaveTextContent('Дисплей');
	await userEvent.click(screen.getByRole('combobox', source));
	expect(screen.queryByText(/№ 16/, { selector: '[role="option"]' })).toBeNull();
});

it('смена клиента снимает основание повтора до ответа истории нового владельца', async () => {
	const draft = show([own]);
	await choose('Повтор неисправности');
	expect(draft.device?.related_order_id).toBe(18);
	vi.mocked(deviceHistory).mockReturnValueOnce(new Promise(() => {}));
	draft.clientId = 8;
	await waitFor(() =>
		expect(deviceHistory).toHaveBeenLastCalledWith(18, { client_id: 8 }, expect.any(AbortSignal))
	);
	expect(draft.device?.related_order_id).toBeNull();
	expect(draft.device?.related_version).toBeUndefined();
	expect(draft.needsSource).toBe(true);
});

it('в сохранённом повторе больше нельзя принять ремонт, который перешёл другому клиенту', async () => {
	const draft = show([previous, own]);
	draft.device = { ...draft.device!, related_order_id: 16, related_version: 4 };
	await screen.findByRole('combobox', reason);
	expect(draft.device?.related_order_id).toBeNull();
	expect(draft.needsSource).toBe(true);
	expect(screen.getByRole('combobox', source)).toHaveTextContent('Выберите ремонт');
});

it.each([
	{ saved: 'автоматически', explicit: false, foreign: true },
	{ saved: 'вручную', explicit: true, foreign: true },
	{ saved: 'по своему заказу', explicit: false, foreign: false }
])(
	'восстанавливает гарантию, выбранную $saved, с проверкой владельца',
	async ({ explicit, foreign }) => {
		const old = emptyDraft(settings, []);
		old.clientId = 7;
		applyDevice(old, device());
		const visit = foreign ? previous : own;
		old.device = {
			...old.device!,
			warranty: true,
			related_order_id: visit.order_id,
			related_version: 4
		};
		if (explicit) old.confirmedSource = { clientId: 7, deviceId: device().id, orderId: 16 };
		const draft = show([previous, own], old);
		const select = await screen.findByRole('combobox', source);
		expect(draft.device?.warranty).toBe(true);
		if (foreign && !explicit) {
			expect(select).toHaveTextContent('Выберите ремонт');
			expect(draft.device?.related_order_id).toBeNull();
			expect(draft.device?.related_version).toBeUndefined();
			expect(draft.needsSource).toBe(true);
		} else {
			expect(select).toHaveTextContent(foreign ? 'Другой клиент · № 16' : 'Дисплей');
			expect(draft.device?.related_order_id).toBe(visit.order_id);
			expect(draft.needsSource).toBe(false);
		}
	}
);
