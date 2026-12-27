// @vitest-environment node
import { beforeEach, expect, it, vi } from 'vitest';
import type { ChecklistTemplates } from '$api/ChecklistTemplates';
import { ApiError } from '#lib/api/client.js';
import { loadTemplates, saveTemplates } from '#lib/api/checklists.js';
import { resetSession } from '#lib/app/session-reset.js';
import { matchesDevice, modelTemplateName } from './suggestions.js';
import {
	hasTemplateChanges,
	sameComposition,
	saveIntakeTemplate,
	templateChangeLabel
} from './intake-template.js';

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

const x550 = { ...device, model: 'X550' };
const x560 = { ...device, model: 'X560' };
const shared = { ...custom, device: x550, other_devices: [x560] };

it('учитывает перемещение на одно деление и смену силуэта без изменения списка', async () => {
	const placed = { ...hdmi, position: { side: 'left' as const, offset: 2110 } };
	const source = { ...custom, items: [placed] };
	const moved = {
		...source,
		items: [{ ...placed, position: { ...placed.position, offset: 2111 } }]
	};
	const changed = { ...source, outline: 'tablet' as const };
	expect(hasTemplateChanges({ source, enabled: true }, changed)).toBe(true);
	expect(sameComposition(source, moved)).toBe(false);
	expect(sameComposition(source, { ...source, name: 'Переименован' })).toBe(true);
	library.templates = [source];
	await saveIntakeTemplate(
		{ ...device, checklist: { ...order().checklist, template: changed } },
		{ source, enabled: true }
	);
	expect(library.templates).toEqual([changed]);
});

it.each([x550, x560])(
	'переносит только $model в отдельную форму за одну запись и узнаёт её при повторе',
	async (selected) => {
		const other = { ...custom, id: 'alternative', device: selected };
		library.templates = [shared, other];
		const request = {
			...selected,
			checklist: { ...order(shared).checklist, published_template_id: 'accepted-copy' }
		};
		const pending = { source: shared, enabled: true };
		expect(templateChangeLabel(shared, selected)).toBe(
			'Сохранить отдельный шаблон для Lenovo ' + selected.model
		);
		await saveIntakeTemplate(request, pending);
		await saveIntakeTemplate(request, pending, request);
		expect(library.version).toBe(4);
		expect(library.templates).toHaveLength(3);
		const [original, preserved, copy] = library.templates;
		expect(matchesDevice(original!, selected)).toBe(false);
		expect(matchesDevice(original!, selected === x550 ? x560 : x550)).toBe(true);
		expect(preserved).toEqual(other);
		expect(original!.items[0]!.key).toBe('hdmi');
		expect(request.checklist.template.items.map((item) => item.key)).toEqual(['hdmi', 'vga']);
		expect(request.checklist.results[0]!.key).toBe('hdmi');
		expect(copy).toEqual({
			id: request.checklist.published_template_id,
			name: 'Ноутбук Lenovo ' + selected.model,
			device: selected,
			items: [
				{ ...hdmi, key: 'accepted-copy-0' },
				{ ...vga, key: 'accepted-copy-1' }
			]
		});
	}
);

it('после конфликта сохраняет у копии новые стабильные ключи гнёзд и исходные ключи остальных проверок', async () => {
	const placed = { ...hdmi, position: { side: 'back' as const, offset: 4242 } };
	const body = { key: 'body', label: 'Корпус', icon: 'body', group: 'Осмотр' };
	const request = {
		...x550,
		checklist: {
			...order(shared).checklist,
			published_template_id: 'split-copy',
			template: { ...shared, items: [body, placed] }
		}
	};
	library.templates = [shared];
	vi.mocked(saveTemplates).mockImplementationOnce(async () => {
		library = { version: 4, templates: [shared, general] };
		throw new ApiError(409, 'conflict', 'Шаблоны изменились', null);
	});
	const pending = { source: shared, enabled: true };
	await saveIntakeTemplate(request, pending);
	await saveIntakeTemplate(request, pending, request);
	expect(library.version).toBe(5);
	expect(library.templates).toHaveLength(3);
	const items = [body, { ...placed, key: 'split-copy-1' }];
	expect(library.templates.at(-1)!.items).toEqual(items);
	expect(vi.mocked(saveTemplates).mock.calls[0]![0].templates.at(-1)!.items).toEqual(items);
	expect(request.checklist.template.items[1]!.key).toBe('hdmi');
});

it('не отделяет модель из уже изменённой формы при конфликте версий', async () => {
	const remote = { ...shared, outline: 'desktop' as const };
	library.templates = [shared];
	vi.mocked(saveTemplates).mockImplementationOnce(async () => {
		library = { version: 4, templates: [remote] };
		throw new ApiError(409, 'conflict', 'Шаблоны изменились', null);
	});
	const request = {
		...x550,
		checklist: { ...order(shared).checklist, published_template_id: 'new-id' }
	};
	await expect(saveIntakeTemplate(request, { source: shared, enabled: true })).rejects.toThrow();
	expect(library.templates).toEqual([remote]);
});

it('копия с силуэтом получает идентификатор из заказа, даже если на ту же модель есть похожая форма', async () => {
	library.templates.push({ ...custom, items: [hdmi, vga] });
	const request = {
		...device,
		checklist: {
			...order().checklist,
			published_template_id: 'new-id',
			template: { ...order().checklist.template, outline: 'laptop' as const }
		}
	};
	await saveIntakeTemplate(request, change);
	expect(library.templates.at(-1)).toMatchObject({ id: 'new-id', outline: 'laptop', device });
});

it('при повторе не публикует под изменённым идентификатором и не заменяет одноимённую запись', async () => {
	const request = {
		...device,
		checklist: { ...order().checklist, published_template_id: 'our-id' }
	};
	const changed = {
		...device,
		checklist: { ...request.checklist, published_template_id: 'other-id' }
	};
	await saveIntakeTemplate(changed, change, request);
	expect(library.templates).toEqual([general]);
	library.templates = [general, { ...custom, id: 'our-id', device: x560 }];
	await expect(saveIntakeTemplate(request, change)).rejects.toThrow();
	expect(library.version).toBe(3);
});
