import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { Order } from '$api/Order';
import type { NewOrder } from '$api/NewOrder';
import { sessionEpoch } from '#lib/app/session-reset.js';
import { loadTemplates, saveTemplates } from '#lib/api/checklists.js';
import { ApiError } from '#lib/api/client.js';
import { newDraftKey } from '#lib/intake/draft.js';
import { sameValue } from '#lib/orders/merge.js';
import { matchesDevice, modelDevice, modelTemplateName } from './suggestions.js';

/** Исходный состав нужен для проверки одновременных правок с другого рабочего места. */
export interface TemplateChange {
	source: ChecklistTemplate;
	enabled: boolean;
}

export function hasTemplateChanges(change: TemplateChange, template?: ChecklistTemplate) {
	return change.source.id === template?.id && !sameValue(change.source.items, template.items);
}

export function templateChangeLabel(source: ChecklistTemplate, device?: ChecklistDevice) {
	if (!device) return 'Сохранить шаблон при приёме, если указаны тип, бренд и модель';
	return matchesDevice(source, device)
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
			!sameValue(replayedRequest.checklist?.template, order.checklist.template))
	)
		return;
	const device = modelDevice(order.device_type, order.brand, order.model);
	const { source } = change;
	const { id, items } = order.checklist.template;
	if (!device || !hasTemplateChanges(change, order.checklist.template)) return;
	const update = matchesDevice(source, device);
	const name = update ? source.name : modelTemplateName(device);
	const epoch = sessionEpoch();

	// После конфликта версий перечитываем всю библиотеку и заново проверяем выбранную модель.
	for (let attempt = 0; epoch === sessionEpoch(); attempt++) {
		const library = await loadTemplates();
		if (epoch !== sessionEpoch()) return;
		const templates = [...library.templates];
		const matches = templates.filter((t) => matchesDevice(t, device));
		if (update) {
			const target = matches.find((t) => t.id === id);
			if (sameValue(target?.items, items)) return;
			if (!target || !sameValue(target, source))
				throw new Error('Шаблон изменили или удалили на другом рабочем месте.');
			templates[templates.indexOf(target)] = { ...target, items };
		} else {
			if (matches.some((t) => sameValue(t.items, items))) return;
			if (matches.length) throw new Error('Для этой модели уже есть другой шаблон.');
			templates.push({ id: newDraftKey(), name, device, items });
		}
		try {
			await saveTemplates({ version: library.version, templates });
			return name;
		} catch (error) {
			if (attempt || !(error instanceof ApiError && error.status === 409)) throw error;
		}
	}
}
