import { render, screen, waitFor, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';

// «Справочники» as a page. Without «settings_manage» (an imported user, or a role of plan 8) the screen only shows: no form, no
// boxes, no buttons, no handles and not a single write request. The counts need the right too: the server
// refuses them, and the screen then does not know them — it does not say «в 0 заказах».
const api = vi.hoisted(() => ({
	listDictionary: vi.fn(),
	dictionaryUsage: vi.fn(),
	addDictionaryItem: vi.fn(),
	updateDictionaryItem: vi.fn(),
	deleteDictionaryItem: vi.fn(),
	reorderDictionary: vi.fn(),
	renameDictionaryItem: vi.fn(),
	dictionaryStockPreview: vi.fn(),
	mergeDictionary: vi.fn()
}));
vi.mock('#lib/api/catalogs.js', () => api);
const page = vi.hoisted(() => ({
	url: new URL('http://localhost/settings/dictionaries?kind=brand')
}));
vi.mock('$app/state', async () => {
	const { SvelteURL } = await import('svelte/reactivity');
	page.url = new SvelteURL(page.url.href);
	return { page };
});
const nav = {
	get kind() {
		return page.url.searchParams.get('kind')!;
	},
	set kind(k: string) {
		page.url.searchParams.set('kind', k);
	}
};
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (p: string) => `/${p}` }));
const rights = vi.hoisted(() => ({
	manage: false,
	stockEdit: true,
	stockView: true,
	users: true,
	refreshCatalogs: vi.fn(async () => {})
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: (p: string) =>
			p === 'users_manage'
				? rights.users
				: p === 'stock_edit'
					? rights.stockEdit
					: p === 'stock_view'
						? rights.stockView
						: rights.manage,
		refreshCatalogs: rights.refreshCatalogs
	}
}));

import { toast } from '#lib/ui/toast/toast.svelte.js';
import Page from './DictionariesPageHarness.test-helper.svelte';

const item = (id: number, value: string, archived = false) => ({
	id,
	kind: nav.kind,
	value,
	sort_order: id,
	archived
});

const t403 = 'Недостаточно прав';
const forbidden = () =>
	new ApiError(403, 'forbidden', t403, {
		code: 'forbidden',
		message: t403,
		fields: [],
		current_version: null,
		permission: 'settings_manage',
		retry_after_secs: null,
		diagnostics: []
	});

beforeEach(() => {
	for (const f of Object.values(api)) f.mockReset();
	rights.manage = false;
	rights.stockEdit = true;
	rights.stockView = true;
	api.dictionaryStockPreview.mockResolvedValue({ from: 'Alpha', token: 'empty', items: [] });
	rights.users = true;
	rights.refreshCatalogs.mockClear();
	nav.kind = 'brand';
	api.listDictionary.mockResolvedValue([item(1, 'Alpha'), item(2, 'Beta'), item(3, 'Old', true)]);
	api.dictionaryUsage.mockRejectedValue(forbidden());
});

describe('«Справочники» without «settings_manage»', () => {
	it('shows the values, but no counts and nothing to change them with', async () => {
		render(Page);
		expect(await screen.findByText('Alpha')).toBeInTheDocument();
		expect(screen.getByText('Old')).toBeInTheDocument();
		expect(api.listDictionary).toHaveBeenCalledExactlyOnceWith('brand', true);
		expect(api.dictionaryUsage).not.toHaveBeenCalled();
		expect(screen.queryAllByText(/^в \d+ заказ/)).toHaveLength(0);
		expect(screen.queryByText(t403)).not.toBeInTheDocument();

		expect(screen.queryByRole('textbox', { name: 'Добавить значение' })).not.toBeInTheDocument();
		expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
		for (const name of [
			'В архив',
			'Вернуть',
			'Удалить',
			'Объединить выбранные',
			'Привести написание в заказах'
		]) {
			expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
		}
		// The handles of the SortableList, and the value that would be edited in place.
		expect(screen.queryByRole('button', { name: /^Переместить/ })).not.toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Alpha' })).not.toBeInTheDocument();
		expect(screen.getByText('Изменять настройки может администратор')).toBeInTheDocument();
		await userEvent.type(screen.getByRole('textbox', { name: 'Найти' }), 'beta');
		expect(screen.getByText('Beta')).toBeVisible();
		expect(screen.queryByText('Alpha')).toBeNull();
		expect(screen.queryByText('Old')).toBeNull();
		expect(api.listDictionary).toHaveBeenCalledOnce();
		for (const name of [
			'addDictionaryItem',
			'updateDictionaryItem',
			'deleteDictionaryItem',
			'reorderDictionary',
			'renameDictionaryItem',
			'mergeDictionary'
		] as const) {
			expect(api[name]).not.toHaveBeenCalled();
		}
	});
});

describe('«Справочники» when the counts cannot be read', () => {
	it('an administrator sees no counts and no «Удалить»: a value may still be in orders', async () => {
		rights.manage = true;
		api.dictionaryUsage.mockRejectedValue(new TypeError('Failed to fetch'));
		render(Page);
		expect(await screen.findByRole('button', { name: 'Alpha' })).toBeInTheDocument();
		await waitFor(() => expect(api.dictionaryUsage).toHaveBeenCalled());
		expect(screen.queryAllByText(/^в \d+ заказ/)).toHaveLength(0);
		expect(screen.getAllByRole('button', { name: 'В архив' })).toHaveLength(2);
		expect(screen.queryByRole('button', { name: 'Удалить' })).not.toBeInTheDocument();
	});
});

describe('«Справочники» for an administrator', () => {
	beforeEach(() => {
		rights.manage = true;
		api.dictionaryUsage.mockResolvedValue([]);
	});

	it('не отправляет повторный Enter и не сбрасывает следующее название после добавления', async () => {
		const pending = Promise.withResolvers<unknown>();
		api.addDictionaryItem.mockReturnValue(pending.promise);
		render(Page);
		await screen.findByText('Alpha');
		const input = screen.getByRole('textbox', { name: 'Добавить значение' });
		await userEvent.type(input, 'Тестовый бренд{Enter}{Enter}');
		expect.soft(api.addDictionaryItem).toHaveBeenCalledOnce();
		await userEvent.clear(input);
		await userEvent.type(input, 'Следующий');
		api.listDictionary.mockResolvedValue([item(8, 'Тестовый бренд')]);
		pending.resolve(item(8, 'Тестовый бренд'));
		await screen.findByRole('button', { name: 'Тестовый бренд' });
		await tick();
		expect(input).toHaveValue('Следующий');
	});

	it.each([true, false])('поздний ответ по бренду не трогает поле цвета (успех %s)', async (ok) => {
		const pending = Promise.withResolvers<unknown>();
		api.addDictionaryItem.mockReturnValueOnce(pending.promise);
		render(Page);
		await screen.findByText('Alpha');
		const input = screen.getByRole('textbox', { name: 'Добавить значение' });
		await userEvent.type(input, 'Пробное{Enter}');
		api.listDictionary.mockResolvedValue([item(9, 'Белый')]);
		nav.kind = 'color';
		await screen.findByText('Белый');
		expect(input).toHaveValue('');
		await userEvent.type(input, 'Красный');
		if (ok) pending.resolve(item(8, 'Пробное'));
		else pending.reject(new ApiError(503, 'unavailable', 'Бренд не добавлен', null));
		if (!ok)
			await waitFor(() => expect(toast.items.map((t) => t.message)).toContain('Бренд не добавлен'));
		await userEvent.tab();
		expect(input).toHaveValue('Красный');
		expect(screen.queryByText('Бренд не добавлен')).toBeNull();
		await userEvent.click(input);
		await userEvent.keyboard('{Enter}');
		expect(api.addDictionaryItem).toHaveBeenLastCalledWith('color', 'Красный');
	});

	it('has no «Мастера» section: masters are users, with a link to «Пользователи»', async () => {
		render(Page);
		await screen.findByText('Alpha');
		expect(screen.queryByRole('button', { name: 'Мастера' })).not.toBeInTheDocument();
		expect(screen.getByText(/Мастера теперь — пользователи с отметкой «Мастер»/)).toBeVisible();
		expect(screen.getByRole('link', { name: 'Пользователи' })).toHaveAttribute(
			'href',
			'/settings/users'
		);
	});

	it('an old address with ?kind=master opens the first dictionary', async () => {
		nav.kind = 'master';
		render(Page);
		expect(await screen.findByText('Alpha')).toBeInTheDocument();
		expect(api.listDictionary.mock.calls[0]?.[0]).toBe('device_type');
	});

	it('the link to «Пользователи» is only for those who manage users', async () => {
		rights.users = false;
		render(Page);
		await screen.findByText('Alpha');
		expect(screen.getByText(/Мастера теперь — пользователи с отметкой «Мастер»/)).toBeVisible();
		expect(screen.queryByRole('link', { name: 'Пользователи' })).not.toBeInTheDocument();
	});

	it('«Типы запчастей» count the items of the stock and change them «на складе»', async () => {
		nav.kind = 'part_type';
		api.listDictionary.mockResolvedValue([item(1, 'Дисплей'), item(2, 'Шлейф')]);
		api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 2 }]);
		render(Page);
		expect(await screen.findByText('в 2 позициях склада')).toBeInTheDocument();
		expect(screen.queryAllByText(/^в \d+ заказ/)).toHaveLength(0);
		expect(api.listDictionary.mock.calls[0]?.[0]).toBe('part_type');
		expect(screen.getByRole('button', { name: 'Типы запчастей' })).toHaveAttribute(
			'aria-current',
			'page'
		);
		for (const name of ['Дисплей', 'Шлейф']) {
			await userEvent.click(screen.getByRole('checkbox', { name: `Выбрать „${name}“` }));
		}
		await userEvent.click(screen.getByRole('button', { name: 'Объединить выбранные' }));
		const dialog = await screen.findByRole('dialog', { name: 'Объединить значения' });
		expect(within(dialog).getByRole('checkbox', { name: 'Заменить и на складе' })).toBeChecked();
	});

	it('a brand is not a default: nothing more is read', async () => {
		api.listDictionary.mockResolvedValue([item(1, 'Alpha')]);
		api.updateDictionaryItem.mockResolvedValue(item(1, 'Omega'));
		render(Page);
		await userEvent.click(await screen.findByRole('button', { name: 'Alpha' }));
		await userEvent.type(screen.getByRole('textbox', { name: 'Значение „Alpha“' }), 'X{Enter}');
		await waitFor(() => expect(api.updateDictionaryItem).toHaveBeenCalled());
		expect(rights.refreshCatalogs).not.toHaveBeenCalled();
	});

	it('«Привести написание в заказах» only for a value in use: renames it to itself in the orders', async () => {
		api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 3 }]);
		api.renameDictionaryItem.mockResolvedValue({ item: item(1, 'Alpha'), records_changed: 2 });
		render(Page);
		const align = await screen.findAllByRole('button', { name: 'Привести написание в заказах' });
		// Alpha is used by 3 orders; Beta and the archived Old by none.
		expect(align).toHaveLength(1);
		await userEvent.click(align[0]!);
		await waitFor(() =>
			expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
				value: 'Alpha',
				in_orders: true
			})
		);
		await waitFor(() =>
			expect(toast.items.map((x) => x.message)).toContain('Приведено: изменено 2 заказа')
		);
	});

	it.each([
		['part_type', 'на складе', 'Дисплей', '2 позиции склада'],
		['client_source', 'у клиентов', 'Интернет', '2 клиента']
	])(
		'%s: «Привести написание %s» changes the records the value is counted in',
		async (kind, where, value, changed) => {
			nav.kind = kind;
			api.listDictionary.mockResolvedValue([item(1, value), item(2, 'Другое')]);
			api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 3 }]);
			api.renameDictionaryItem.mockResolvedValue({ item: item(1, value), records_changed: 2 });
			render(Page);
			const align = await screen.findAllByRole('button', { name: `Привести написание ${where}` });
			expect(align).toHaveLength(1);
			expect(
				screen.queryByRole('button', { name: 'Привести написание в заказах' })
			).not.toBeInTheDocument();
			await userEvent.click(align[0]!);
			await waitFor(() =>
				expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, { value, in_orders: true })
			);
			await waitFor(() =>
				expect(toast.items.map((x) => x.message)).toContain(`Приведено: изменено ${changed}`)
			);
		}
	);

	it('merges what the dialog shows: a value archived meanwhile stays out', async () => {
		api.listDictionary.mockResolvedValue([item(1, 'Alpha'), item(2, 'Beta'), item(3, 'Gamma')]);
		api.updateDictionaryItem.mockResolvedValue(item(2, 'Beta 2'));
		api.mergeDictionary.mockResolvedValue({ item: item(1, 'Alpha'), records_changed: 0 });
		render(Page);
		for (const name of ['Alpha', 'Beta', 'Gamma']) {
			await userEvent.click(await screen.findByRole('checkbox', { name: `Выбрать „${name}“` }));
		}
		// Somebody else archives «Gamma»; the list is read again after a rename here.
		api.listDictionary.mockResolvedValue([
			item(1, 'Alpha'),
			item(2, 'Beta 2'),
			item(3, 'Gamma', true)
		]);
		await userEvent.click(screen.getByRole('button', { name: 'Beta' }));
		await userEvent.type(screen.getByRole('textbox', { name: 'Значение „Beta“' }), ' 2{Enter}');
		expect(await screen.findByRole('button', { name: 'Beta 2' })).toBeInTheDocument();

		await userEvent.click(screen.getByRole('button', { name: 'Объединить выбранные' }));
		const dialog = await screen.findByRole('dialog', { name: 'Объединить значения' });
		expect(within(dialog).queryByText('Gamma')).not.toBeInTheDocument();
		await userEvent.click(within(dialog).getByRole('radio', { name: /Alpha/ }));
		await userEvent.click(within(dialog).getByRole('button', { name: 'Объединить' }));
		await waitFor(() =>
			expect(api.mergeDictionary).toHaveBeenCalledWith('brand', {
				target_id: 1,
				source_ids: [2],
				in_orders: true
			})
		);
	});
});

describe('shared dictionaries and stock', () => {
	beforeEach(() => {
		rights.manage = true;
		api.dictionaryUsage.mockResolvedValue([]);
		api.dictionaryStockPreview.mockResolvedValue({
			from: 'Alpha',
			token: 'preview',
			items: [{ id: 42, display_name: 'Фильтр' }]
		});
		api.renameDictionaryItem.mockResolvedValue({
			item: item(1, 'AlphaX'),
			records_changed: 0,
			stock_changed: 1
		});
	});

	async function openRename() {
		render(Page);
		await userEvent.click(await screen.findByRole('button', { name: 'Alpha' }));
		await userEvent.type(screen.getByRole('textbox', { name: 'Значение „Alpha“' }), 'X{Enter}');
		return within(await screen.findByRole('dialog', { name: /Переименовать/ }));
	}
	it('shows affected stock without orders and requires a separate selection', async () => {
		const dialog = await openRename();
		expect(dialog.getByText(/Фильтр/)).toBeVisible();
		const stock = dialog.getByRole('checkbox', { name: 'И в 1 позиции склада' });
		expect(stock).not.toBeChecked();
		await userEvent.click(stock);
		await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
		await waitFor(() =>
			expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
				value: 'AlphaX',
				in_orders: false,
				stock_preview: 'preview'
			})
		);
	});
	it.each(['stockEdit', 'stockView'] as const)(
		'без %s переименовывает тип только в справочнике',
		async (right) => {
			rights[right] = false;
			nav.kind = 'part_type';
			api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 3 }]);
			const dialog = await openRename();
			expect(dialog.queryByRole('checkbox')).toBeNull();
			await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
			await waitFor(() =>
				expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
					value: 'AlphaX',
					in_orders: false
				})
			);
			expect(screen.queryByRole('button', { name: 'Привести написание на складе' })).toBeNull();
		}
	);

	it('без права менять позиции склада объединяет типы только в справочнике', async () => {
		rights.stockEdit = false;
		nav.kind = 'part_type';
		api.listDictionary.mockResolvedValue([item(1, 'Дисплей'), item(2, 'Экран')]);
		api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 2 }]);
		api.mergeDictionary.mockResolvedValue({ item: item(1, 'Дисплей'), records_changed: 0 });
		render(Page);
		await screen.findByText('в 2 позициях склада');
		expect(screen.queryByRole('button', { name: 'Привести написание на складе' })).toBeNull();
		for (const name of ['Дисплей', 'Экран']) {
			await userEvent.click(screen.getByRole('checkbox', { name: `Выбрать „${name}“` }));
		}
		await userEvent.click(screen.getByRole('button', { name: 'Объединить выбранные' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Объединить значения' }));
		expect(dialog.queryByRole('checkbox')).toBeNull();
		await userEvent.click(dialog.getByRole('radio', { name: /Дисплей/ }));
		await userEvent.click(dialog.getByRole('button', { name: 'Объединить' }));
		await waitFor(() =>
			expect(api.mergeDictionary).toHaveBeenCalledWith('part_type', {
				target_id: 1,
				source_ids: [2],
				in_orders: false
			})
		);
	});

	it('without stock_edit shows the preview but cannot rewrite those positions', async () => {
		rights.stockEdit = false;
		const dialog = await openRename();
		expect(dialog.getByText(/Фильтр/)).toBeVisible();
		expect(dialog.getByRole('checkbox', { name: 'И в 1 позиции склада' })).toBeDisabled();
		await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
		await waitFor(() =>
			expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
				value: 'AlphaX',
				in_orders: false
			})
		);
	});
	it('does not request stock without stock_view and still allows order changes', async () => {
		rights.stockView = false;
		api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 1 }]);
		const dialog = await openRename();
		expect(api.dictionaryStockPreview).not.toHaveBeenCalled();
		expect(dialog.getByRole('checkbox', { name: 'И в 1 заказе' })).toBeChecked();
		expect(dialog.queryByText(/Фильтр/)).not.toBeInTheDocument();
	});
	const stalePreview = () =>
		new ApiError(422, 'validation', 'Ошибка', {
			code: 'validation',
			message: 'Ошибка',
			fields: [{ field: 'stock_preview', code: 'stale', message: 'Список изменился' }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		});

	it.each([404, 405])(
		'на старом сервере без просмотра склада (%i) остаётся переименование в заказах',
		async (status) => {
			api.dictionaryUsage.mockResolvedValue([{ id: 1, count: 1 }]);
			api.dictionaryStockPreview.mockRejectedValueOnce(
				new ApiError(status, 'not_found', 'Нет такого адреса API', null)
			);
			api.renameDictionaryItem.mockResolvedValueOnce({
				item: item(1, 'AlphaX'),
				records_changed: 1
			});
			const dialog = await openRename();
			expect(dialog.getByRole('checkbox', { name: 'И в 1 заказе' })).toBeChecked();
			expect(dialog.queryByText(/склада/)).not.toBeInTheDocument();
			await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
			await waitFor(() =>
				expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
					value: 'AlphaX',
					in_orders: true
				})
			);
		}
	);

	it('не продолжает переименование при отказе в доступе к просмотру склада', async () => {
		api.dictionaryStockPreview.mockRejectedValueOnce(forbidden());
		render(Page);
		await userEvent.click(await screen.findByRole('button', { name: 'Alpha' }));
		await userEvent.type(screen.getByRole('textbox', { name: 'Значение „Alpha“' }), 'X{Enter}');
		await waitFor(() => expect(toast.items.map((t) => t.message)).toContain(t403));
		expect(api.updateDictionaryItem).not.toHaveBeenCalled();
		expect(api.renameDictionaryItem).not.toHaveBeenCalled();
	});

	it('после выбора склада ошибка повторного просмотра не снимает флажок и не запускает замену без склада', async () => {
		const dialog = await openRename();
		const stock = dialog.getByRole('checkbox', { name: 'И в 1 позиции склада' });
		await userEvent.click(stock);
		api.renameDictionaryItem.mockRejectedValueOnce(stalePreview());
		api.dictionaryStockPreview.mockRejectedValueOnce(
			new ApiError(404, 'not_found', 'Нет такого адреса API', null)
		);
		await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
		expect(await dialog.findByText('Нет такого адреса API')).toBeVisible();
		expect(stock).toBeChecked();
		expect(api.renameDictionaryItem).toHaveBeenCalledTimes(1);
		expect(api.renameDictionaryItem).toHaveBeenCalledWith(1, {
			value: 'AlphaX',
			in_orders: false,
			stock_preview: 'preview'
		});
		expect(api.updateDictionaryItem).not.toHaveBeenCalled();
	});

	it('requires a new selection after a concurrent stock edit', async () => {
		const dialog = await openRename();
		const stock = dialog.getByRole('checkbox', { name: 'И в 1 позиции склада' });
		await userEvent.click(stock);
		api.renameDictionaryItem.mockRejectedValueOnce(stalePreview());
		api.dictionaryStockPreview.mockResolvedValueOnce({
			from: 'Alpha',
			token: 'updated',
			items: [{ id: 42, display_name: 'Фильтр новый', version: 2 }]
		});
		await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
		expect(await dialog.findByText(/Фильтр новый/)).toBeVisible();
		expect(stock).not.toBeChecked();
		expect(dialog.getByText(/Список позиций изменился/)).toBeVisible();
		await userEvent.click(stock);
		await userEvent.click(dialog.getByRole('button', { name: 'Переименовать' }));
		await waitFor(() =>
			expect(api.renameDictionaryItem).toHaveBeenLastCalledWith(1, {
				value: 'AlphaX',
				in_orders: false,
				stock_preview: 'updated'
			})
		);
	});
});
