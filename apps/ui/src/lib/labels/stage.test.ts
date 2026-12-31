import { render, screen, fireEvent, waitFor } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { LabelCatalog } from '$api/LabelCatalog';
import type { LabelProfile } from '$api/LabelProfile';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelJob } from '$api/LabelJob';
import type { LabelSource } from '$api/LabelSource';
import * as api from '#lib/api/labels.js';
import { Station } from './printers.svelte.js';
import Receipt from './Receipt.svelte';
import Stage from './Stage.svelte';

const paper = { id: 'first', width_mm: 58, height_mm: 40 } as LabelProfile;
const printer = {
	id: 3,
	version: 1,
	name: 'Кабинет',
	station: 'Приём',
	online: true,
	shared: true,
	paired: true,
	profile: paper,
	status: 'Готов'
} as LabelPrinter;
const source: LabelSource = {
	kind: 'form',
	spec: { template: 'text', version: 1, values: { text: 'Тест' } }
};
afterEach(() => vi.restoreAllMocks());
it('приём драйвером виден отдельно от подтверждения физической печати', async () => {
	const reason = 'Проверьте очередь печати перед повтором';
	const receipt = render(Receipt, {
		job: {
			id: 12,
			count: 1,
			status: 'spooled',
			printer_name: 'Через драйвер · B1 Pro · Стойка',
			reason
		} as LabelJob
	});
	expect(screen.getByText('Передано в очередь печати')).toBeVisible();
	expect(screen.getByText(/Проверьте очередь печати перед повтором/)).toBeVisible();
	expect(screen.queryByText('Печать подтверждена')).toBeNull();
	await receipt.unmount();
});
it('перед повтором печати с неизвестным результатом показывает, что именно проверить', async () => {
	const reason = 'Результат неизвестен. Проверьте системную очередь и ленту';
	const receipt = render(Receipt, {
		job: { id: 9, count: 1, status: 'unknown', reason, printer_name: 'Стойка' } as LabelJob
	});
	expect(screen.getByText(reason)).toBeVisible();
	await receipt.unmount();
});
it('повтор клавиши не печатает, второе нажатие не дублирует задание, передача не выдаётся за успех', async () => {
	vi.spyOn(api, 'labelPrinters').mockResolvedValue([printer]);
	vi.spyOn(api, 'previewLabel').mockResolvedValue({
		width: 58,
		height: 40,
		total: 1,
		index: 0,
		copies: 1,
		token: 'first',
		png: 'AQI=',
		title: 'Текст',
		warnings: [],
		blockers: [],
		codes: []
	});
	const waiting = Promise.withResolvers<LabelJob>();
	const send = vi.spyOn(api, 'submitLabel').mockReturnValue(waiting.promise);
	const station = new Station({ profiles: [paper] } as LabelCatalog);
	await station.refresh();
	station.choose(3);
	const form = render(Stage, { source, station });
	const button = screen.getByRole('button', { name: /Напечатать/ });
	await waitFor(() => expect(button).toBeEnabled());
	await fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true, repeat: true });
	await fireEvent.keyDown(window, { key: 'Enter', ctrlKey: true, isComposing: true });
	expect(send).not.toHaveBeenCalled();
	await fireEvent.click(button);
	await fireEvent.click(button);
	expect(send).toHaveBeenCalledTimes(1);
	waiting.resolve({
		id: 5,
		count: 1,
		status: 'unknown',
		printer_name: 'Кабинет',
		reason: ''
	} as LabelJob);
	expect(await screen.findByText(/Результат неизвестен/)).toBeVisible();
	expect(screen.queryByText('Печать подтверждена')).not.toBeInTheDocument();
	await form.unmount();
	station.dispose();
});
it('шкаф даёт одну копию каждой выбранной ячейки, количество копий наклеек заказов не влияет', async () => {
	const tall = { ...paper, height_mm: 100 };
	vi.spyOn(api, 'labelPrinters').mockResolvedValue([{ ...printer, profile: tall }]);
	const pages = vi.spyOn(api, 'previewLabel').mockResolvedValue({
		width: 58,
		height: 40,
		total: 2,
		index: 0,
		copies: 1,
		token: 'rack',
		png: 'AQI=',
		title: 'Ячейки',
		warnings: [],
		blockers: [],
		codes: []
	});
	const station = new Station({ profiles: [paper] } as LabelCatalog);
	await station.refresh();
	station.choose(3);
	const form = render(Stage, {
		source: { kind: 'cells', rack_id: 4, shelf: null, cell: null, pages: '1,3', portrait: false },
		station,
		initialCopies: 5
	});
	const area = form.container.querySelector<HTMLElement>('.paper')!;
	expect(Number(area.style.getPropertyValue('--aspect'))).toBeCloseTo(100 / 58);
	await waitFor(() => expect(pages).toHaveBeenCalled());
	expect(pages.mock.calls[0]?.[0]).toMatchObject({ source: { pages: '1,3' }, copies: 1 });
	expect(screen.queryByText('Копий')).toBeNull();
	await form.unmount();
	station.dispose();
});
