import type { LabelImportInput } from '$api/LabelImportInput';
import type { LabelProfile } from '$api/LabelProfile';
import { newDraftKey } from '#lib/intake/draft.js';

const profileKeys: (keyof LabelProfile)[] = [
	'id',
	'name',
	'width_mm',
	'height_mm',
	'q_length',
	'q_gap',
	'window_mm',
	'x_shift',
	'y_shift',
	'dpi',
	'mode',
	'darkness',
	'speed',
	'calibrated',
	'notes'
];
function object(v: unknown): Record<string, unknown> {
	return v !== null && typeof v === 'object' && !Array.isArray(v)
		? (v as Record<string, unknown>)
		: {};
}
export function tokenFor(v: unknown): string | null {
	return typeof v === 'string' && /^[a-fA-F0-9]{32}\.png$/.test(v) ? v : null;
}
export function importData(settings: unknown, presets: unknown): LabelImportInput {
	const raw = object(settings).profiles;
	if (!raw || typeof raw !== 'object' || Array.isArray(raw))
		throw new Error('В settings.json отсутствуют профили рулонов');
	if (!Array.isArray(presets)) throw new Error('В presets.json нужен список макетов');
	const profiles = Object.fromEntries(
		Object.entries(raw).map(([id, p]) => [
			id,
			Object.fromEntries(
				profileKeys.filter((k) => Object.hasOwn(object(p), k)).map((k) => [k, object(p)[k]])
			)
		])
	);
	const items = presets.map((v) => {
		const { template, profile, name } = object(v);
		const fields = { ...object(object(v).values) };
		if (template === 'editor') {
			const layout = object(fields.layout);
			if (Array.isArray(layout.layers)) {
				fields.layout = {
					...layout,
					layers: layout.layers.map((item) => {
						const layer = { ...object(item) };
						if (layer.kind === 'image') {
							delete layer.name;
							layer.src = tokenFor(layer.src) ?? '';
						}
						return layer;
					})
				};
			}
		}
		if (template === 'image') fields.image = tokenFor(fields.image) ?? '';
		return { template, profile, name, values: fields };
	});
	return { profiles, presets: items, images: {} };
}
function parts(data: LabelImportInput, i: number) {
	const preset = object(data.presets[i]),
		values = object(preset.values),
		layout = object(values.layout);
	const layers = Array.isArray(layout.layers) ? layout.layers.map(object) : [];
	return { preset, values, layout, layers };
}
export function missingLayers(data: LabelImportInput, i: number) {
	const { preset, values, layers } = parts(data, i);
	const missing = (src: unknown) => !data.images[tokenFor(src) ?? ''];
	if (preset.template === 'image' && missing(values.image)) return [-1];
	return layers.flatMap((layer, n) => (layer.kind === 'image' && missing(layer.src) ? [n] : []));
}
export function patchPreset(data: LabelImportInput, i: number, changes: Record<string, unknown>) {
	const presets = data.presets.slice();
	presets[i] = { ...object(presets[i]), ...changes };
	return { ...data, presets };
}
export function chooseSource(data: LabelImportInput, i: number, source: string) {
	return patchPreset(data, i, { values: { ...parts(data, i).values, code_source: source } });
}
export function patchLayer(
	data: LabelImportInput,
	i: number,
	n: number,
	pick: { icon: string } | { image: string } | null
): LabelImportInput {
	const { values, layout, layers } = parts(data, i);
	let images = data.images;
	let src = '';
	if (pick && 'image' in pick) {
		src = newDraftKey().replaceAll('-', '') + '.png';
		images = { ...images, [src]: pick.image };
	}
	if (n === -1) return patchPreset({ ...data, images }, i, { values: { ...values, image: src } });
	const l = layers[n]!;
	if (!pick) layers.splice(n, 1);
	else {
		const box = { x: l.x, y: l.y, w: l.w, h: l.h, ...(l.hidden ? { hidden: true } : {}) };
		layers[n] = 'icon' in pick ? { ...box, kind: 'icon', icon: pick.icon } : { ...l, src };
	}
	return patchPreset({ ...data, images }, i, {
		values: { ...values, layout: { ...layout, layers } }
	});
}

export async function readJson(file: File): Promise<unknown> {
	if (file.size > 1024 * 1024) throw new Error('JSON больше 1 МБ. Переносите макеты частями.');
	try {
		return JSON.parse(await file.text());
	} catch {
		throw new Error('Не удалось разобрать JSON. Проверьте файл Термопринта.');
	}
}
