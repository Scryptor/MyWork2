import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest';
import { app } from '#lib/app/context.svelte.js';
import { client } from '#lib/app/fixtures.test-helper.js';
import Harness from './ClientStepHarness.test-helper.svelte';

vi.mock('$app/navigation', () => ({ beforeNavigate: vi.fn() }));

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
beforeEach(() => {
	vi.spyOn(app, 'can').mockImplementation((p) => p === 'orders_edit');
});
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
	vi.restoreAllMocks();
});

const saved = client(13, {
	full_name: 'ПЕТРОВ СЕМЁН',
	phones: [
		{ phone: '79112223344', note: '' },
		{ phone: '89001234567', note: 'рабочий' }
	]
});

function server(field: 'phone' | 'name', q: string, clients = [saved]) {
	const fetch = vi.fn(async (input: string) => {
		const url = new URL(input, 'http://localhost');
		const matches =
			url.pathname === '/api/v1/clients/suggestions' &&
			url.searchParams.get('field') === field &&
			url.searchParams.get('q') === q;
		return Response.json(matches ? clients : []);
	});
	vi.stubGlobal('fetch', fetch);
	return fetch;
}

const hidden = { hidden: true } as const;
const field = (name: string) => screen.getByRole('combobox', { name });
const payload = () => JSON.parse(screen.getByTestId('client').textContent!);

const editClient = { name: /Изменить данные клиента/ };

it('рамки телефона и ФИО исчезают вместе при вводе имени или подходящего номера', async () => {
	server('phone', 'нет совпадений');
	render(Harness);
	const phone = field('Телефон');
	const name = field('ФИО');
	const contact = (missing: boolean) => {
		for (const input of [phone, name]) {
			expect(input.closest('.mw-box')?.classList.contains('missing')).toBe(missing);
			expect(input).not.toHaveAttribute('aria-invalid');
			expect(input).not.toHaveAttribute('aria-required');
		}
	};
	contact(true);
	await userEvent.type(name, '  ');
	contact(true);
	await userEvent.type(name, 'Анна');
	contact(false);
	await userEvent.clear(name);
	contact(true);
	await userEvent.type(phone, '2123');
	contact(true);
	await userEvent.type(phone, '4');
	contact(false);
	await userEvent.clear(phone);
	contact(true);
	await userEvent.click(screen.getByRole('button', { name: '＋ номер' }));
	await userEvent.type(screen.getByRole('textbox', { name: 'Номер 2' }), '21234');
	contact(false);
});

it('для выбранного клиента не просит контакт до перехода к другому', async () => {
	vi.stubGlobal('fetch', async () => Response.json(saved));
	const { container } = render(Harness, { clientId: saved.id });
	expect(await screen.findByText('Петров Семён')).toBeVisible();
	expect(container.querySelector('.mw-box.missing')).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Другой клиент' }));
	expect(field('Телефон').closest('.mw-box')).toHaveClass('missing');
	expect(field('ФИО').closest('.mw-box')).toHaveClass('missing');
});

it('только с правом приёма показывает контакты без редактирования', async () => {
	vi.mocked(app.can).mockImplementation((p) => p === 'orders_create');
	vi.stubGlobal('fetch', async () => Response.json(saved));
	render(Harness, { clientId: saved.id });
	expect(await screen.findByText('Петров Семён')).toBeVisible();
	expect(screen.queryByRole('button', editClient)).toBeNull();
	expect(screen.getByRole('button', { name: 'Другой клиент' })).toBeEnabled();
});

it('дожидается сохранения ФИО и обновляет выбранного клиента без замены в заказе', async () => {
	const ui = userEvent.setup();
	const pending = Promise.withResolvers<Response>();
	const patches: unknown[] = [];
	vi.stubGlobal('fetch', async (url: string, init: RequestInit) => {
		if (init.method === 'GET') return Response.json(saved);
		patches.push([url, init.method, JSON.parse(String(init.body))]);
		return pending.promise;
	});
	render(Harness, { clientId: saved.id });
	await ui.click(
		await screen.findByRole('button', { name: /Изменить данные клиента.*Петров Семён/ })
	);
	const name = screen.getByRole('textbox', { name: 'ФИО' });
	await ui.clear(name);
	await ui.type(name, 'Иванов Семён');
	await ui.click(screen.getByRole('button', { name: 'Вернуться к приёму' }));
	expect(screen.getByRole('dialog', editClient)).toBeVisible();
	expect(patches).toEqual([
		['/api/v1/clients/13?version=1', 'PATCH', { full_name: 'Иванов Семён' }]
	]);
	pending.resolve(Response.json({ ...saved, full_name: 'ИВАНОВ СЕМЁН', version: 2 }));
	await waitFor(() => expect(screen.queryByRole('dialog', editClient)).toBeNull());
	expect(screen.getByRole('button', { name: /Иванов Семён/ })).toBeVisible();
	expect(payload()).toEqual({ existing: 13 });
});

it('с правом правки клиентов открывает и без имени, при ошибке остаётся в карточке', async () => {
	const ui = userEvent.setup();
	vi.mocked(app.can).mockImplementation((p) => p === 'clients_edit');
	vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
		if (init.method === 'GET') return Response.json({ ...saved, full_name: '' });
		return Response.json({ code: 'internal', message: 'Не удалось сохранить' }, { status: 500 });
	});
	render(Harness, { clientId: saved.id });
	await ui.click(await screen.findByRole('button', { name: /Изменить данные клиента.*Без имени/ }));
	const name = screen.getByRole('textbox', { name: 'ФИО' });
	await ui.type(name, 'Новая фамилия');
	await ui.keyboard('{Escape}');
	expect(await screen.findByText('Не сохранено')).toBeVisible();
	expect(name).toHaveValue('Новая фамилия');
	expect(screen.getByRole('button', { name: 'Повторить' })).toBeEnabled();
	expect(payload()).toEqual({ existing: 13 });
});

it('дожидается исправления недопустимой скидки и сохраняет только итоговое значение', async () => {
	const ui = userEvent.setup();
	const patches: unknown[] = [];
	const initial = { ...saved, discount_rule: { percent_bps: 700 } };
	vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
		if (init.method === 'GET') return Response.json(initial);
		const patch = JSON.parse(String(init.body));
		patches.push(patch);
		return Response.json({ ...initial, ...patch, version: 2 });
	});
	render(Harness, { clientId: saved.id });
	await ui.click(await screen.findByRole('button', editClient));
	const discount = screen.getByRole('textbox', { name: 'Персональная скидка' });
	await ui.clear(discount);
	await ui.keyboard('105{Control>}{Enter}{/Control}');
	expect(screen.getByText('Укажите от 0 до 100 %')).toBeVisible();
	const back = screen.getByRole('button', { name: 'Вернуться к приёму' });
	await ui.click(back);
	expect(discount).toHaveValue('105');
	expect(patches).toEqual([]);
	await ui.clear(discount);
	await ui.type(discount, '8');
	await ui.click(back);
	await waitFor(() => expect(screen.queryByRole('dialog', editClient)).toBeNull());
	expect(patches).toEqual([{ discount_rule: { percent_bps: 800 } }]);
	expect(payload()).toEqual({ existing: 13 });
});

it('показывает ошибку недописанного телефона при возврате клавишами', async () => {
	const ui = userEvent.setup();
	vi.stubGlobal('fetch', async () => Response.json(saved));
	render(Harness, { clientId: saved.id, defaultCountry: 'RU' });
	await ui.click(await screen.findByRole('button', editClient));
	const phone = screen.getByRole('textbox', { name: 'Телефон' });
	await ui.clear(phone);
	await ui.keyboard('+37529{Control>}{Enter}{/Control}');
	expect(phone).toHaveAttribute('aria-invalid', 'true');
	expect(screen.getByRole('dialog', editClient)).toBeVisible();
});

it('сохраняет новый номер прямо из поля по Ctrl+Enter и оставляет остальные номера', async () => {
	const ui = userEvent.setup();
	const patches: unknown[] = [];
	vi.stubGlobal('fetch', async (_url: string, init: RequestInit) => {
		if (init.method === 'GET') return Response.json(saved);
		const patch = JSON.parse(String(init.body));
		patches.push(patch);
		return Response.json({ ...saved, phones: patch.phones, version: 2 });
	});
	render(Harness, { clientId: saved.id, defaultCountry: 'RU' });
	await ui.click(await screen.findByRole('button', editClient));
	const phone = screen.getByRole('textbox', { name: 'Телефон' });
	await ui.clear(phone);
	await ui.keyboard('+375290000000{Control>}{Enter}{/Control}');
	await waitFor(() => expect(screen.queryByRole('dialog', editClient)).toBeNull());
	expect(patches).toEqual([
		{
			phone_countries: true,
			phones: [{ phone: '375290000000', country: 'BY', note: '' }, saved.phones[1]]
		}
	]);
	expect(payload()).toEqual({ existing: 13 });
});

it('повторяет чтение выбранного клиента', async () => {
	const read = vi
		.fn()
		.mockRejectedValueOnce(new TypeError('offline'))
		.mockResolvedValueOnce(Response.json(saved));
	vi.stubGlobal('fetch', read);
	render(Harness, { clientId: saved.id });
	await userEvent.click(await screen.findByRole('button', { name: 'Повторить' }));
	expect(await screen.findByText('Петров Семён')).toBeVisible();
	expect(read).toHaveBeenCalledTimes(2);
});

it('добавление номера переводит фокус на новую строку и сохраняет основной номер', async () => {
	server('phone', 'нет совпадений');
	render(Harness, { phone: '79001234567' });
	await userEvent.click(screen.getByRole('button', { name: '＋ номер' }));
	const added = screen.getByRole('textbox', { name: 'Номер 2' });
	expect(added).toHaveFocus();
	await userEvent.type(added, '79111234567');
	expect(payload().new.phones).toEqual([
		{ phone: '79001234567', note: '' },
		{ phone: '79111234567', note: '' }
	]);
	await userEvent.click(screen.getByRole('button', { name: 'Убрать номер 2' }));
	expect(field('Телефон')).toHaveFocus();
	expect(payload().new.phones).toHaveLength(1);
});

it('исправляет по пробелу, последнее слово при уходе, а отмена возвращает весь исходный ввод', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const name = field('ФИО');
	const typed = 'иванов иВАН иванович';
	const corrected = 'Иванов Иван Иванович';
	await userEvent.type(name, 'иванов ');
	expect(name).toHaveFocus();
	expect(name).toHaveValue('Иванов ');
	expect(screen.getByRole('button', { name: 'Отменить' })).toBeVisible();
	await userEvent.keyboard('иВАН иванович');
	expect(name).toHaveValue('Иванов Иван иванович');
	await userEvent.tab();
	expect(name).toHaveValue(corrected);
	expect(payload().new.full_name).toBe(corrected);
	expect(screen.getByText(`Было «${typed}»`)).toBeVisible();
	await userEvent.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(name).toHaveValue(typed);
	expect(screen.queryByText(`Было «${typed}»`)).toBeNull();
	await userEvent.click(name);
	await userEvent.tab();
	expect(name).toHaveValue(typed);
	expect(payload().new.full_name).toBe(typed);
	await userEvent.clear(name);
	await userEvent.type(name, 'пЕТРОВ');
	await userEvent.tab();
	expect(name).toHaveValue('Петров');
	expect(screen.getByText('Было «пЕТРОВ»')).toBeVisible();
});

it('при вставке и вводе пробела внутри ФИО сохраняет позицию и исходные буквы с обеих сторон', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const user = userEvent.setup();
	const name = field('ФИО') as HTMLInputElement;
	await user.click(name);
	await user.paste('иВАНОВпЁтр  иВАНОВИЧ');
	expect(name).toHaveValue('Ивановпётр  иВАНОВИЧ');
	name.setSelectionRange(6, 6);
	await user.keyboard(' ');
	expect(name).toHaveValue('Иванов Пётр  иВАНОВИЧ');
	expect(name.selectionStart).toBe(7);
	await user.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(name).toHaveValue('иВАНОВ пЁтр  иВАНОВИЧ');
	expect(payload().new.full_name).toBe('иВАНОВ пЁтр  иВАНОВИЧ');
});

it('вставка поверх выделения заменяет и совпадающую с исправлением часть', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const user = userEvent.setup();
	const name = field('ФИО') as HTMLInputElement;
	await user.type(name, 'иВАНОВ ');
	expect(name).toHaveValue('Иванов ');
	name.select();
	await user.paste('Иванов ИП');
	expect(name).toHaveValue('Иванов ИП');
	expect(payload().new.full_name).toBe('Иванов ИП');
});

it('отмена после удаления одной из одинаковых букв учитывает позицию курсора', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const user = userEvent.setup();
	const name = field('ФИО') as HTMLInputElement;
	await user.type(name, 'аНна ');
	expect(name).toHaveValue('Анна ');
	name.setSelectionRange(2, 2);
	await user.keyboard('{Backspace}');
	expect(name).toHaveValue('Ана ');
	expect(name.selectionStart).toBe(1);
	await user.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(name).toHaveValue('ана ');
});

it('возвращает исходный регистр, когда продолжение ввода указывает на организацию', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const name = field('ФИО');
	await userEvent.type(name, 'РЕМСЕРВИС ');
	expect(name).toHaveValue('Ремсервис ');
	await userEvent.keyboard('ООО');
	expect(name).toHaveValue('РЕМСЕРВИС ООО');
	expect(screen.queryByRole('button', { name: 'Отменить' })).toBeNull();
});

it('оставляет название организации без исправления и подсказки', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const name = field('ФИО');
	await userEvent.type(name, 'ООО ТехноСервис');
	await userEvent.tab();
	expect(name).toHaveValue('ООО ТехноСервис');
	expect(screen.queryByRole('button', { name: 'Отменить' })).toBeNull();
});

it('при новой правке снимает старую подсказку и предлагает отменить только последнюю правку', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const name = field('ФИО');
	await userEvent.type(name, 'пЕТРОВ');
	await userEvent.tab();
	expect(name).toHaveValue('Петров');
	await userEvent.type(name, ' пЁТР');
	expect(screen.queryByRole('button', { name: 'Отменить' })).toBeNull();
	await userEvent.tab();
	expect(name).toHaveValue('Петров Пётр');
	await userEvent.click(screen.getByRole('button', { name: 'Отменить' }));
	expect(name).toHaveValue('Петров пЁТР');
});

function suggestionUser() {
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
	return userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
}

/** Время ожидания поиска идёт только после ввода, чтобы видеть отменённые запросы. */
async function suggestions() {
	await vi.advanceTimersByTimeAsync(300);
	return screen.getAllByRole('option', hidden);
}

it('Ctrl+Enter из ФИО не подменяет нового клиента первым совпадением из справочника', async () => {
	const user = suggestionUser();
	server('name', 'семен');
	render(Harness);
	await user.type(field('ФИО'), 'семен');
	await suggestions();
	await user.keyboard('{Control>}{Enter}{/Control}');
	expect(payload().new.full_name).toBe('Семен');
});

it.each([
	['+7 (900) 12', '790012'],
	['8 900 12', '890012'],
	['90012', '90012']
])('выделяет совпавшие цифры дополнительного телефона при вводе %s', async (input, q) => {
	const user = suggestionUser();
	server('phone', input.startsWith('+') ? '+' + q : q);
	render(Harness);
	await user.type(field('Телефон'), input);
	const row = (await suggestions())[0]!;
	expect(row).toHaveTextContent('+7 900 123-45-67 · Петров Семён');
	expect(row.querySelector('mark')).toHaveTextContent('900 12');
	expect(payload().new.phones[0].phone).toBe(q);
	await user.click(row);
	expect(payload()).toEqual({ existing: 13 });
});

it('ищет ФИО без учёта регистра и ё, показывает основной телефон и выбирает стрелками', async () => {
	const user = suggestionUser();
	server('name', 'сем');
	render(Harness);
	await user.type(field('ФИО'), 'сем');
	const row = (await suggestions())[0]!;
	expect(row).toHaveTextContent('Петров Семён · +7 911 222-33-44');
	expect(row.querySelector('mark')).toHaveTextContent('Сем');
	expect(field('ФИО')).toHaveAttribute('aria-activedescendant', row.id);
	await user.keyboard('{ArrowDown}');
	expect(field('ФИО')).not.toHaveAttribute('aria-activedescendant', row.id);
	await user.keyboard('{ArrowUp}{Enter}');
	expect(payload()).toEqual({ existing: 13 });
	expect(screen.queryByRole('button', { name: 'Отменить' })).toBeNull();
	expect(screen.getByText('Петров Семён')).toBeVisible();
});

it('позволяет оставить введённые данные для нового клиента', async () => {
	const user = suggestionUser();
	server('name', 'семен');
	render(Harness);
	await user.type(field('ФИО'), 'семен');
	const rows = await suggestions();
	expect(rows[0]!.querySelector('mark')).toHaveTextContent('Семён');
	await user.click(rows.find((r) => r.textContent?.includes('Новый клиент'))!);
	expect(screen.queryAllByRole('option', hidden)).toHaveLength(0);
	await user.tab();
	expect(payload().new.full_name).toBe('Семен');
});

it('не отправляет пустой код страны, закрывает устаревшие подсказки при редактировании', async () => {
	const user = suggestionUser();
	const fetch = server('phone', '89');
	render(Harness);
	const phone = field('Телефон');
	await user.type(phone, '8');
	await vi.advanceTimersByTimeAsync(300);
	expect(fetch).not.toHaveBeenCalled();
	await user.type(phone, '9');
	await suggestions();
	await user.type(phone, '0');
	expect(screen.queryAllByRole('option', hidden)).toHaveLength(0);
});

it.each([
	['89001234567', '+7 900 123-45-67'],
	['9001234567', '+7 900 123-45-67'],
	['123456', '12-34-56'],
	['819012345678', '819012345678']
])('не теряет цифры при посимвольном наборе %s', async (digits, shown) => {
	server('phone', 'unused');
	render(Harness);
	const phone = field('Телефон');
	await userEvent.type(phone, digits);
	expect(phone).toHaveValue(digits);
	expect(payload().new.phones[0].phone).toBe(digits);
	await userEvent.tab();
	expect(phone).toHaveValue(shown);
});

it('по фокусу на телефоне из черновика предлагает клиента первой попытки, даже если номер записан с 8', async () => {
	const user = suggestionUser();
	server('phone', '89001234567');
	render(Harness, { phone: '89001234567' });
	await user.click(field('Телефон'));
	const row = (await suggestions())[0]!;
	await user.click(row);
	expect(payload()).toEqual({ existing: 13 });
});

it('восстановленный выбор нового клиента не открывает список по фокусу, стрелка снова запрашивает поиск', async () => {
	const user = suggestionUser();
	const fetch = server('phone', '890012');
	render(Harness, { phone: '890012', manual: true });
	await user.click(field('Телефон'));
	await vi.advanceTimersByTimeAsync(300);
	expect(fetch).not.toHaveBeenCalled();
	await user.keyboard('{ArrowDown}');
	expect((await suggestions())[0]).toHaveTextContent('Петров Семён');
});

it.each([
	['+8', '+8'],
	['+81', '+81'],
	['+8190123456', '+8190123456'],
	['+81901234567', '+81901234567'],
	['+79001234567', '+7 900 123-45-67']
])('после возврата в поле сохраняет явный префикс поиска %s', async (query, shown) => {
	const user = suggestionUser();
	const record = client(7, {
		phones: [
			{
				phone: query.startsWith('+81') || query === '+8' ? '819012345678' : '79001234567',
				note: ''
			}
		]
	});
	server('phone', query, [record]);
	render(Harness);
	const phone = field('Телефон');
	await user.type(phone, query);
	await suggestions();
	await user.tab();
	expect(phone).toHaveValue(shown);
	expect(payload().new.phones[0].phone).toBe(query.slice(1));
	await user.click(phone);
	expect((await suggestions())[0]).toHaveTextContent('Тестова Анна');
});

it('код в строке, отдельный выбор для второго телефона и полный номер в заказе', async () => {
	const user = suggestionUser();
	const fetch = server('phone', 'unused');
	render(Harness, { defaultCountry: 'RU' });
	const input = field('Телефон');
	expect(screen.getByRole('button', { name: /Россия.*\+7/ })).toBeVisible();
	expect(payload().new.phones).toHaveLength(0);
	await user.click(input);
	await user.paste('+1 (202) 555-0143');
	expect(input).toHaveValue('202 555-0143');
	expect(payload().new.phones).toEqual([{ phone: '12025550143', country: 'US', note: '' }]);
	await vi.advanceTimersByTimeAsync(300);
	expect(fetch).toHaveBeenCalledOnce();
	expect(new URL(fetch.mock.calls.at(-1)![0], 'http://localhost').searchParams.get('q')).toBe(
		'+12025550143'
	);
	await user.click(screen.getByRole('button', { name: /номер/i }));
	expect(screen.getByRole('button', { name: /Россия.*\+7/ })).toBeVisible();
	await user.type(screen.getByRole('textbox', { name: 'Номер 2' }), '89111234567');
	expect(payload().new.phones[1]).toEqual({ phone: '79111234567', country: 'RU', note: '' });
});

it('при открытии нового черновика на прежнем сервере не передаёт неизвестный параметр страны', async () => {
	const user = suggestionUser();
	const fetch = server('phone', 'unused');
	const { rerender } = render(Harness, { defaultCountry: 'BY' });
	const input = field('Телефон');
	await user.type(input, '290');
	await vi.advanceTimersByTimeAsync(300);
	expect(fetch).toHaveBeenCalledOnce();
	expect(fetch.mock.calls.at(-1)![0]).toContain('country=BY');
	fetch.mockClear();
	await rerender({ defaultCountry: undefined });
	await user.type(input, '0');
	await vi.advanceTimersByTimeAsync(300);
	expect(fetch).toHaveBeenCalledOnce();
	const query = new URL(fetch.mock.calls.at(-1)![0], 'http://localhost').searchParams;
	expect(query.has('country')).toBe(false);
	expect(screen.getByRole('button', { name: /Беларусь.*\+375/ })).toBeVisible();
});
