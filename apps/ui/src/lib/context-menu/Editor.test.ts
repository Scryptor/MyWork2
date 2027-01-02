import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { getMenuPreferences, putMenuPreferences } from '#lib/api/context-menus.js';
import { confirmSessionEnd } from '#lib/app/session-reset.js';
import { workspaceKeys } from '#lib/design/workspace-keys.svelte.js';
import { downloadText } from '#lib/platform/download.js';
import { SETTINGS_SECTIONS } from '#lib/settings/sections.js';
import type { LeaveNavigation } from '#lib/navigation/leave-guard.svelte.js';
import { defaults } from './catalog.js';
import { menuPreferences } from './preferences.svelte.js';
import type { MenuEntry, MenuProfile } from './types.js';
import Page from './MenuEditorHarness.test-helper.svelte';
import { useMenuLocks } from './locks.test-helper.js';

useMenuLocks();

const page = vi.hoisted(() => ({ url: new URL('http://localhost/settings/context-menus') }));
const navigation = vi.hoisted(() => ({ beforeNavigate: vi.fn(), goto: vi.fn() }));
vi.mock('$app/navigation', () => navigation);
vi.mock('$app/state', () => ({ page }));
vi.mock('#lib/app/context.svelte.js', async () => {
	const { STATUSES, user } = await import('#lib/app/fixtures.test-helper.js');
	return {
		app: {
			me: user({ permissions: [] }),
			can: () => false,
			statuses: [
				{ ...STATUSES[0], id: 31, name: 'Проверка' },
				{ ...STATUSES[0], id: 47, name: 'Старый', archived: true }
			]
		}
	};
});
vi.mock('#lib/api/context-menus.js', () => ({
	getMenuPreferences: vi.fn(),
	putMenuPreferences: vi.fn()
}));
vi.mock('#lib/platform/download.js', () => ({ downloadText: vi.fn() }));

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

const profile = (orders: MenuEntry[] = []): MenuProfile => ({
	version: 1,
	sections: { orders, clients: [] }
});
beforeEach(async () => {
	vi.resetAllMocks();
	localStorage.clear();
	page.url.search = '';
	await menuPreferences.load(null);
	await menuPreferences.save(profile());
});
afterEach(() => {
	menuPreferences.reset();
	workspaceKeys.reset();
	localStorage.clear();
});

const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => fireEvent.click(button(name));
const input = (name: string, value: string) =>
	fireEvent.input(screen.getByLabelText(name), { target: { value } });
const radio = (name: string) => fireEvent.click(screen.getByRole('radio', { name }));
async function select(name: string, label: string) {
	const box = screen.getByRole('combobox', { name });
	box.focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	await userEvent.click(options.find((item) => item.textContent?.trim() === label)!);
}
async function save() {
	await click('Сохранить');
	await screen.findByText('Меню сохранены');
}
async function upload(raw: string) {
	const file = new File([raw], 'menu.json', { type: 'application/json' });
	file.text = async () => raw;
	await fireEvent.change(screen.getByLabelText('Файл меню'), { target: { files: [file] } });
}

it('без права администрирования открывает личные настройки на разделе исходной строки', () => {
	expect(SETTINGS_SECTIONS.find((section) => section.label === 'Контекстные меню')?.href).toBe(
		'settings/context-menus'
	);
	page.url.search = '?section=clients';
	render(Page);
	expect(screen.getByRole('combobox', { name: 'Раздел меню' })).toHaveTextContent('Клиенты');
	expect(button('Новый шаблон')).toBeEnabled();
});

it('вставляет поле вместо выделения и сохраняет формулу без подстановки пробных данных', async () => {
	render(Page);
	await click('Новый шаблон');
	await input('Название пункта', 'Для проверки');
	await input('Текст шаблона', 'Код — …\n{заказ.внутренний_комментарий}');
	const template = screen.getByLabelText('Текст шаблона') as HTMLTextAreaElement;
	template.setSelectionRange(6, 7);
	await input('Поиск полей', 'ЗАКАЗ.пар');
	await click('Вставить «Пароль устройства»');
	expect(template.value).toBe('Код — {заказ.пароль}\n{заказ.внутренний_комментарий}');
	expect(template.selectionStart).toBe('Код — {заказ.пароль}'.length);
	expect(screen.getByLabelText('Пример сообщения')).toHaveTextContent('Код — 1234');
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Пропускать пустые строки' }));
	await fireEvent.click(screen.getByRole('checkbox', { name: 'Показывать перед копированием' }));
	await select('Значок', 'Звезда');
	await select('Показывать', 'Гарантийный заказ');
	await save();
	expect(menuPreferences.profile.sections.orders).toEqual([
		{
			kind: 'text',
			label: 'Для проверки',
			template: 'Код — {заказ.пароль}\n{заказ.внутренний_комментарий}',
			icon: 'star',
			when: 'warranty',
			omitEmpty: false,
			preview: true
		}
	]);
	await click('Экспорт');
	const raw = vi.mocked(downloadText).mock.calls[0]![1];
	expect(JSON.parse(raw)).toEqual(menuPreferences.profile);
	expect(raw).not.toContain('1234');
});

it('не вставляет поле сверх лимита, но позволяет заменить выделение точно до границы', async () => {
	render(Page);
	await click('Новый шаблон');
	const initial = 'я'.repeat(16_384);
	const token = '{заказ.номер}';
	await input('Текст шаблона', initial);
	const template = screen.getByLabelText('Текст шаблона') as HTMLTextAreaElement;
	template.setSelectionRange(1, token.length);
	await click('Вставить «Номер заказа»');
	expect(template.value.length).toBe(16_384);
	expect(template.value).toBe(initial);
	expect([template.selectionStart, template.selectionEnd]).toEqual([1, token.length]);
	expect(screen.getByRole('alert')).toHaveTextContent(/16 384/);

	template.setSelectionRange(1, 1 + token.length);
	await click('Вставить «Номер заказа»');
	expect(screen.queryByRole('alert')).toBeNull();
	await save();
	expect(menuPreferences.profile.sections.orders?.[0]).toMatchObject({
		template: 'я' + token + initial.slice(1 + token.length)
	});
});

it('добавляет отдельное поле, меняет порядок и сбрасывает только текущий раздел', async () => {
	render(Page);
	await radio('Поля');
	await input('Поиск полей', 'Все комментарии');
	await click('Добавить пункт «Все комментарии»');
	await click('Разделитель');
	await click('Выше');
	await select('Раздел меню', 'Клиенты');
	await click('Сбросить раздел');
	await select('Раздел меню', 'Заказы');
	await save();
	expect(menuPreferences.profile.sections).toEqual({
		orders: [
			{ kind: 'separator' },
			{ kind: 'text', label: 'Все комментарии', template: '{заказ.комментарии}' }
		]
	});
	await click('Удалить пункт');
	await click('Удалить пункт');
	await save();
	expect(menuPreferences.profile.sections.orders).toEqual([]);
});

it('даёт собрать подменю из вложенного шаблона и вынести активный статус в начало', async () => {
	render(Page);
	await click('Подменю');
	await input('Название пункта', 'Сервис');
	await radio('Шаблоны');
	await click('Добавить пункт «Скопировать для поставщика»');
	await radio('Команды');
	await input('Поиск команд', 'Статус');
	expect(screen.queryByText(/Старый/)).not.toBeInTheDocument();
	await click('Добавить пункт «Статус «Проверка»»');
	await select('Расположение', 'Основное меню');
	await click('Выше');
	await save();
	expect(menuPreferences.profile.sections.orders).toMatchObject([
		{ kind: 'command', action: 'status:31' },
		{
			kind: 'group',
			label: 'Сервис',
			children: [
				{
					kind: 'text',
					label: 'Скопировать для поставщика',
					template: expect.stringContaining('{заказ.цвет}')
				}
			]
		}
	]);
});

it('не назначает сочетание рабочего места или вложенной команды повторно', async () => {
	await menuPreferences.save(
		profile([
			{
				kind: 'group',
				label: 'Ещё',
				children: [{ kind: 'command', action: 'open', shortcut: 'Alt+8' }]
			}
		])
	);
	render(Page);
	await click('Добавить пункт «Открыть заказ»');
	await click('Назначить сочетание');
	for (const digit of ['1', '8', '9']) {
		await fireEvent.keyDown(button('Назначить сочетание'), {
			altKey: true,
			code: 'Digit' + digit,
			key: digit
		});
		if (digit !== '9') {
			const alert = screen.getByRole('alert');
			expect(alert).toHaveTextContent(/занято/);
			expect(alert).toHaveTextContent('Alt+' + digit);
			expect(alert).toHaveTextContent(digit === '1' ? 'Неисправность' : 'Открыть заказ');
		}
	}
	expect(screen.queryByRole('alert')).toBeNull();
	await save();
	expect(menuPreferences.profile.sections.orders?.at(-1)).toMatchObject({
		action: 'open',
		shortcut: 'Alt+9'
	});
});

it.each(['загрузка', 'импорт'])(
	'сочетание занято на другом компьютере — %s, экспорт и исправление',
	async (source) => {
		const raw = JSON.stringify(
			profile([
				{
					kind: 'text',
					label: 'Для согласования',
					template: '{заказ.номер}',
					shortcut: 'Alt+8'
				}
			])
		);
		workspaceKeys.change('help', 'Alt+8');
		if (source === 'загрузка') {
			vi.mocked(getMenuPreferences).mockResolvedValueOnce({ version: 2, document: raw });
			vi.mocked(putMenuPreferences).mockImplementationOnce(async (body) => ({
				...body,
				version: 3
			}));
			await menuPreferences.load(1);
		}
		render(Page);
		if (source === 'импорт') await upload(raw);
		await click('Экспорт');
		expect(downloadText).toHaveBeenCalledExactlyOnceWith('MyWork-context-menus.json', raw);
		const alert = screen.getByRole('alert');
		expect(alert).toHaveTextContent('Alt+8');
		expect(alert).toHaveTextContent('Заказы');
		expect(alert).toHaveTextContent('Для согласования');
		expect(alert).toHaveTextContent('Справка по клавишам');
		expect(button('Сохранить')).toBeDisabled();
		expect(putMenuPreferences).not.toHaveBeenCalled();
		await click('Для согласования');
		await click('Назначить сочетание');
		await fireEvent.keyDown(button('Назначить сочетание'), {
			altKey: true,
			key: '9',
			code: 'Digit9'
		});
		expect(screen.queryByRole('alert')).toBeNull();
		await save();
		expect(menuPreferences.profile.sections.orders?.[0]).toMatchObject({ shortcut: 'Alt+9' });
	}
);

it('отклоняет чужую команду без потери черновика и загружает проверенный файл только в редактор', async () => {
	render(Page);
	await click('Подменю');
	await input('Название пункта', 'Мои пункты');
	await upload('{"version":1,"sections":{"orders":[{"kind":"command","action":"run"}]}}');
	expect(await screen.findByRole('alert')).toHaveTextContent(/формат/);
	expect(screen.getByLabelText('Название пункта')).toHaveValue('Мои пункты');
	await upload('{"version":1,"sections":{"orders":[{"kind":"command","action":"delete"}]}}');
	await click('Заменить черновик');
	expect(await screen.findByRole('button', { name: 'Удалить заказ…' })).toBeEnabled();
	expect(menuPreferences.profile.sections.orders).toEqual([]);
	await save();
	expect(menuPreferences.profile.sections.orders).toEqual([{ kind: 'command', action: 'delete' }]);
});

async function server() {
	vi.mocked(getMenuPreferences).mockResolvedValueOnce({
		version: 4,
		document: JSON.stringify(profile())
	});
	await menuPreferences.load(1);
	render(Page);
	await click('Добавить пункт «Открыть заказ»');
}

it('при сбое записи не теряет черновик и даёт повторить сохранение', async () => {
	await server();
	vi.mocked(putMenuPreferences)
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null))
		.mockImplementationOnce(async (body) => ({ ...body, version: 5 }));
	await click('Сохранить');
	expect(await screen.findByRole('alert')).toHaveTextContent(/Нет связи/);
	expect(menuPreferences.profile.sections.orders).toEqual([]);
	await save();
	expect(menuPreferences.profile.sections.orders).toMatchObject([{ action: 'open' }]);
});

it('неподдерживаемая версия меню остаётся на сервере до явного подтверждения замены', async () => {
	vi.mocked(getMenuPreferences).mockResolvedValueOnce({
		version: 7,
		document: '{"version":2,"sections":{}}'
	});
	vi.mocked(putMenuPreferences).mockImplementationOnce(async (body) => ({ ...body, version: 8 }));
	await menuPreferences.load(4);
	render(Page);
	expect(screen.getByText(/Не удалось прочитать сохранённые меню/)).toBeVisible();
	await click('Сохранить');
	await fireEvent.click(await screen.findByRole('button', { name: 'Отмена' }));
	expect(putMenuPreferences).not.toHaveBeenCalled();
	await click('Сохранить');
	await fireEvent.click(await screen.findByRole('button', { name: 'Заменить меню' }));
	await screen.findByText('Меню сохранены');
	expect(putMenuPreferences).toHaveBeenCalledExactlyOnceWith({ version: 7, document: '' });
	expect(screen.queryByText(/Не удалось прочитать сохранённые меню/)).toBeNull();
});

it('позволяет вернуть штатную подпись команды и не меняет чужой раздел с явным набором пунктов', async () => {
	await menuPreferences.save({
		version: 1,
		sections: {
			orders: [{ kind: 'command', action: 'open', label: 'Подробности' }],
			clients: defaults.clients
		}
	});
	render(Page);
	await click('Подробности');
	await input('Название пункта', '');
	await save();
	expect(menuPreferences.profile.sections.orders).toEqual([{ kind: 'command', action: 'open' }]);
	expect(menuPreferences.profile.sections.clients).toEqual(defaults.clients);
});

it('позволяет остаться с черновиком или выйти без записи, не блокирует переход к другому меню', async () => {
	render(Page);
	await click('Подменю');
	const leave = (to: string) => {
		const nav: LeaveNavigation = {
			from: page,
			to: { url: new URL(to, page.url) },
			cancel: vi.fn(),
			willUnload: false,
			type: 'link'
		};
		for (const [guard] of navigation.beforeNavigate.mock.calls) guard(nav);
		return nav;
	};
	expect(leave('?section=clients').cancel).not.toHaveBeenCalled();
	expect(leave('/orders').cancel).toHaveBeenCalledOnce();
	await fireEvent.click(await screen.findByRole('button', { name: 'Остаться' }));
	expect(screen.getByLabelText('Название пункта')).toHaveValue('Новое подменю');
	expect(navigation.goto).not.toHaveBeenCalled();
	leave('/orders');
	await fireEvent.click(await screen.findByRole('button', { name: 'Уйти без сохранения' }));
	await waitFor(() => expect(navigation.goto).toHaveBeenCalledWith(new URL('/orders', page.url)));
	expect(menuPreferences.profile.sections.orders).toEqual([]);
});

it('перед выходом из учётной записи спрашивает о черновике даже после конфликта', async () => {
	await server();
	vi.mocked(putMenuPreferences).mockRejectedValueOnce(
		new ApiError(409, 'conflict', 'Устаревшая версия', null)
	);
	await click('Сохранить');
	await screen.findByText(/Меню изменены на другом рабочем месте/);
	const first = confirmSessionEnd();
	await fireEvent.click(await screen.findByRole('button', { name: 'Остаться' }));
	await expect(first).resolves.toBe(false);
	expect(button('Открыть заказ')).toBeEnabled();
	const second = confirmSessionEnd();
	await fireEvent.click(await screen.findByRole('button', { name: 'Уйти без сохранения' }));
	await expect(second).resolves.toBe(true);
	expect(screen.queryByText('Есть несохранённые изменения')).toBeNull();
	expect(putMenuPreferences).toHaveBeenCalledOnce();
});

it('при конфликте вкладок сохраняет черновик до явной загрузки меню с компьютера', async () => {
	vi.mocked(getMenuPreferences).mockRejectedValue(new ApiError(404, 'not_found', '', null));
	await menuPreferences.load(1);
	await menuPreferences.save(profile());
	render(Page);
	await click('Добавить пункт «Открыть заказ»');
	const latest = profile([{ kind: 'command', action: 'card' }]);
	const key = 'mw.contextMenus.v1.1';
	localStorage.setItem(key, JSON.stringify(latest));
	await click('Сохранить');
	expect(await screen.findByRole('alert')).toHaveTextContent(/другой вкладке/);
	expect(button('Сохранить')).toBeDisabled();
	expect(button('Открыть заказ')).toBeEnabled();
	expect(menuPreferences.profile).toEqual(profile());
	expect(localStorage.getItem(key)).toBe(JSON.stringify(latest));
	await click('Экспорт');
	expect(JSON.parse(vi.mocked(downloadText).mock.calls[0]![1])).toMatchObject({
		sections: { orders: [{ kind: 'command', action: 'open' }] }
	});
	await click('Загрузить с компьютера');
	expect(await screen.findByRole('button', { name: 'Открыть полную карточку' })).toBeEnabled();
	expect(screen.queryByRole('alert')).toBeNull();
	expect(menuPreferences.profile).toEqual(latest);
});

it('после конфликта не перезаписывает профиль и позволяет загрузить сохранённую версию', async () => {
	await server();
	vi.mocked(putMenuPreferences).mockRejectedValueOnce(
		new ApiError(409, 'conflict', 'Обновите меню', null)
	);
	vi.mocked(getMenuPreferences)
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет сети', null))
		.mockResolvedValueOnce({
			version: 5,
			document: JSON.stringify(profile([{ kind: 'command', action: 'card' }]))
		});
	await click('Сохранить');
	await screen.findByRole('alert');
	expect(button('Сохранить')).toBeDisabled();
	expect(button('Открыть заказ')).toBeEnabled();
	await click('Загрузить с сервера');
	await screen.findByText(/Не удалось загрузить личные меню/);
	expect(button('Открыть заказ')).toBeEnabled();
	await click('Загрузить с сервера');
	await waitFor(() => expect(button('Открыть полную карточку')).toBeEnabled());
	expect(putMenuPreferences).toHaveBeenCalledTimes(1);
	expect(menuPreferences.profile.sections.orders).toEqual([{ kind: 'command', action: 'card' }]);
});
