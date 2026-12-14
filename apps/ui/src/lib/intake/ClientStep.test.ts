import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { client } from '#lib/app/fixtures.test-helper.js';
import Harness from './ClientStepHarness.test-helper.svelte';

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});
afterEach(() => vi.unstubAllGlobals());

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

it('исправляет ФИО при уходе из поля и сохраняет отмену до следующей правки', async () => {
	server('name', 'нет совпадений');
	render(Harness);
	const name = field('ФИО');
	const typed = 'Иванов иВАН иванович';
	const corrected = 'Иванов Иван Иванович';
	await userEvent.type(name, typed);
	expect(name).toHaveValue(typed);
	expect(screen.queryByText(`Было «${typed}»`)).toBeNull();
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

it('Ctrl+Enter из ФИО не подменяет нового клиента первым совпадением из справочника', async () => {
	server('name', 'семен');
	render(Harness);
	await userEvent.type(field('ФИО'), 'семен');
	await screen.findAllByRole('option', hidden);
	await userEvent.keyboard('{Control>}{Enter}{/Control}');
	expect(payload().new.full_name).toBe('Семен');
});

it.each([
	['+7 (900) 12', '790012'],
	['8 900 12', '890012'],
	['90012', '90012']
])('выделяет совпавшие цифры дополнительного телефона при вводе %s', async (input, q) => {
	server('phone', input.startsWith('+') ? '+' + q : q);
	render(Harness);
	await userEvent.type(field('Телефон'), input);
	const row = (await screen.findAllByRole('option', hidden))[0]!;
	expect(row).toHaveTextContent('+7 900 123-45-67 · Петров Семён');
	expect(row.querySelector('mark')).toHaveTextContent('900 12');
	expect(payload().new.phones[0].phone).toBe(q);
	await userEvent.click(row);
	expect(payload()).toEqual({ existing: 13 });
});

it('ищет ФИО без учёта регистра и ё, показывает основной телефон и выбирает стрелками', async () => {
	server('name', 'сем');
	render(Harness);
	await userEvent.type(field('ФИО'), 'сем');
	const row = (await screen.findAllByRole('option', hidden))[0]!;
	expect(row).toHaveTextContent('Петров Семён · +7 911 222-33-44');
	expect(row.querySelector('mark')).toHaveTextContent('Сем');
	await waitFor(() => expect(field('ФИО')).toHaveAttribute('aria-activedescendant', row.id));
	await userEvent.keyboard('{ArrowDown}');
	expect(field('ФИО')).not.toHaveAttribute('aria-activedescendant', row.id);
	await userEvent.keyboard('{ArrowUp}{Enter}');
	expect(payload()).toEqual({ existing: 13 });
	expect(screen.queryByRole('button', { name: 'Отменить' })).toBeNull();
	expect(saved.full_name).toBe('ПЕТРОВ СЕМЁН');
});

it('позволяет оставить введённые данные для нового клиента', async () => {
	server('name', 'семен');
	render(Harness);
	await userEvent.type(field('ФИО'), 'семен');
	const rows = await screen.findAllByRole('option', hidden);
	expect(rows[0]!.querySelector('mark')).toHaveTextContent('Семён');
	await userEvent.click(rows.find((r) => r.textContent?.includes('Новый клиент'))!);
	expect(screen.queryAllByRole('option', hidden)).toHaveLength(0);
	await userEvent.tab();
	expect(payload().new.full_name).toBe('Семен');
});

it('не отправляет пустой код страны, закрывает устаревшие подсказки при редактировании', async () => {
	const fetch = server('phone', '89');
	render(Harness);
	const phone = field('Телефон');
	await userEvent.type(phone, '8');
	await new Promise((r) => setTimeout(r, 350));
	expect(fetch).not.toHaveBeenCalled();
	await userEvent.type(phone, '9');
	await screen.findAllByRole('option', hidden);
	await userEvent.type(phone, '0');
	await waitFor(() => expect(screen.queryAllByRole('option', hidden)).toHaveLength(0));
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
	server('phone', '89001234567');
	render(Harness, { phone: '89001234567' });
	await userEvent.click(field('Телефон'));
	const row = (await screen.findAllByRole('option', hidden))[0]!;
	await userEvent.click(row);
	expect(payload()).toEqual({ existing: 13 });
});

it('восстановленный выбор нового клиента не открывает список по фокусу, стрелка снова запрашивает поиск', async () => {
	const fetch = server('phone', '890012');
	render(Harness, { phone: '890012', manual: true });
	await userEvent.click(field('Телефон'));
	await new Promise((r) => setTimeout(r, 350));
	expect(fetch).not.toHaveBeenCalled();
	await userEvent.keyboard('{ArrowDown}');
	expect((await screen.findAllByRole('option', hidden))[0]).toHaveTextContent('Петров Семён');
});

it.each([
	['+8', '+8'],
	['+81', '+81'],
	['+8190123456', '+8190123456'],
	['+81901234567', '+81901234567'],
	['+79001234567', '+7 900 123-45-67']
])('после возврата в поле сохраняет явный префикс поиска %s', async (query, shown) => {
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
	await userEvent.type(phone, query);
	await screen.findAllByRole('option', hidden);
	await userEvent.tab();
	expect(phone).toHaveValue(shown);
	expect(payload().new.phones[0].phone).toBe(query.slice(1));
	await userEvent.click(phone);
	expect((await screen.findAllByRole('option', hidden))[0]).toHaveTextContent('Тестова Анна');
});
