import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import { expect, it, afterEach, vi } from 'vitest';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelPrinter } from '$api/LabelPrinter';
import * as api from '#lib/api/labels.js';
import type { LabelCatalog } from '$api/LabelCatalog';
import { Station } from './printers.svelte.js';
import Printers from './Printers.svelte';
import PrinterEdit from './PrinterEdit.svelte';

afterEach(() => vi.restoreAllMocks());
it('регистрация закрыта по умолчанию и сама не привязывает устройство', async () => {
	const profile = { name: 'Тест', id: 'plain', width_mm: 58, height_mm: 40 } as LabelProfile;
	const done = vi.fn();
	const save = vi.spyOn(api, 'saveLabelPrinter').mockResolvedValue({ id: 7 } as LabelPrinter);
	const pair = vi.spyOn(api, 'labelPairTicket');
	render(PrinterEdit, { profiles: [profile], printer: null, onsaved: done, oncancel: vi.fn() });
	expect(
		screen.getByRole('checkbox', { name: 'Доступен другим рабочим местам' })
	).not.toBeChecked();
	await fireEvent.input(screen.getByLabelText('Название принтера'), { target: { value: 'Стол' } });
	await fireEvent.input(screen.getByLabelText('Рабочее место'), { target: { value: 'Приёмка' } });
	await fireEvent.click(screen.getByRole('button', { name: 'Сохранить принтер' }));
	await waitFor(() => expect(done).toHaveBeenCalledWith({ id: 7 }));
	expect(save).toHaveBeenCalledWith({
		name: 'Стол',
		station: 'Приёмка',
		profile,
		emulator: false,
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
