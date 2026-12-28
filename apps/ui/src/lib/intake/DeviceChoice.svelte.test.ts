import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { DeviceVisit } from '$api/DeviceVisit';
import { deviceHistory } from '#lib/api/devices.js';
import { device } from '#lib/app/fixtures.test-helper.js';
import { applyDevice, emptyDraft } from './draft.js';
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
function show(visits: DeviceVisit[]) {
	const d = device();
	const state = $state({
		draft: emptyDraft({ default_master_user_id: null, default_warranty: '' } as AppSettings, [])
	});
	state.draft.clientId = 7;
	applyDevice(state.draft, d);
	vi.mocked(deviceHistory).mockResolvedValue({ device: d, visits, note: '' });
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
});

it('при переходе от гарантии по чужому заказу к повтору подставляет только ремонт текущего клиента', async () => {
	const draft = show([previous, own]);
	await choose('Проверка гарантии');
	await userEvent.click(screen.getByRole('combobox', source));
	await userEvent.click(option(/Другой клиент · № 16/));
	await choose('Повтор неисправности');
	expect(draft.device).toMatchObject({ warranty: false, related_order_id: 18 });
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
