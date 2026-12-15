import { beforeEach, expect, it, vi } from 'vitest';
import type { ChecklistTemplates } from '$api/ChecklistTemplates';
import { ApiError } from '#lib/api/client.js';
import { loadTemplates, saveTemplates } from '#lib/api/checklists.js';
import { resetSession } from '#lib/app/session-reset.js';
import { modelTemplateName } from './suggestions.js';
import { saveIntakeTemplate } from './intake-template.js';

vi.mock('#lib/api/checklists.js', () => ({ loadTemplates: vi.fn(), saveTemplates: vi.fn() }));

const device = { device_type: 'Ноутбук', brand: 'Lenovo', model: 'ThinkPad T14' };
const hdmi = { key: 'hdmi', group: 'Разъёмы', label: 'HDMI', icon: 'hdmi' };
const vga = { key: 'vga', group: 'Разъёмы', label: 'VGA', icon: 'vga' };
const general = { id: 'laptop', name: 'Ноутбук', items: [hdmi] };
const custom = { ...general, id: 't14', name: 'Проверка T14', device };
const order = (base = general) => ({
	...device,
	checklist: {
		template: { ...base, items: [hdmi, vga] },
		results: [{ key: 'hdmi', note: 'Скол', status: 'defect' as const }],
		photos: [{ attachment_id: 7, description: 'Скол', x: 0, y: 0, width: 1, height: 1 }],
		note: 'Только в заказе'
	}
});
const change = { source: general, enabled: true };
let library: ChecklistTemplates;
beforeEach(() => {
	vi.resetAllMocks();
	library = { version: 3, templates: [general] };
	vi.mocked(loadTemplates).mockImplementation(async () => library);
	vi.mocked(saveTemplates).mockImplementation(async (next) => {
		library = { ...next, version: next.version + 1 };
		return library;
	});
});

it('создаёт отдельный шаблон по принятому устройству без результатов, не дублирует его при повторе', async () => {
	await saveIntakeTemplate(order(), change);
	await saveIntakeTemplate(order(), change);
	expect(library).toEqual({
		version: 4,
		templates: [
			general,
			{
				id: expect.any(String),
				device,
				name: 'Ноутбук Lenovo ThinkPad T14',
				items: [hdmi, vga]
			}
		]
	});
	expect(library.templates[1]!.id).not.toBe('laptop');
	expect(Array.from(modelTemplateName({ ...device, model: 'я'.repeat(60) }))).toHaveLength(48);
});

it('сохраняет собственное название выбранного шаблона модели и не меняет другой вариант', async () => {
	const other = { ...custom, id: 'second', name: 'Полный осмотр' };
	library.templates = [custom, other];
	await saveIntakeTemplate(order(custom), { source: custom, enabled: true });
	expect(library.templates).toEqual([{ ...custom, items: [hdmi, vga] }, other]);
});

it('без модели, при отказе от сохранения или без изменения состава библиотека не нужна', async () => {
	await saveIntakeTemplate({ ...order(), model: '' }, change);
	await saveIntakeTemplate(order(), { ...change, enabled: false });
	await saveIntakeTemplate({ ...order(), checklist: null }, change);
	await saveIntakeTemplate(order(), null);
	await saveIntakeTemplate(order(), { ...change, source: order().checklist.template });
	expect(loadTemplates).not.toHaveBeenCalled();
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('после смены сеанса во время загрузки не записывает шаблон под другим пользователем', async () => {
	vi.mocked(loadTemplates).mockImplementationOnce(async () => {
		resetSession();
		return library;
	});
	await saveIntakeTemplate(order(), change);
	expect(saveTemplates).not.toHaveBeenCalled();
});

it('повтор приёма после потери ответа не публикует чужие изменения заказа', async () => {
	const sent = order();
	await saveIntakeTemplate({ ...order(), model: 'ThinkPad T15' }, change, sent);
	const changed = order();
	changed.checklist.template.items = [vga];
	await saveIntakeTemplate(changed, change, sent);
	expect(loadTemplates).not.toHaveBeenCalled();
	await saveIntakeTemplate(order(), change, sent);
	expect(library.templates).toHaveLength(2);
});

it('при конфликте другой модели повторяет запись, сохраняя добавленный другой сменой шаблон', async () => {
	const remote = { ...custom, device: { ...device, model: 'T15' } };
	vi.mocked(saveTemplates).mockImplementationOnce(async () => {
		library = { version: 4, templates: [general, remote] };
		throw new ApiError(409, 'conflict', 'Шаблоны изменились', null);
	});
	await saveIntakeTemplate(order(), change);
	expect(library.version).toBe(5);
	expect(library.templates).toEqual([general, remote, expect.objectContaining({ device })]);
});

it('не перезаписывает правки другой смены, не воскрешает удалённый шаблон и не создаёт дубликат', async () => {
	const remote = { ...custom, items: [vga] };
	library.templates = [remote];
	await expect(
		saveIntakeTemplate(order(custom), { source: custom, enabled: true })
	).rejects.toThrow();
	await expect(saveIntakeTemplate(order(), change)).rejects.toThrow();
	library.templates = [];
	await expect(
		saveIntakeTemplate(order(custom), { source: custom, enabled: true })
	).rejects.toThrow();
	expect(saveTemplates).not.toHaveBeenCalled();
});
