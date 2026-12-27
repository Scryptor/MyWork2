import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { FirmLink } from '$api/FirmLink';
import type { SettingsPatch } from '$api/SettingsPatch';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import FirmLinks from './FirmLinksHarness.test-helper.svelte';
import { createSettingsEditor, type SettingsEditor } from './settings-editor.svelte.js';

const LINKS: FirmLink[] = [
	{ id: 'telegram', name: 'Telegram', url: 'https://t.example/x', enabled: true },
	{ id: 'link_site', name: 'Сайт', url: 'https://site.example', enabled: true },
	{ id: 'link_vk', name: 'ВК', url: 'https://vk.example', enabled: true }
];

// The server's settings: a save becomes them, as after the answer and `refreshCatalogs`.
const app = vi.hoisted(() => ({
	settings: { firm_links: [] as FirmLink[], status_url: '' },
	can: () => true
}));
vi.mock('#lib/app/context.svelte.js', () => ({ app }));

let editor: SettingsEditor;
let save: ReturnType<typeof vi.fn<(patch: SettingsPatch) => Promise<AppSettings>>>;

function setup() {
	app.settings.firm_links = LINKS.map((l) => ({ ...l }));
	save = vi.fn(async (patch: SettingsPatch) => {
		if (patch.firm_links) app.settings.firm_links = patch.firm_links;
		return app.settings as AppSettings;
	});
	editor = createSettingsEditor({
		can: () => true,
		refreshAccess: async () => {},
		settings: () => app.settings as AppSettings,
		save,
		refresh: async () => {}
	});
	return render(FirmLinks, { editor });
}

const names = () => screen.getAllByRole('group').map((g) => g.getAttribute('aria-label'));
const lastSaved = () => save.mock.calls.at(-1)?.[0].firm_links?.map((l) => l.id);

afterEach(() => {
	editor.dispose();
	toast.clear();
});

describe('FirmLinks', () => {
	it('переход из поля ссылки не повторяет уже отклонённую запись', async () => {
		setup();
		save.mockRejectedValueOnce(new Error('Нет связи'));
		const field = within(screen.getByRole('group', { name: 'Сайт' })).getByRole('textbox', {
			name: 'Название'
		});
		await userEvent.type(field, ' мастерской');
		expect(await editor.flush()).toBe(false);
		await userEvent.tab();
		expect(save).toHaveBeenCalledTimes(1);
		expect(editor.pendingFields()).toEqual(['firm_links']);
		expect(field).toHaveValue('Сайт мастерской');
	});

	it('пробел в названии ссылки остаётся перед следующим словом после автосохранения', async () => {
		setup();
		save.mockImplementation(async (patch) => {
			app.settings.firm_links = patch.firm_links!.map((l) => ({
				...l,
				name: l.name.trim(),
				url: l.url.trim()
			}));
			return app.settings as AppSettings;
		});
		const field = within(screen.getByRole('group', { name: 'Сайт' })).getByRole('textbox', {
			name: 'Название'
		});
		await userEvent.clear(field);
		await userEvent.type(field, 'Наша ');
		await editor.flush();
		expect(app.settings.firm_links[1]?.name).toBe('Наша');
		await waitFor(() => expect(field).toHaveValue('Наша '));
		await userEvent.type(field, 'группа');
		await editor.flush();
		expect(field).toHaveValue('Наша группа');
		expect(save.mock.calls.at(-1)?.[0].firm_links?.[1]?.name).toBe('Наша группа');
	});

	it('показывает другой список, полученный с сервера', async () => {
		setup();
		save.mockImplementationOnce(async () => {
			app.settings.firm_links = [{ ...LINKS[1]!, name: 'Изменено в другом окне' }];
			return app.settings as AppSettings;
		});
		editor.edit('firm_links', LINKS);
		await editor.flush();
		await waitFor(() => expect(names()).toEqual(['Изменено в другом окне']));
	});

	it('сохраняет сайт статуса только после выхода из поля', async () => {
		setup();
		const field = screen.getByRole('textbox', { name: 'Сайт для проверки статуса заказа' });
		await userEvent.type(field, 'https://shop.example');
		expect(save).not.toHaveBeenCalled();
		await userEvent.tab();
		await waitFor(() => expect(save).toHaveBeenCalledWith({ status_url: 'https://shop.example' }));
	});

	it('после отказа телефона выход из адреса ждёт команды, Enter сохраняет оба поля', async () => {
		setup();
		save.mockRejectedValueOnce(new Error('Нет связи'));
		editor.edit('firm_phone', '123');
		expect(await editor.flush()).toBe(false);
		const field = screen.getByRole('textbox', { name: 'Сайт для проверки статуса заказа' });
		await userEvent.type(field, 'https://shop.example');
		await userEvent.tab();
		expect(save).toHaveBeenCalledTimes(1);
		expect(field).toHaveValue('https://shop.example');
		await userEvent.click(field);
		await userEvent.keyboard('{Enter}');
		expect(save).toHaveBeenNthCalledWith(2, {
			firm_phone: '123',
			status_url: 'https://shop.example'
		});
	});

	it('an own link deleted by mistake comes back to its place with its id by «Вернуть» of the toast', async () => {
		setup();
		const site = screen.getByRole('group', { name: 'Сайт' });
		await userEvent.click(within(site).getByRole('button', { name: 'Удалить ссылку' }));
		await waitFor(() => expect(lastSaved()).toEqual(['telegram', 'link_vk']));
		expect(names()).toEqual(['Telegram', 'ВК']);
		expect(await screen.findByText('Ссылка «Сайт» удалена')).toBeInTheDocument();

		await userEvent.click(screen.getByRole('button', { name: 'Вернуть' }));
		await waitFor(() => expect(lastSaved()).toEqual(['telegram', 'link_site', 'link_vk']));
		expect(save.mock.calls.at(-1)?.[0].firm_links?.[1]).toEqual(LINKS[1]);
		expect(names()).toEqual(['Telegram', 'Сайт', 'ВК']);
		expect(screen.queryByText('Ссылка «Сайт» удалена')).toBeNull();
	});

	it('leaving the list takes its toast away: «Вернуть» never writes from a closed page', async () => {
		const { unmount } = setup();
		const vk = screen.getByRole('group', { name: 'ВК' });
		await userEvent.click(within(vk).getByRole('button', { name: 'Удалить ссылку' }));
		await screen.findByText('Ссылка «ВК» удалена');
		unmount();
		expect(toast.items).toEqual([]);
	});
});
