import type { ChecklistDevice } from '$api/ChecklistDevice';
import type { ChecklistTemplate } from '$api/ChecklistTemplate';
import { normalizeSearch } from '#lib/format/search.js';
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

export function matchesDevice(template: ChecklistTemplate, device?: ChecklistDevice): boolean {
	const binding = template.device;
	if (!device || !binding) return false;
	return (
		normalizeSearch(binding.device_type) === normalizeSearch(device.device_type) &&
		normalizeSearch(binding.brand) === normalizeSearch(device.brand) &&
		normalizeSearch(binding.model) === normalizeSearch(device.model)
	);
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

export function suggestion(templates: ChecklistTemplate[], type: string, device?: ChecklistDevice) {
	const matches = templates.filter((t) => matchesDevice(t, device));
	const fallback = suggestTemplate(type);
	return {
		template:
			matches.length === 1
				? matches[0]!
				: (templates.find((t) => t.id === fallback) ?? builtins[0]!),
		ambiguous: matches.length > 1
	};
}
