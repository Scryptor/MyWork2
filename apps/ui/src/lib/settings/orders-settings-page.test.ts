import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { ru } from '#lib/i18n/ru.js';

// «Настройки → Заказы»: «Гарантия по умолчанию» is a list of the dictionary of warranties, with «Не задана» first;
// a saved value that the dictionary does not have stays shown and chosen.
const api = vi.hoisted(() => ({ listDictionary: vi.fn(), updateSettings: vi.fn() }));
vi.mock('#lib/api/catalogs.js', () => api);
const masters = vi.hoisted(() => ({ listMasters: vi.fn() }));
vi.mock('#lib/api/masters.js', () => masters);
const state = vi.hoisted(() => ({
	canManageSettings: true,
	settings: {
		default_service_point_id: null,
		default_master_user_id: null,
		default_warranty: '30 дней',
		diagnostics_overdue_days: 4,
		ready_stale_days: 7,
		intake_required_fields: false,
		show_partner_order_number: true,
		issue_required: []
	} as Record<string, unknown>,
	refreshCatalogs: vi.fn(async () => {})
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: (permission: string) => permission === 'settings_manage' && state.canManageSettings,
		get settings() {
			return state.settings;
		},
		activePoints: [{ id: 5, name: 'Северная' }],
		refreshCatalogs: state.refreshCatalogs
	}
}));

import Page from './OrdersSettingsHarness.test-helper.svelte';

const partnerSetting = { name: /Показывать поле «Номер заказа партнёра»/ };

const daysError = new ApiError(422, 'validation', 'Проверьте поля', {
	code: 'validation',
	message: 'Проверьте поля',
	fields: [{ field: 'diagnostics_overdue_days', code: 'out_of_range', message: 'До 365 дней' }],
	current_version: null,
	permission: null,
	retry_after_secs: null,
	diagnostics: []
});

afterEach(() => toast.clear());

it.each([
	{ error: daysError, reason: 'До 365 дней' },
	{ error: new ApiError(0, 'network', 'Нет связи', null), reason: 'Нет связи' }
])('отказ после ухода со страницы виден в уведомлении — $reason', async ({ error, reason }) => {
	const sending = Promise.withResolvers<never>();
	api.updateSettings.mockReturnValueOnce(sending.promise);
	const page = render(Page);
	const field = screen.getByRole('textbox', { name: ru.settings.diagnosticsDays });
	await fireEvent.input(field, { target: { value: '500' } });
	page.unmount();
	expect(api.updateSettings).toHaveBeenLastCalledWith({ diagnostics_overdue_days: 500 });
	sending.reject(error);
	await waitFor(() =>
		expect(toast.items.map((t) => t.message)).toContain(`Настройки не сохранены: ${reason}`)
	);
});

it('после ухода сохраняет вторую правку и показывает причину отказа первой', async () => {
	const sending = Promise.withResolvers<never>();
	api.updateSettings.mockReturnValueOnce(sending.promise).mockRejectedValueOnce(daysError);
	const page = render(Page);
	const field = screen.getByRole('textbox', { name: ru.settings.diagnosticsDays });
	await fireEvent.input(field, { target: { value: '500' } });
	await fireEvent.blur(field);
	await fireEvent.input(screen.getByRole('textbox', { name: ru.settings.readyDays }), {
		target: { value: '14' }
	});
	page.unmount();
	sending.reject(daysError);
	await waitFor(() =>
		expect(toast.items.map((t) => t.message)).toContain('Настройки не сохранены: До 365 дней')
	);
	await waitFor(() =>
		expect(api.updateSettings).toHaveBeenLastCalledWith({ ready_stale_days: 14 })
	);
});

it('можно скрыть поле приёма без изменения других настроек заказов', async () => {
	api.updateSettings.mockImplementationOnce(async (patch) => Object.assign(state.settings, patch));
	render(Page);
	const toggle = screen.getByRole('switch', partnerSetting);
	expect(toggle).toBeChecked();
	await userEvent.click(toggle);
	await waitFor(() =>
		expect(api.updateSettings).toHaveBeenCalledWith({ show_partner_order_number: false })
	);
	expect(toggle).not.toBeChecked();
});

it('без права изменения настроек виден сохранённый выбор', () => {
	state.canManageSettings = false;
	state.settings.show_partner_order_number = false;
	render(Page);
	const toggle = screen.getByRole('switch', partnerSetting);
	expect(toggle).not.toBeChecked();
	expect(toggle).toBeDisabled();
});

// What bits-ui calls on a pointer press and jsdom does not have.
beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

const item = (id: number, value: string, archived = false) => ({
	id,
	kind: 'warranty',
	value,
	sort_order: id,
	archived
});

beforeEach(() => {
	state.canManageSettings = true;
	state.settings.show_partner_order_number = true;
	api.listDictionary.mockReset();
	api.updateSettings.mockReset();
	api.listDictionary.mockImplementation(async (kind: string) =>
		kind === 'warranty' ? [item(1, '14 дней'), item(2, '30 дней'), item(3, '1 год', true)] : []
	);
	api.updateSettings.mockImplementation(async (patch: Record<string, unknown>) => ({
		...state.settings,
		...patch
	}));
	masters.listMasters.mockReset();
	masters.listMasters.mockResolvedValue([
		{ id: 3, display_name: 'Антон', active: true },
		{ id: 7, display_name: 'Уволен', active: false }
	]);
	state.settings = { ...state.settings, default_warranty: '30 дней', default_master_user_id: null };
});

it('по умолчанию можно оставить точку пустой или сохранить выбранную действующую точку', async () => {
	render(Page);
	const point = screen.getByRole('combobox', { name: 'Точка по умолчанию' });
	expect(point).toBeEnabled();
	expect(point).toHaveTextContent('Не выбрана');
	point.focus();
	await userEvent.keyboard('{Enter}');
	await screen.findAllByRole('option', { hidden: true });
	expect(optionTexts()).toEqual(['Не выбрана', 'Северная']);
	await userEvent.click(option('Северная'));
	await waitFor(() =>
		expect(api.updateSettings).toHaveBeenCalledWith({ default_service_point_id: 5 })
	);
});

it('подсказка обязательных полей отличает бренд и модель от типа и неисправности', async () => {
	render(Page);
	const name = 'Проверять обязательные поля при приёме';
	expect(screen.getByRole('switch', { name })).toBeEnabled();
	await userEvent.click(screen.getByRole('button', { name: `Что такое «${name}»` }));
	const hint = await screen.findByRole('dialog', { name });
	expect(hint).toHaveTextContent('бренд и модель можно не заполнять');
	expect(hint).toHaveTextContent('Тип устройства, неисправность');
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(hint).not.toBeInTheDocument());
});

it('подсказка «Давно готов, дней» объясняет срок ожидания клиента до попадания в боковую панель', async () => {
	render(Page);
	const name = 'Давно готов, дней';
	await userEvent.click(screen.getByRole('button', { name: `Что такое «${name}»` }));
	const hint = await screen.findByRole('dialog', { name });
	expect(hint).toHaveTextContent('статус вида «Готов»');
	expect(hint).toHaveTextContent('«Давно готовы» в боковой панели');
	await userEvent.click(within(hint).getByRole('button', { name: 'Понятно' }));
	await waitFor(() => expect(hint).not.toBeInTheDocument());
});

describe('«Мастер по умолчанию»', () => {
	it('offers «Не выбран» and the active masters; the choice saves the user', async () => {
		render(Page);
		await waitFor(() => expect(masters.listMasters).toHaveBeenCalled());
		const box = screen.getByRole('combobox', { name: 'Мастер по умолчанию' });
		expect(box).toHaveTextContent('Не выбран');
		await waitFor(async () => {
			box.focus();
			await userEvent.keyboard('{Enter}');
			await screen.findAllByRole('option', { hidden: true });
			expect(optionTexts()).toEqual(['Не выбран', 'Антон']);
		});
		await userEvent.click(option('Антон'));
		await waitFor(() =>
			expect(api.updateSettings).toHaveBeenCalledWith({ default_master_user_id: 3 })
		);
	});
});

describe('«Мастер по умолчанию» before the masters are read', () => {
	it('while they load the saved master says «Загрузка…», not a blank or «(отключён)»', async () => {
		masters.listMasters.mockReturnValue(new Promise(() => {}));
		state.settings = { ...state.settings, default_master_user_id: 3 };
		render(Page);
		await waitFor(() => expect(masters.listMasters).toHaveBeenCalled());
		expect(screen.getByRole('combobox', { name: 'Мастер по умолчанию' })).toHaveTextContent(
			/^Загрузка…$/
		);
	});

	it('when they are not read it says «Мастер № 3»; the warranties still come', async () => {
		masters.listMasters.mockRejectedValue(new TypeError('Failed to fetch'));
		state.settings = { ...state.settings, default_master_user_id: 3, default_warranty: '45 суток' };
		render(Page);
		const box = screen.getByRole('combobox', { name: 'Мастер по умолчанию' });
		await waitFor(() => expect(box).toHaveTextContent(/^Мастер № 3$/));
		expect(screen.getByRole('combobox', { name: 'Гарантия по умолчанию' })).toHaveTextContent(
			'45 суток (нет в справочнике)'
		);
	});
});

/** The list is opened from the keyboard; jsdom does not place it, so it is found with `hidden`. */
async function openWarranty() {
	const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
	box.focus();
	await userEvent.keyboard('{Enter}');
	await screen.findAllByRole('option', { hidden: true });
	return box;
}
const optionTexts = () =>
	[...document.querySelectorAll('[role="option"]')].map((o) => o.textContent?.trim());
function option(text: string): HTMLElement {
	const found = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
		(o) => o.textContent?.trim() === text
	);
	if (!found) throw new Error(`no option «${text}»`);
	return found;
}

describe('«Гарантия по умолчанию»', () => {
	it('offers «Не задана» and the warranties of the dictionary that are not archived', async () => {
		render(Page);
		await waitFor(() => expect(api.listDictionary).toHaveBeenCalledWith('warranty'));
		const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
		expect(box).toHaveTextContent('30 дней');
		await waitFor(async () => {
			await openWarranty();
			expect(optionTexts()).toEqual(['Не задана', '14 дней', '30 дней']);
		});
		await userEvent.click(option('14 дней'));
		await waitFor(() =>
			expect(api.updateSettings).toHaveBeenCalledWith({ default_warranty: '14 дней' })
		);
	});

	it('«Не задана» saves an empty warranty', async () => {
		render(Page);
		await waitFor(() => expect(api.listDictionary).toHaveBeenCalledWith('warranty'));
		await openWarranty();
		await userEvent.click(option('Не задана'));
		await waitFor(() => expect(api.updateSettings).toHaveBeenCalledWith({ default_warranty: '' }));
	});

	it('an empty saved warranty shows «Не задана»', async () => {
		state.settings = { ...state.settings, default_warranty: '' };
		render(Page);
		await waitFor(() => expect(api.listDictionary).toHaveBeenCalled());
		expect(screen.getByRole('combobox', { name: 'Гарантия по умолчанию' })).toHaveTextContent(
			'Не задана'
		);
	});

	it('a saved value that the dictionary does not have stays, marked so', async () => {
		state.settings = { ...state.settings, default_warranty: '45 суток' };
		render(Page);
		const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
		await waitFor(() => expect(box).toHaveTextContent('45 суток (нет в справочнике)'));
		await openWarranty();
		expect(optionTexts()).toEqual([
			'Не задана',
			'45 суток (нет в справочнике)',
			'14 дней',
			'30 дней'
		]);
		expect(api.updateSettings).not.toHaveBeenCalled();
	});

	it('«Что это?» says where the values are written: the dictionary, with a number and a unit', async () => {
		render(Page);
		await userEvent.click(
			screen.getByRole('button', { name: ru.help.open('Гарантия по умолчанию') })
		);
		const hint = await screen.findByRole('dialog', { name: 'Гарантия по умолчанию' });
		const where = `«Настройки → ${ru.dictionaries.kinds} → ${ru.dictionaries.kindNames.warranty}»`;
		expect(hint).toHaveTextContent(where);
		expect(hint).toHaveTextContent('«30 дней», «3 мес.»');
		expect(hint).not.toHaveTextContent('пишите его');
	});

	it('при сбое справочника показывает причину у поля и оставляет доступные варианты', async () => {
		api.listDictionary.mockRejectedValue(new TypeError('Failed to fetch'));
		state.settings = { ...state.settings, default_warranty: '45 суток' };
		render(Page);
		const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
		await waitFor(() =>
			expect(box).toHaveAccessibleDescription('Не удалось загрузить справочник гарантий')
		);
		expect(box).toHaveTextContent(/^45 суток$/);
		await openWarranty();
		expect(optionTexts()).toEqual(['Не задана', '45 суток']);
		expect(api.updateSettings).not.toHaveBeenCalled();
		await userEvent.click(option('Не задана'));
		await waitFor(() => expect(api.updateSettings).toHaveBeenCalledWith({ default_warranty: '' }));
	});

	it('пустой справочник сохраняет варианты без сообщения о сбое', async () => {
		api.listDictionary.mockResolvedValue([]);
		render(Page);
		const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
		await waitFor(() => expect(box).toHaveTextContent('30 дней (нет в справочнике)'));
		expect(box).not.toHaveAccessibleDescription(/не удалось/i);
		await openWarranty();
		expect(optionTexts()).toEqual(['Не задана', '30 дней (нет в справочнике)']);
	});

	it('без права изменения настроек показывает сбой и сохранённую гарантию в закрытом для записи поле', async () => {
		state.canManageSettings = false;
		api.listDictionary.mockRejectedValue(new TypeError('Failed to fetch'));
		render(Page);
		const box = screen.getByRole('combobox', { name: 'Гарантия по умолчанию' });
		await waitFor(() =>
			expect(box).toHaveAccessibleDescription('Не удалось загрузить справочник гарантий')
		);
		expect(box).toHaveTextContent(/^30 дней$/);
		expect(box).toBeDisabled();
		expect(api.updateSettings).not.toHaveBeenCalled();
	});
});
