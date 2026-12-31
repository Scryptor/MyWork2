import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import { expect, it, afterEach, vi } from 'vitest';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelPrinter } from '$api/LabelPrinter';
import * as api from '#lib/api/labels.js';
import type { LabelCatalog } from '$api/LabelCatalog';
import { Station } from './printers.svelte.js';
import Printers from './Printers.svelte';
import PrinterEdit from './PrinterEdit.svelte';
import Profile from './Profile.svelte';
import { newRoll } from './rolls.js';

afterEach(() => vi.restoreAllMocks());
it('регистрация GoDEX в браузере закрыта по умолчанию и сама не привязывает устройство', async () => {
	const profile = newRoll(58, 40, 2, 'D', 300)!;
	const done = vi.fn();
	const save = vi.spyOn(api, 'saveLabelPrinter').mockResolvedValue({ id: 7 } as LabelPrinter);
	const pair = vi.spyOn(api, 'labelPairTicket');
	render(PrinterEdit, { profiles: [profile], printer: null, onsaved: done, oncancel: vi.fn() });
	expect(screen.getByText(/откройте.*настольн/i)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Сохранить и подключить' })).toBeNull();
	await fireEvent.click(screen.getByRole('radio', { name: 'GoDEX GE330' }));
	expect(
		screen.getByRole('checkbox', { name: 'Доступен другим рабочим местам' })
	).not.toBeChecked();
	await fireEvent.input(screen.getByLabelText('Название принтера'), { target: { value: 'Стол' } });
	await fireEvent.input(screen.getByLabelText('Рабочее место'), { target: { value: 'Приёмка' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Сохранить без подключения' }));
	await waitFor(() => expect(done).toHaveBeenCalledWith({ id: 7 }));
	expect(save).toHaveBeenCalledWith({
		name: 'Стол',
		station: 'Приёмка',
		profile,
		emulator: false,
		system: false,
		shared: false,
		id: null,
		version: 0
	});
	expect(pair).not.toHaveBeenCalled();
});

it('при переходе к другому принтеру не подставляет чужие имя и общий доступ', async () => {
	const profile = { name: 'Тест', id: 'plain', width_mm: 58, height_mm: 40 } as LabelProfile;
	const catalog = { profiles: [profile] } as LabelCatalog;
	const printer = {
		id: 1,
		name: 'Первый',
		station: 'Касса',
		profile,
		shared: true,
		last_seen_seconds: 4
	} as LabelPrinter;
	const other = { ...printer, id: 2, name: 'Второй', shared: false };
	vi.spyOn(api, 'labelPrinters').mockResolvedValue([printer, other]);
	vi.spyOn(api, 'labelRolls').mockResolvedValue([]);
	vi.spyOn(api, 'labelQueue').mockResolvedValue([]);
	const station = new Station(catalog);
	try {
		await station.refresh();
		render(Printers, { station, catalog, manage: true, onprobe: vi.fn(), onchanged: vi.fn() });
		for (const target of [printer, other]) {
			await fireEvent.click(screen.getAllByRole('button', { name: 'Управление' })[0]!);
			await fireEvent.click(screen.getByRole('button', { name: 'Имя и общий доступ' }));
			expect(screen.getByLabelText('Название принтера')).toHaveValue(target.name);
			const share = screen.getByRole('checkbox', {
				name: 'Доступен другим рабочим местам'
			}) as HTMLInputElement;
			expect(share.checked).toBe(target.shared);
		}
		expect(screen.getAllByText(/Связь 4 с назад/)).toHaveLength(2);
	} finally {
		station.dispose();
	}
});

async function pickStock() {
	const button = (name: string) => screen.getByRole('button', { name });
	await fireEvent.click(button('Размеры этикеток'));
	await fireEvent.click(await screen.findByRole('button', { name: '100 × 150 мм' }));
	await fireEvent.click(button('3 мм'));
	await fireEvent.click(button('Подставить в форму'));
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
}

it('первый рулон при добавлении принтера передаёт параметры вырубки только по кнопке сохранения', async () => {
	const profile = newRoll(58, 40, 2, 'D', 300)!;
	const save = vi.spyOn(api, 'saveLabelPrinter').mockResolvedValue({ id: 72 } as LabelPrinter);
	render(PrinterEdit, { profiles: [profile], printer: null, onsaved: vi.fn(), oncancel: vi.fn() });
	await fireEvent.click(screen.getByRole('radio', { name: 'GoDEX GE330' }));
	await fireEvent.input(screen.getByLabelText('Рабочее место'), { target: { value: 'Касса' } });
	await pickStock();
	expect(save).not.toHaveBeenCalled();
	expect(screen.getByRole('combobox', { name: 'Первый рулон' })).toHaveTextContent(
		/100 × 150 мм.*зазор 3 мм/
	);
	await fireEvent.click(screen.getByRole('button', { name: 'Сохранить без подключения' }));
	expect(save).toHaveBeenCalledWith(
		expect.objectContaining({
			profile: expect.objectContaining({ q_length: 150, q_gap: 3, window_mm: 100 })
		})
	);
});
it('замена параметров в форме калибровки не двигает ленту до применения и удаляет сдвиг прежнего носителя', async () => {
	const initial = {
		...newRoll(58, 40, 2, 'T', 300)!,
		x_shift: 17,
		y_shift: 4,
		calibrated: 'учебный профиль'
	};
	const onapply = vi.fn();
	render(Profile, { initial, profiles: [initial], ondone: vi.fn(), onapply });
	await fireEvent.input(screen.getByLabelText('Ширина, мм'), { target: { value: '30' } });
	await pickStock();
	expect(onapply).not.toHaveBeenCalled();
	expect(screen.getByLabelText('Ширина, мм')).toHaveValue('100');
	expect(screen.getByLabelText('Высота, мм')).toHaveValue('150');
	expect(screen.getByLabelText('Зазор, мм')).toHaveValue('3');
	expect(screen.getByText(/Шаг подачи 153 мм/)).toBeVisible();
	await fireEvent.click(screen.getByRole('button', { name: 'Применить рулон' }));
	expect(onapply).toHaveBeenCalledWith(
		expect.objectContaining({
			x_shift: 0,
			y_shift: 0,
			q_gap: 3,
			q_length: 150,
			window_mm: 100,
			calibrated: '',
			mode: 'T'
		}),
		false
	);
});

it('ручное изменение вырубки сбрасывает старую калибровку и не мешает задать новые поправки', async () => {
	const initial = {
		...newRoll(58, 40, 2, 'D', 300)!,
		x_shift: -12,
		y_shift: 4,
		window_mm: 60,
		calibrated: 'Калибровка 58 × 40'
	};
	const onapply = vi.fn();
	render(Profile, { initial, profiles: [initial], onapply, ondone: vi.fn() });
	const change = (name: string, value: string) =>
		fireEvent.input(screen.getByLabelText(name), { target: { value } });
	await change('Ширина, мм', '43');
	await change('Высота, мм', '15');
	expect(screen.getByLabelText('Окно печати, мм')).toHaveValue('43');
	expect(screen.getByLabelText('Длина в команде, мм')).toHaveValue('15');
	expect(screen.getByLabelText('Сдвиг X, точек')).toHaveValue('0');
	expect(screen.getByLabelText('Сдвиг Y, точек')).toHaveValue('0');
	expect(screen.queryByText('Калибровка 58 × 40')).toBeNull();
	await change('Сдвиг X, точек', '5');
	await change('Окно печати, мм', '45');
	await fireEvent.click(screen.getByRole('button', { name: 'Применить рулон' }));
	expect(onapply).toHaveBeenCalledWith(
		expect.objectContaining({
			name: expect.stringContaining('43 × 15'),
			width_mm: 43,
			height_mm: 15,
			q_length: 15,
			q_gap: 2,
			x_shift: 5,
			y_shift: 0,
			window_mm: 45,
			calibrated: ''
		}),
		false
	);
});

it('название нового профиля различает одинаковые размеры с разным зазором и бережёт своё имя', async () => {
	const initial = newRoll(58, 40, 2, 'D', 300)!;
	render(Profile, { initial, profiles: [initial], ondone: vi.fn() });
	await pickStock();
	const name = screen.getByLabelText('Название рулона');
	const gap = screen.getByLabelText('Зазор, мм');
	expect(name).toHaveValue('100 × 150 мм · термо · зазор 3 мм');
	await fireEvent.input(gap, { target: { value: '0' } });
	expect(name).toHaveValue('100 × 150 мм · термо · без зазора');
	await fireEvent.input(name, { target: { value: 'Лента мастерской' } });
	await fireEvent.input(gap, { target: { value: '2' } });
	expect(name).toHaveValue('Лента мастерской');
});
