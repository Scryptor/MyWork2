import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { client } from '#lib/app/fixtures.test-helper.js';
import { createAutosave } from '#lib/orders/autosave.js';
import { Tooltip } from 'bits-ui';
import ClientFields from './ClientFieldsHarness.test-helper.svelte';
import Fields from './ClientFields.svelte';
import type { ClientConflict, ClientField, ClientValues } from './editor.svelte.js';

const PHONES = [
	{ phone: '79211234567', note: '' },
	{ phone: '79001112233', note: 'раб' }
];

/**
 * A real autosave whose saves only record what went: the fields read their values from it as in the
 * panel. `asked` lists every phone list the fields gave it, `saved` every patch sent.
 */
function recordingAutosave() {
	const saved: Partial<ClientValues>[] = [];
	const autosave = createAutosave<ClientValues>({
		delayMs: 600,
		save: async (patch) => void saved.push(patch)
	});
	const edit = vi.spyOn(autosave, 'edit');
	const commit = vi.spyOn(autosave, 'commit');
	const asked = () =>
		[...edit.mock.calls, ...commit.mock.calls]
			.filter(([field]) => field === 'phones')
			.map(([, value]) => value as typeof PHONES);
	return { autosave, saved, asked };
}

describe('ClientFields', () => {
	it('добавление номера во второй карточке переводит фокус в неё же', async () => {
		const first = recordingAutosave();
		const second = recordingAutosave();
		render(ClientFields, {
			client: client(1, { phones: PHONES }),
			autosave: first.autosave,
			sources: []
		});
		const dialog = render(ClientFields, {
			client: client(2),
			autosave: second.autosave,
			sources: []
		});
		const fields = within(dialog.container);
		await userEvent.click(fields.getByRole('button', { name: '＋ номер' }));
		expect(fields.getByRole('textbox', { name: 'Номер 2' })).toHaveFocus();
		first.autosave.dispose();
		second.autosave.dispose();
	});

	it('скрытые поля клиента не видны и не попадают в правку', async () => {
		const { autosave, saved } = recordingAutosave();
		render(ClientFields, {
			client: client(5, { address: null, source: null, note: null }),
			autosave,
			sources: []
		});
		expect(screen.queryByRole('textbox', { name: 'Адрес' })).toBeNull();
		expect(screen.queryByRole('combobox', { name: 'Откуда узнали' })).toBeNull();
		expect(screen.queryByRole('textbox', { name: 'Заметка' })).toBeNull();
		const user = userEvent.setup();
		const name = screen.getByRole('textbox', { name: 'ФИО' });
		await user.clear(name);
		await user.type(name, 'Анна');
		await user.tab();
		expect(saved).toEqual([{ full_name: 'Анна' }]);
		autosave.dispose();
	});

	it('объединяет ФИО, номера и адрес в контактах, а условия обслуживания и заметку — в блоке сервиса', () => {
		const { autosave } = recordingAutosave();
		render(ClientFields, { client: client(5, { phones: PHONES }), autosave, sources: [] });
		const contacts = within(screen.getByRole('region', { name: 'Контакты' }));
		for (const name of ['ФИО', 'Телефон', 'Пометка', 'Номер 2', 'Пометка 2', 'Адрес']) {
			expect(contacts.getByRole('textbox', { name })).toBeVisible();
		}
		expect(contacts.getByRole('button', { name: '＋ номер' })).toBeVisible();
		const service = within(screen.getByRole('region', { name: 'Для сервиса' }));
		expect(service.getByRole('combobox', { name: 'Откуда узнали' })).toBeVisible();
		expect(service.getByRole('textbox', { name: 'Персональная скидка' })).toBeVisible();
		expect(service.getByRole('textbox', { name: 'Заметка' })).toBeVisible();
		expect(service.getByRole('switch', { name: 'Чёрный список' })).toBeVisible();
		autosave.dispose();
	});

	it('без права редактирования контакты остаются видны и нельзя менять номера', () => {
		const { autosave } = recordingAutosave();
		render(ClientFields, {
			client: client(5, { phones: PHONES }),
			autosave,
			sources: [],
			readonly: true
		});
		const contacts = within(screen.getByRole('region', { name: 'Контакты' }));
		expect(contacts.getByRole('textbox', { name: 'Номер 2' })).toBeDisabled();
		expect(contacts.queryByRole('button', { name: '＋ номер' })).toBeNull();
		expect(contacts.queryByRole('button', { name: 'Сделать основным' })).toBeNull();
		expect(contacts.queryByRole('button', { name: /^Убрать номер/ })).toBeNull();
		expect(screen.getByRole('switch', { name: 'Чёрный список' })).toBeDisabled();
		autosave.dispose();
	});

	it('a number erased with Backspace is never sent in pieces; the old one stays', async () => {
		const { autosave, saved, asked } = recordingAutosave();
		render(ClientFields, { client: client(5, { phones: PHONES }), autosave, sources: [] });
		const number = screen.getByRole('textbox', { name: 'Номер 2' });
		await userEvent.click(number);
		await userEvent.keyboard('{End}');
		for (let i = 0; i < 20; i++) await userEvent.keyboard('{Backspace}');
		expect(number).toHaveValue('');
		// Every list asked for has whole numbers only: from 5 digits on, then the old number again.
		for (const list of asked())
			for (const p of list) expect(p.phone.length).toBeGreaterThanOrEqual(5);
		expect(asked().at(-1)).toEqual(PHONES);
		await userEvent.tab();
		await autosave.flush();
		for (const patch of saved)
			for (const p of patch.phones ?? []) expect(p.phone.length).toBeGreaterThanOrEqual(5);
		expect(number).toHaveValue('+7 900 111-22-33');

		// A new whole number goes.
		await userEvent.click(number);
		await userEvent.clear(number);
		await userEvent.type(number, '+7 911 000-11-22');
		expect(asked().at(-1)).toEqual([PHONES[0], { phone: '79110001122', note: 'раб' }]);
		autosave.dispose();
	});

	it('disputed phones are read-only until «Оставить моё» or «Взять новое» decides', async () => {
		const { autosave, asked } = recordingAutosave();
		const onkeep = vi.fn();
		const ontake = vi.fn();
		const conflicts = new Map<ClientField, ClientConflict>([
			['phones', { mine: PHONES, theirs: [PHONES[0]!] }]
		]);
		render(ClientFields, {
			client: client(5, { phones: PHONES }),
			autosave,
			sources: [],
			conflicts,
			onkeep,
			ontake
		});
		expect(screen.getByRole('textbox', { name: 'Телефон' })).toBeDisabled();
		expect(screen.getByRole('textbox', { name: 'Пометка 2' })).toBeDisabled();
		expect(screen.queryByRole('button', { name: '＋ номер' })).toBeNull();
		expect(screen.queryByRole('button', { name: 'Сделать основным' })).toBeNull();
		expect(screen.queryByRole('button', { name: /^Убрать номер/ })).toBeNull();
		// The other fields stay editable.
		expect(screen.getByRole('textbox', { name: 'ФИО' })).toBeEnabled();

		const dispute = screen.getByRole('group', { name: /^Телефоны: изменили/ });
		await userEvent.click(within(dispute).getByRole('button', { name: 'Оставить моё' }));
		expect(onkeep).toHaveBeenCalledWith('phones');
		await userEvent.click(within(dispute).getByRole('button', { name: 'Взять новое' }));
		expect(ontake).toHaveBeenCalledWith('phones');
		expect(asked()).toEqual([]);
		autosave.dispose();
	});
});

it('сохраняет персональную скидку клиента с сотыми долями процента', async () => {
	const { autosave, saved } = recordingAutosave();
	render(ClientFields, { client: client(5), autosave, sources: [] });
	await userEvent.click(screen.getByRole('button', { name: 'Персональная скидка в процентах' }));
	const input = screen.getByRole('textbox', { name: 'Персональная скидка' });
	await userEvent.clear(input);
	await userEvent.type(input, '7,25');
	await autosave.flush();
	expect(saved.at(-1)).toEqual({ discount_rule: { percent_bps: 725 } });
});

it('не обнуляет персональную скидку при смене единиц без цены заказа', async () => {
	const { autosave, saved } = recordingAutosave();
	render(ClientFields, {
		client: client(5, { discount_rule: { percent_bps: 1000 } }),
		autosave,
		sources: []
	});
	const money = screen.getByRole('button', { name: 'Персональная скидка суммой' });
	await userEvent.click(money);
	await autosave.flush();
	expect(saved).toHaveLength(0);
	const input = screen.getByRole('textbox', { name: 'Персональная скидка' });
	expect(input).toHaveValue('10');
	await userEvent.clear(input);
	expect(money).toBeEnabled();
	autosave.dispose();
});

it('не отправляет часть ошибочно введённого процента', async () => {
	const { autosave, saved } = recordingAutosave();
	render(ClientFields, {
		client: client(5, { discount_rule: { percent_bps: 700 } }),
		autosave,
		sources: []
	});
	const input = screen.getByRole('textbox', { name: 'Персональная скидка' });
	await userEvent.clear(input);
	await userEvent.type(input, '105');
	await userEvent.tab();
	await autosave.flush();
	expect(screen.getByText('Укажите от 0 до 100 %')).toBeInTheDocument();
	expect(saved).toHaveLength(0);
	await userEvent.clear(input);
	await userEvent.type(input, '8');
	await autosave.flush();
	expect(saved.at(-1)).toEqual({ discount_rule: { percent_bps: 800 } });
});

it('не заменяет записанный номер обрывком, при переходе к выбору страны и при паузе', async () => {
	const { autosave, saved, asked } = recordingAutosave();
	const user = userEvent.setup();
	const first = { phone: '12025550143', country: 'US', note: 'рабочий' };
	render(ClientFields, {
		client: client(8, { phones: [first] }),
		defaultCountry: 'RU',
		autosave,
		sources: []
	});
	const number = screen.getByRole('textbox', { name: 'Телефон' });
	expect(number).toHaveValue('202 555-0143');
	await user.clear(number);
	await user.type(number, '+37529000');
	await autosave.flush();
	expect(asked()).toEqual([]);
	await user.click(screen.getByRole('button', { name: /\+375/ }));
	expect(asked()).toEqual([]);
	await user.keyboard('{Escape}');
	await user.click(number);
	await user.tab();
	expect(screen.getByText(/Проверьте длину/)).toBeVisible();
	expect(saved).toEqual([]);
	await user.clear(number);
	await user.paste('+375 29 000 00 00');
	expect(asked()).toEqual([]);
	await user.tab();
	await autosave.flush();
	expect(saved).toEqual([{ phones: [{ phone: '375290000000', country: 'BY', note: 'рабочий' }] }]);
	autosave.dispose();
});

it('очистка возвращает сохранённый номер, незавершённое исправление не переходит к соседу', async () => {
	const { autosave, saved } = recordingAutosave();
	const user = userEvent.setup();
	const first = { phone: '12025550143', country: 'US', note: 'рабочий' };
	const other = { phone: '123456', note: 'домашний' };
	const { rerender } = render(ClientFields, {
		client: client(8, { phones: [first, other] }),
		defaultCountry: 'RU',
		autosave,
		sources: []
	});
	const primary = () => screen.getByRole('textbox', { name: 'Телефон' });
	await user.clear(primary());
	await user.tab();
	expect(primary()).toHaveValue('202 555-0143');
	expect(saved).toEqual([]);
	await user.clear(primary());
	await user.keyboard('+37529');
	await user.click(screen.getByRole('button', { name: 'Убрать номер 1' }));
	await autosave.flush();
	expect(saved).toEqual([{ phones: [other] }]);
	await rerender({ client: client(8, { phones: [other] }) });
	expect(primary()).toHaveValue('12-34-56');
	autosave.dispose();
});

it('при попытке завершить ввод без blur сообщает об ошибке неполного номера', async () => {
	const { autosave, saved } = recordingAutosave();
	const { component } = render(
		Fields,
		{ client: client(8), defaultCountry: 'RU', autosave, sources: [] },
		{ wrapper: Tooltip.Provider }
	);
	const user = userEvent.setup();
	const input = screen.getByRole('textbox', { name: 'Телефон' });
	await user.clear(input);
	await user.keyboard('+37529');
	// В справочнике ждём только готовый номер, при возврате к приёму ещё и проверяем ввод.
	expect(component.hasPhoneEdit()).toBe(false);
	expect(component.hasPhoneEdit(true)).toBe(true);
	expect(component.finishPhones()).toBe(false);
	await autosave.flush();
	expect(input).toHaveAttribute('aria-invalid', 'true');
	expect(saved).toEqual([]);
	autosave.dispose();
});

it('пустая строка нового номера не задерживает переход из карточки', async () => {
	const { autosave, saved } = recordingAutosave();
	const { component } = render(
		Fields,
		{ client: client(8), defaultCountry: 'RU', autosave, sources: [] },
		{ wrapper: Tooltip.Provider }
	);
	const user = userEvent.setup();
	await user.click(screen.getByRole('button', { name: '＋ номер' }));
	const input = screen.getByRole('textbox', { name: 'Номер 2' });
	await user.type(input, '911');
	await user.clear(input);
	expect(component.finishPhones()).toBe(true);
	expect(component.hasPhoneEdit(true)).toBe(false);
	await autosave.flush();
	expect(saved).toEqual([]);
	autosave.dispose();
});

it('при уходе без blur финализирует готовый номер один раз', async () => {
	const { autosave, saved } = recordingAutosave();
	const { component } = render(
		Fields,
		{
			client: client(8, { phones: [{ phone: '12025550143', country: 'US', note: 'основной' }] }),
			defaultCountry: 'RU',
			autosave,
			sources: []
		},
		{ wrapper: Tooltip.Provider }
	);
	const user = userEvent.setup();
	const input = screen.getByRole('textbox', { name: 'Телефон' });
	await user.click(input);
	await user.paste('+375 29 000 00 00');
	expect(component.hasPhoneEdit()).toBe(true);
	expect(saved).toEqual([]);
	component.finishPhones();
	component.finishPhones();
	await autosave.flush();
	expect(saved).toEqual([{ phones: [{ phone: '375290000000', country: 'BY', note: 'основной' }] }]);
	expect(component.hasPhoneEdit()).toBe(false);
	autosave.dispose();
});
