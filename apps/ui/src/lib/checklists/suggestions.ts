import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import type { ChecklistTemplateUsage } from '$api/ChecklistTemplateUsage';
import { normalizeSearch } from '#lib/format/search.js';
import { sameValue } from '#lib/orders/merge.js';
import { builtins, suggestTemplate } from './catalog.js';

export function modelDevice(
	type: string,
	brand: string,
	model: string
): ChecklistDevice | undefined {
	const device = { device_type: type.trim(), brand: brand.trim(), model: model.trim() };
	return Object.values(device).every(
		(value) => value && Array.from(value).length <= 256 && !/\p{Cc}/u.test(value)
	)
		? device
		: undefined;
}

export function assignedDevices(template: ChecklistTemplate) {
	return template.device ? [template.device, ...(template.other_devices ?? [])] : [];
}

export function bindings([device, ...others]: ChecklistDevice[]) {
	return { ...(device ? { device } : {}), ...(others.length ? { other_devices: others } : {}) };
}

function deviceKey(d: ChecklistDevice) {
	return JSON.stringify([d.device_type, d.brand, d.model].map(normalizeSearch));
}

export function knownDevices(templates: ChecklistTemplate[]) {
	const known = new Map<string, ChecklistDevice>();
	for (const d of templates.flatMap(assignedDevices)) {
		const key = deviceKey(d);
		if (!known.has(key)) known.set(key, d);
	}
	return known;
}

export function sameDevice(binding: ChecklistDevice, device: ChecklistDevice): boolean {
	return deviceKey(binding) === deviceKey(device);
}

export function matchesDevice(template: ChecklistTemplate, device?: ChecklistDevice): boolean {
	return !!device && assignedDevices(template).some((entry) => sameDevice(entry, device));
}

/** Подпись флажка, ключ в заказе и запись в библиотеку должны соответствовать одному действию. */
export function publicationMode(source: ChecklistTemplate, device: ChecklistDevice) {
	if (!matchesDevice(source, device)) return 'create';
	return source.other_devices?.length ? 'split' : 'update';
}

export function sameComposition(a?: ChecklistTemplate, b?: ChecklistTemplate): boolean {
	return a?.outline === b?.outline && sameValue(a?.items, b?.items);
}

export function modelTemplateName(device: ChecklistDevice) {
	const name = [device.device_type, device.brand, device.model].join(' ').replace(/\s+/g, ' ');
	return Array.from(name).slice(0, 48).join('').trimEnd();
}

export function combineTemplates(saved: ChecklistTemplate[]): ChecklistTemplate[] {
	const overrides = new Map(saved.map((t) => [t.id, t]));
	return [
		...builtins.map((t) => overrides.get(t.id) ?? t),
		...saved.filter((t) => !builtins.some((b) => b.id === t.id))
	];
}

/** Сервер уже упорядочил историю по частоте, свежести и идентификатору. */
export function recommendations(
	templates: ChecklistTemplate[],
	device?: ChecklistDevice,
	usage: ChecklistTemplateUsage[] = []
) {
	if (!device) return [];
	const ranks = new Map(usage.map((entry, index) => [entry.id, index]));
	return templates
		.map((template) => ({
			template,
			assigned: matchesDevice(template, device),
			rank: ranks.get(template.id) ?? usage.length
		}))
		.filter((entry) => entry.assigned || entry.rank < usage.length)
		.sort(
			(a, b) =>
				Number(b.assigned) - Number(a.assigned) ||
				a.rank - b.rank ||
				a.template.id.localeCompare(b.template.id)
		);
}

export function suggestion(
	templates: ChecklistTemplate[],
	type: string,
	device?: ChecklistDevice,
	usage: ChecklistTemplateUsage[] = []
) {
	const [first, second] = recommendations(templates, device, usage);
	const ambiguous = !!second?.assigned && first?.rank === usage.length;
	const fallback = suggestTemplate(type);
	return {
		template:
			first && !ambiguous
				? first.template
				: (templates.find((t) => t.id === fallback) ?? builtins[0]!),
		ambiguous
	};
}
