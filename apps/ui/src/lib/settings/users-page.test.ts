import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { editName } from './edit-name.test-helper.js';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, setUnauthenticatedHandler } from '#lib/api/client.js';
import { clearLoginNotices, takeLoginNotices } from '#lib/app/login-notice.js';
import { ru } from '#lib/i18n/ru.js';
import { isMac } from '#lib/design/hotkeys.svelte.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

// «Пользователи» as a page: the list with «без входа» and «без пароля», the disabled in a group of their own,
// no controls without «users_manage», and the server's lock-out text at the role.
const api = vi.hoisted(() => ({
	listUsers: vi.fn(),
	listRoles: vi.fn(),
	createUser: vi.fn(),
	mergeUsers: vi.fn(),
	updateUser: vi.fn(),
	setUserPassword: vi.fn()
}));
vi.mock('#lib/api/users.js', () => api);
const rights = vi.hoisted(() => ({
	manage: true,
	refreshMe: vi.fn(async () => {}),
	me: { user_id: 99 as number | null, open_mode: false }
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: (permission: string) => permission === 'users_manage' && rights.manage,
		me: rights.me,
		refreshMe: rights.refreshMe,
		refreshCatalogs: vi.fn(async () => {})
	}
}));

import Page from './UsersPageHarness.test-helper.svelte';

const user = (id: number, over: Record<string, unknown> = {}) => ({
	id,
	login: `u${id}`,
	display_name: `Имя ${id}`,
	role_id: 1,
	active: true,
	can_sign_in: true,
	is_master: false,
	has_password: true,
	created_at: '2026-01-01T00:00:00',
	version: 1,
	...over
});

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

beforeEach(() => {
	vi.clearAllMocks();
	rights.manage = true;
	rights.me.user_id = 99;
	api.listRoles.mockResolvedValue([
		{ id: 1, name: 'Администратор', permissions: [], version: 1 },
		{ id: 2, name: 'Мастер', permissions: [], version: 1 }
	]);
});

describe('«Пользователи»', () => {
	it.each([1, 99])('обновляет текущий сеанс только после правки своего имени — %i', async (id) => {
		api.listUsers.mockResolvedValue([user(id)]);
		api.updateUser.mockResolvedValue(user(id, { display_name: 'Олег', version: 2 }));
		const ui = userEvent.setup();
		render(Page);
		await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя ' + id }));
		const field = await screen.findByRole('textbox', { name: 'Имя' });
		await editName(field, 'Олег', api.updateUser);
		expect(api.updateUser).toHaveBeenCalledExactlyOnceWith(id, 1, { display_name: 'Олег' });
		expect(rights.refreshMe).toHaveBeenCalledTimes(id === 99 ? 1 : 0);
	});
	it('lists users, marks no sign-in and no password, groups the disabled', async () => {
		api.listUsers.mockResolvedValue([
			user(1),
			user(2, { login: '', can_sign_in: false, is_master: true, has_password: false }),
			user(3, { has_password: false }),
			user(4, { active: false })
		]);
		render(Page);
		const main = await screen.findByRole('list', { name: 'Пользователи' });
		expect(within(main).getAllByRole('listitem')).toHaveLength(3);
		expect(within(main).getByText('без входа')).toBeInTheDocument();
		expect(within(main).getByText('Мастер', { selector: 'span.badge' })).toBeInTheDocument();
		expect(within(main).getByText(/без пароля/)).toBeInTheDocument();
		const off = screen.getByRole('list', { name: 'Отключённые' });
		expect(within(off).getByText('Имя 4')).toBeInTheDocument();
	});

	it('without «users_manage» shows only the notice and asks for nothing', () => {
		rights.manage = false;
		render(Page);
		expect(screen.getByText('Пользователей настраивает администратор')).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Добавить пользователя' })).toBeNull();
		expect(api.listRoles).not.toHaveBeenCalled();
		expect(api.listUsers).not.toHaveBeenCalled();
	});

	it('различает тёзок по номеру, показывает выключенный логин и не дублирует логин вместо имени', async () => {
		api.listUsers.mockResolvedValue([
			user(1, { display_name: 'Илья', login: 'ilia', can_sign_in: false }),
			user(2, { display_name: 'Илья', login: 'ilya' }),
			user(3, { display_name: '', login: 'operator' }),
			user(4, { display_name: '', login: 'former', active: false })
		]);
		render(Page);
		const first = await screen.findByRole('button', { name: 'Изменить: Илья № 1' });
		expect(first).toHaveTextContent('№ 1');
		expect(first).toHaveTextContent('ilia · без входа');
		expect(screen.getByRole('checkbox', { name: 'Выбрать: Илья № 2' })).toBeInTheDocument();
		expect(screen.getAllByText('operator')).toHaveLength(1);
		expect(screen.getByRole('button', { name: 'Изменить: former' })).toHaveTextContent('отключён');
	});

	const master = {
		role_id: 2,
		login: '',
		can_sign_in: false,
		has_password: false,
		is_master: true
	};
	const check = (name: string) => screen.findByRole('checkbox', { name: `Выбрать: ${name}` });
	const mergeButton = () => screen.getByRole('button', { name: 'Объединить' });
	const mergeDialog = () => screen.findByRole('dialog', { name: 'Объединить пользователей' });

	it('keeps checked users across searches and merges all into the chosen master without sign-in', async () => {
		api.listUsers.mockResolvedValue([
			user(1, { ...master, display_name: 'Пётр' }),
			user(2, { ...master, version: 5 }),
			user(3, { ...master, active: false, version: 7 }),
			user(4, { login: 'other' })
		]);
		api.mergeUsers.mockResolvedValue(user(2, { ...master, version: 6 }));
		const ui = userEvent.setup();
		render(Page);
		const search = await screen.findByRole('searchbox', { name: 'Поиск по имени или логину' });
		await ui.type(search, 'ПЕТР');
		const row = screen.getByRole('button', { name: 'Изменить: Пётр' });
		expect(within(row).getAllByText('Мастер')).toHaveLength(1);
		expect(screen.queryByText('Имя 2')).toBeNull();
		await ui.click(await check('Пётр'));
		expect(mergeButton()).toBeDisabled();
		await ui.clear(search);
		await ui.click(await check('Имя 2'));
		await ui.click(await check('Имя 3'));
		await ui.type(search, 'OTH');
		expect(screen.getByText('Имя 4')).toBeInTheDocument();
		expect(screen.getByRole('region', { name: 'Выбранные строки' })).toHaveTextContent('Выбрано 3');
		await ui.click(mergeButton());
		const dialog = within(await mergeDialog());
		expect(dialog.queryByLabelText(/пароль/i)).toBeNull();
		expect(dialog.queryByRole('combobox', { name: /^Роль/ })).toBeNull();
		await ui.click(dialog.getByRole('radio', { name: /Имя 2/ }));
		await ui.click(dialog.getByRole('button', { name: 'Объединить' }));
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		expect(api.mergeUsers).toHaveBeenCalledWith({
			target_id: 2,
			target_version: 5,
			sources: [
				{ id: 1, version: 1 },
				{ id: 3, version: 7 }
			]
		});
		expect(screen.getAllByRole('listitem')).toHaveLength(2);
		expect(screen.getByText('Имя 2')).toBeInTheDocument();
		expect(screen.queryByRole('region', { name: 'Выбранные строки' })).toBeNull();
	});

	async function selectTwo(ui: ReturnType<typeof userEvent.setup>) {
		render(Page);
		await ui.click(await check('Имя 1'));
		await ui.click(await check('Имя 2'));
		await ui.click(mergeButton());
		return within(await mergeDialog());
	}

	it('asks only for a new password if even a source has a password and shows the server refusal', async () => {
		api.listUsers.mockResolvedValue([user(1, { ...master, role_id: 1 }), user(2)]);
		api.mergeUsers.mockRejectedValue(
			new ApiError(422, 'validation', 'Проверьте данные', {
				fields: [{ field: 'target_id', code: 'last_admin', message: 'Это последний администратор' }]
			} as never)
		);
		const ui = userEvent.setup();
		const dialog = await selectTwo(ui);
		expect(dialog.getByRole('radio', { name: /Имя 2/ })).toBeChecked();
		await ui.click(dialog.getByRole('radio', { name: /Имя 1/ }));
		expect(dialog.getByText(/Вход останется выключен/)).toBeInTheDocument();
		expect(dialog.queryByLabelText(/Старый пароль|Текущий пароль/)).toBeNull();
		const submit = dialog.getByRole('button', { name: 'Объединить' });
		await ui.click(submit);
		expect(api.mergeUsers).not.toHaveBeenCalled();
		await ui.type(dialog.getByLabelText(/^Новый пароль/), 'new-secret');
		await ui.click(submit);
		expect(await dialog.findByText('Это последний администратор')).toBeInTheDocument();
		expect(api.mergeUsers).toHaveBeenCalledWith({
			target_id: 1,
			target_version: 1,
			sources: [{ id: 2, version: 1 }],
			password: 'new-secret'
		});
		await ui.click(dialog.getByRole('button', { name: 'Отмена' }));
		await ui.click(screen.getByRole('button', { name: 'Снять выделение' }));
		expect(await check('Имя 1')).not.toBeChecked();
	});

	it('requires an explicit choice between participants’ roles and shows the resulting permissions', async () => {
		api.listRoles.mockResolvedValue([
			{ id: 1, name: 'Администратор', permissions: ['users_manage'], version: 1 },
			{ id: 2, name: 'Мастер', permissions: ['orders_edit'], version: 7 },
			{ id: 3, name: 'Кассир', permissions: ['cash'], version: 1 }
		]);
		api.listUsers.mockResolvedValue([user(1, { ...master, role_id: 1 }), user(2, master)]);
		api.mergeUsers.mockResolvedValue(user(1, { ...master, version: 2 }));
		const ui = userEvent.setup();
		const dialog = await selectTwo(ui);
		const submit = dialog.getByRole('button', { name: 'Объединить' });
		await ui.click(submit);
		expect(api.mergeUsers).not.toHaveBeenCalled();
		expect(dialog.getByText('Выберите роль')).toBeInTheDocument();
		const select = dialog.getByRole('combobox', { name: /^Роль/ });
		select.focus();
		await ui.keyboard('{Enter}');
		const options = await screen.findAllByRole('option', { hidden: true });
		expect(options.map((o) => o.textContent?.trim())).toEqual(['Администратор', 'Мастер']);
		await ui.click(options[1]!);
		await ui.click(dialog.getByRole('button', { name: 'Права' }));
		expect(dialog.getByText('Изменение заказов')).toBeVisible();
		expect(dialog.queryByText('Пользователи и права')).toBeNull();
		await ui.click(submit);
		expect(api.mergeUsers).toHaveBeenCalledWith({
			target_id: 1,
			target_version: 1,
			sources: [{ id: 2, version: 1 }],
			role: { id: 2, version: 7 }
		});
	});

	it('обновляет выбор, если у сотрудника появился пароль после загрузки списка', async () => {
		api.listUsers
			.mockResolvedValueOnce([user(1, master), user(2, master)])
			.mockResolvedValue([user(1, master), user(2, { ...master, has_password: true })]);
		api.mergeUsers.mockRejectedValue(
			new ApiError(422, 'validation', 'Проверьте данные', {
				fields: [{ field: 'password', code: 'required', message: 'Заполните поле' }]
			} as never)
		);
		const ui = userEvent.setup();
		const dialog = await selectTwo(ui);
		await ui.click(dialog.getByRole('button', { name: 'Объединить' }));
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		await ui.click(await screen.findByRole('button', { name: 'Объединить' }));
		expect(await screen.findByLabelText(/^Новый пароль/)).toBeInTheDocument();
		expect(api.mergeUsers).toHaveBeenCalledTimes(1);
	});

	it('reloads stale users without silently retrying an irreversible merge', async () => {
		api.listUsers
			.mockResolvedValueOnce([user(1, master), user(2, master)])
			.mockResolvedValue([
				user(1, master),
				user(2, { ...master, display_name: 'Павел', version: 2 })
			]);
		api.mergeUsers.mockRejectedValue(new ApiError(409, 'conflict', 'Версия устарела', null));
		const ui = userEvent.setup();
		const dialog = await selectTwo(ui);
		await ui.click(dialog.getByRole('button', { name: 'Объединить' }));
		expect(await screen.findByText('Павел')).toBeInTheDocument();
		expect(api.mergeUsers).toHaveBeenCalledTimes(1);
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(await check('Павел')).toBeChecked();
	});

	it('prefers the current administrator and requests sign-in after the merge ended this session', async () => {
		rights.me.user_id = 2;
		clearLoginNotices();
		const signIn = vi.fn();
		setUnauthenticatedHandler(signIn);
		api.listUsers.mockResolvedValue([user(1), user(2)]);
		api.mergeUsers.mockResolvedValue(user(2, { version: 2 }));
		const ui = userEvent.setup();
		const dialog = await selectTwo(ui);
		expect(dialog.getByRole('radio', { name: /Имя 2/ })).toBeChecked();
		await ui.type(dialog.getByLabelText(/^Новый пароль/), 'new-secret');
		await ui.click(dialog.getByRole('button', { name: 'Объединить' }));
		await waitFor(() => expect(signIn).toHaveBeenCalledTimes(1));
		expect(takeLoginNotices()).toEqual([{ message: ru.users.signInAfterMerge, tone: 'success' }]);
		setUnauthenticatedHandler(() => {});
	});

	it('shows the server text of a lock-out at «Отключить» and keeps the user active', async () => {
		api.listUsers.mockResolvedValue([user(1)]);
		api.updateUser.mockRejectedValue(
			new ApiError(422, 'validation', 'Нельзя', {
				code: 'validation',
				message: 'Нельзя',
				fields: [{ field: 'active', code: 'last_admin', message: 'Это последний администратор' }]
			} as never)
		);
		const ui = userEvent.setup();
		render(Page);
		await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя 1' }));
		const dialog = await screen.findByRole('dialog', { name: 'Пользователь' });
		await ui.click(within(dialog).getByRole('button', { name: 'Отключить учётную запись' }));
		await waitFor(() =>
			expect(within(dialog).getByText('Это последний администратор')).toBeInTheDocument()
		);
		expect(api.updateUser).toHaveBeenCalledWith(1, 1, { active: false });
		expect(
			within(dialog).getByRole('button', { name: 'Отключить учётную запись' })
		).toBeInTheDocument();
	});

	/** «Сменить пароль» of user 1 with the new password `secret`. */
	async function changePassword(ui: ReturnType<typeof userEvent.setup>) {
		render(Page);
		await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя 1' }));
		const dialog = await screen.findByRole('dialog', { name: 'Пользователь' });
		await ui.click(within(dialog).getByRole('button', { name: 'Сменить пароль' }));
		await ui.type(within(dialog).getByLabelText(/Новый пароль/), 'secret');
		await ui.click(within(dialog).getByRole('button', { name: 'Сохранить пароль' }));
	}
	const failedToasts = () =>
		toast.items.filter((t) => t.message.startsWith(ru.users.failed(''))).map((t) => t.message);

	it('после первого пароля предупреждение уходит и при прежней версии записи', async () => {
		api.listUsers
			.mockResolvedValueOnce([user(1, { has_password: false })])
			.mockResolvedValue([user(1)]);
		api.setUserPassword.mockResolvedValue(undefined);
		await changePassword(userEvent.setup());
		await waitFor(() => expect(api.listUsers).toHaveBeenCalledTimes(2));
		expect(screen.queryByText(ru.users.noPasswordHint)).toBeNull();
	});

	it('the first password ends the program without sign-in: it asks to sign in, not «Не сохранено»', async () => {
		toast.clear();
		clearLoginNotices();
		const signIn = vi.fn();
		setUnauthenticatedHandler(signIn);
		api.listUsers.mockResolvedValueOnce([user(1, { has_password: false })]);
		api.setUserPassword.mockResolvedValue(undefined);
		// Reading the user back: the program now asks who is there.
		api.listUsers.mockRejectedValue(new ApiError(401, 'unauthenticated', 'Войдите', null));
		await changePassword(userEvent.setup());
		await waitFor(() => expect(signIn).toHaveBeenCalledTimes(1));
		expect(api.setUserPassword).toHaveBeenCalledWith(1, 'secret');
		// Quiet: the notice for the login page is queued before the program goes there.
		expect(api.listUsers).toHaveBeenLastCalledWith({ quietUnauthenticated: true });
		expect(failedToasts()).toEqual([]);
		expect(takeLoginNotices()).toEqual([
			{ message: ru.users.signInAfterPassword, tone: 'success' }
		]);
		setUnauthenticatedHandler(() => {});
	});

	it('the password saved but not read back: no «Не сохранено» either', async () => {
		toast.clear();
		api.listUsers.mockResolvedValueOnce([user(1)]);
		api.setUserPassword.mockResolvedValue(undefined);
		api.listUsers.mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
		await changePassword(userEvent.setup());
		await waitFor(() => expect(toast.items.map((t) => t.message)).toContain(ru.users.loadFailed));
		expect(toast.items.map((t) => t.message)).toContain(ru.users.passwordChanged);
		expect(failedToasts()).toEqual([]);
	});

	it('«Может входить»: the first user with sign-in and a password turns sign-in on for the program', () => {
		expect(ru.help.users.canSignIn.join(' ')).toContain(
			'Первый пользователь, который может входить и у которого есть пароль, включает вход для всей программы'
		);
	});

	it('у нового пользователя видимая подпись роли связана с полем, справка доступна отдельно', async () => {
		api.listUsers.mockResolvedValue([]);
		render(Page);
		await userEvent.click(await screen.findByRole('button', { name: 'Добавить пользователя' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Новый пользователь' }));
		const role = dialog.getByRole('combobox', { name: /^Роль/ });
		const label = dialog.getByText('Роль', { selector: 'label' });
		expect(label).toBeVisible();
		expect(label).toHaveAttribute('for', role.id);
		expect(dialog.getByRole('button', { name: 'Что такое «Роль»' })).toBeVisible();
	});

	it('adds a user without sign-in: no login or password is sent', async () => {
		api.listUsers.mockResolvedValue([]);
		api.createUser.mockResolvedValue(
			user(9, { login: '', can_sign_in: false, display_name: 'Олег' })
		);
		const ui = userEvent.setup();
		render(Page);
		await ui.click(await screen.findByRole('button', { name: 'Добавить пользователя' }));
		const dialog = await screen.findByRole('dialog', { name: 'Новый пользователь' });
		expect(within(dialog).queryByLabelText(/Логин/)).toBeNull();
		await ui.type(within(dialog).getByRole('textbox', { name: /Имя/ }), 'Олег');
		await ui.click(within(dialog).getByRole('button', { name: 'Добавить' }));
		await waitFor(() =>
			expect(api.createUser).toHaveBeenCalledWith({
				display_name: 'Олег',
				login: '',
				password: '',
				role_id: 2,
				can_sign_in: false,
				is_master: false
			})
		);
	});
});

it.each([0, 409])('отказ в сохранении имени виден в окне — %i', async (status) => {
	api.listUsers
		.mockResolvedValueOnce([user(1)])
		.mockResolvedValue([user(1, { display_name: 'Другое', version: 2 })]);
	api.updateUser.mockRejectedValue(
		new ApiError(
			status,
			status ? 'conflict' : 'network',
			status ? 'Правка коллеги' : 'Нет связи',
			null
		)
	);
	const ui = userEvent.setup();
	render(Page);
	await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя 1' }));
	const dialog = within(await screen.findByRole('dialog', { name: 'Пользователь' }));
	const name = dialog.getByRole('textbox', { name: 'Имя' });
	await editName(name, 'Моё', api.updateUser);
	expect(api.updateUser).toHaveBeenCalledExactlyOnceWith(1, 1, { display_name: 'Моё' });
	expect(await dialog.findByText('Не сохранено', {}, { timeout: 2000 })).toBeVisible();
	if (status === 409) {
		expect(dialog.getByRole('button', { name: 'Оставить моё' })).toBeVisible();
		await ui.click(dialog.getByRole('button', { name: 'Взять новое' }));
		expect(name).toHaveValue('Другое');
		return;
	}
	expect(dialog.getByRole('button', { name: 'Повторить' })).toBeVisible();
	await ui.click(dialog.getByRole('button', { name: 'Закрыть' }));
	const confirm = within(
		await screen.findByRole('alertdialog', { name: 'Закрыть без сохранения?' })
	);
	expect(confirm.getByText('Нет связи')).toBeVisible();
	await ui.click(confirm.getByRole('button', { name: 'Отмена' }));
	expect(name).toHaveValue('Моё');
	await ui.click(dialog.getByRole('button', { name: 'Закрыть' }));
	await ui.click(await screen.findByRole('button', { name: 'Не сохранять' }));
	expect(screen.queryByRole('dialog', { name: 'Пользователь' })).toBeNull();
});

const modEnter = isMac() ? '{Meta>}{Enter}{/Meta}' : '{Control>}{Enter}{/Control}';
it.each([false, true])(
	'первый пароль сохраняется один раз по Enter, предупреждение уходит даже при сбое перечитывания — %s',
	async (fail) => {
		api.listUsers.mockReset().mockResolvedValueOnce([user(1, { has_password: false })]);
		if (fail) api.listUsers.mockRejectedValueOnce(new Error('Нет связи'));
		else api.listUsers.mockResolvedValueOnce([user(1)]);
		const saved = Promise.withResolvers<void>();
		api.setUserPassword.mockReturnValue(saved.promise);
		const ui = userEvent.setup();
		render(Page);
		await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя 1' }));
		const dialog = within(await screen.findByRole('dialog', { name: 'Пользователь' }));
		expect(dialog.getByText(ru.users.noPasswordHint)).toBeVisible();
		await ui.click(dialog.getByRole('button', { name: 'Сменить пароль' }));
		await ui.type(dialog.getByLabelText(/Новый пароль/), 'secret');
		await ui.keyboard(fail ? modEnter : '{Enter}');
		expect(api.setUserPassword).toHaveBeenCalledExactlyOnceWith(1, 'secret');
		await ui.keyboard(modEnter);
		expect(api.setUserPassword).toHaveBeenCalledOnce();
		saved.resolve();
		await waitFor(() => expect(api.listUsers).toHaveBeenCalledTimes(2));
		expect(dialog.queryByText(ru.users.noPasswordHint)).toBeNull();
	}
);

it('включает вход по Enter в поле логина', async () => {
	api.listUsers.mockReset().mockResolvedValue([user(1, { login: '', can_sign_in: false })]);
	api.updateUser.mockResolvedValue(user(1, { version: 2 }));
	const ui = userEvent.setup();
	render(Page);
	await ui.click(await screen.findByRole('button', { name: 'Изменить: Имя 1' }));
	await ui.click(screen.getByRole('switch', { name: 'Может входить в программу' }));
	await ui.type(screen.getByRole('textbox', { name: /^Логин/ }), 'u1{Enter}');
	expect(api.updateUser).toHaveBeenCalledExactlyOnceWith(1, 1, { can_sign_in: true, login: 'u1' });
});
