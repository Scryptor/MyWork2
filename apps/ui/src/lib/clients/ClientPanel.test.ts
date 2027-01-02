import { cleanup, render, screen } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { ServerInfo } from '$api/ServerInfo';
import { app } from '#lib/app/context.svelte.js';
import * as clients from '#lib/api/clients.js';
import { client, user } from '#lib/app/fixtures.test-helper.js';
import ClientPanel from './ClientPanel.svelte';
import { emitClientChanged } from './events.js';

vi.mock('$app/navigation', () => ({ beforeNavigate: vi.fn(), goto: vi.fn() }));
vi.mock('#lib/api/client.js', async (original) => ({
	...(await original<typeof import('#lib/api/client.js')>()),
	request: async (_method: string, path: string) => {
		if (path === '/clients/7') return client(7);
		if (path === '/devices' || path === '/orders') return { items: [], total: 0 };
		return [];
	}
}));

afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
	app.reset();
});

it.each([
	[false, 'Похожих клиентов нет'],
	[true, 'Не удалось проверить похожих клиентов']
] as const)(
	'показывает результат явного поиска похожих в карточке, ошибка %s',
	async (failed, text) => {
		app.set({
			server: {} as ServerInfo,
			me: user(),
			statuses: [],
			points: [],
			settings: {} as AppSettings
		});
		const similar = vi.spyOn(clients, 'similarClients');
		if (failed) similar.mockRejectedValueOnce(new Error('Ошибка сети'));
		else similar.mockResolvedValueOnce([]);
		const props = { clientId: 7, orderBack: vi.fn(), onclose: vi.fn(), onopenclient: vi.fn() };
		const view = render(ClientPanel, props, { wrapper: Tooltip.Provider });
		await screen.findByRole('textbox', { name: 'ФИО' });
		expect(screen.queryByText(text)).not.toBeInTheDocument();
		await view.rerender({ showSimilar: true });
		expect(await screen.findByText(text)).toBeVisible();
		expect(similar).toHaveBeenCalledExactlyOnceWith(7);
	}
);

it('переходит к устройствам при открытии и сохраняет фокус поля при обновлении клиента', async () => {
	app.set({
		server: {} as ServerInfo,
		me: user(),
		statuses: [],
		points: [],
		settings: {} as AppSettings
	});
	Element.prototype.scrollIntoView ??= () => {};
	const scroll = vi.spyOn(Element.prototype, 'scrollIntoView');
	render(
		ClientPanel,
		{ clientId: 7, showDevices: true, orderBack: vi.fn(), onclose: vi.fn(), onopenclient: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	const name = await screen.findByRole('textbox', { name: 'ФИО' });
	expect(document.activeElement).toHaveTextContent('Устройства клиента');
	expect(scroll).toHaveBeenCalledOnce();
	name.focus();
	expect(name).toHaveFocus();
	emitClientChanged(client(7, { version: 2, address: 'Новый адрес' }));
	await tick();
	expect(screen.getByRole('textbox', { name: 'Адрес' })).toHaveValue('Новый адрес');
	expect(name).toHaveFocus();
	expect(scroll).toHaveBeenCalledOnce();
});
