import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { Order } from '$api/Order';
import type { NewOrder } from '$api/NewOrder';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { loadTemplates, saveTemplates } from '#lib/api/checklists.js';
import { ApiError } from '#lib/api/client.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { sameValue } from '#lib/orders/merge.js';
import { isPort } from './positions.js';
import {
	assignedDevices,
	bindings,
	matchesDevice,
	modelDevice,
	modelTemplateName,
	publicationMode,
	sameComposition,
	sameDevice
} from './suggestions.js';

export { sameComposition };

/** Исходный состав нужен для проверки одновременных правок с другого рабочего места. */
export interface TemplateChange {
	source: ChecklistTemplate;
	enabled: boolean;
	deviceChanged?: true;
}

export function hasTemplateChanges(change: TemplateChange, template?: ChecklistTemplate) {
	return change.source.id === template?.id && !sameComposition(change.source, template);
}

/** У отдельной копии свои гнёзда. Повтор записи той же копии порождает те же ключи. */
export function copyTemplateItems(template: ChecklistTemplate, id: string) {
	return template.items.map((item, index) =>
		isPort(item) ? { ...item, key: id + '-' + index } : item
	);
}

export function templateChangeLabel(source: ChecklistTemplate, device?: ChecklistDevice) {
	if (!device) return 'Сохранить шаблон при приёме, если указаны тип, бренд и модель';
	const mode = publicationMode(source, device);
	if (mode === 'split')
		return 'Сохранить отдельный шаблон для ' + device.brand + ' ' + device.model;
	return mode === 'update'
		? 'Обновить шаблон «' + source.name + '» при приёме'
		: 'Сохранить шаблон «' + modelTemplateName(device) + '» при приёме';
}

/** Вызывается после приёма. В библиотеку попадает только состав принятого чек-листа. */
export async function saveIntakeTemplate(
	order: Pick<Order, 'device_type' | 'brand' | 'model' | 'checklist'>,
	change: TemplateChange | null,
	replayedRequest?: Pick<NewOrder, 'device_type' | 'brand' | 'model' | 'checklist'>
) {
	if (!change?.enabled || !order.checklist) return;
	// После потери ответа сервер мог вернуть уже отредактированный заказ.
	if (
		replayedRequest &&
		(replayedRequest.device_type !== order.device_type ||
			replayedRequest.brand !== order.brand ||
			replayedRequest.model !== order.model ||
			replayedRequest.checklist?.published_template_id !== order.checklist.published_template_id ||
			!sameValue(replayedRequest.checklist?.template, order.checklist.template))
	)
		return;
	const device = modelDevice(order.device_type, order.brand, order.model);
	const { source } = change;
	const { template, published_template_id: publishedId } = order.checklist;
	if (!device || !hasTemplateChanges(change, template)) return;
	const mode = publicationMode(source, device);
	const update = mode === 'update';
	const name = update ? source.name : modelTemplateName(device);
	const id = update ? source.id : (publishedId ?? newDraftKey());
	const next = {
		id,
		name,
		device: update ? source.device : device,
		items: mode === 'split' ? copyTemplateItems(template, id) : template.items,
		...(template.outline ? { outline: template.outline } : {})
	};
	const epoch = sessionEpoch();

	// После конфликта версий перечитываем всю библиотеку и заново проверяем выбранную модель.
	for (let attempt = 0; epoch === sessionEpoch(); attempt++) {
		const library = await loadTemplates();
		if (epoch !== sessionEpoch()) return;
		const templates = [...library.templates];
		const existing = templates.find((t) => t.id === next.id);
		if (!update && existing) {
			if (sameValue(existing, next)) return;
			throw new Error('Сохранённую копию уже изменили на другом рабочем месте.');
		}
		if (mode !== 'create') {
			const index = templates.findIndex((t) => t.id === source.id);
			const target = templates[index];
			if (update && sameValue(target, next)) return;
			if (!target || !sameValue(target, source))
				throw new Error('Шаблон изменили или удалили на другом рабочем месте.');
			// Назначение переносится вместе с добавлением копии, под одной версией.
			if (update) templates[index] = next;
			else {
				const remaining = assignedDevices(target).filter((d) => !sameDevice(d, device));
				const original = { ...target, ...bindings(remaining) };
				if (remaining.length === 1) delete original.other_devices;
				templates[index] = original;
			}
		} else if (!publishedId) {
			// В ответе на повтор запроса из старой версии нет ключа создаваемой копии.
			const matches = templates.filter((t) => matchesDevice(t, device));
			if (matches.some((t) => sameComposition(t, template))) return;
			if (matches.length) throw new Error('Для этой модели уже есть другой шаблон.');
		}
		if (!update) templates.push(next);
		try {
			await saveTemplates({ version: library.version, templates });
			return name;
		} catch (error) {
			if (attempt || !(error instanceof ApiError && error.status === 409)) throw error;
		}
	}
}
