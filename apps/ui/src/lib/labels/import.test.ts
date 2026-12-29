// @vitest-environment node
import { it, expect } from 'vitest';
import { importData, missingLayers, patchLayer, tokenFor } from './import.js';

const layers = [
	{ kind: 'image', x: 2, y: 1, w: 10, h: 10, name: 'PRIVATE-NAME', src: 'legacy' },
	{ kind: 'text', x: 15, y: 1, w: 16, h: 10, runs: [{ text: 'ШИМ', italic: true }] }
];
const source = {
	printer: 'PRIVATE-HOST',
	profiles: { x: { name: 'X', id: 'x', notes: 'Черновик', backend: 'PRIVATE-ADDRESS' } }
};
const preset = {
	id: 'PRIVATE-ID',
	name: 'Метка',
	template: 'editor',
	profile: 'x',
	values: { layout: { width: 43, height: 15, layers }, orientation: 'landscape' }
};
it('переносит только профили и поля макетов без адресов и исходного имени файла', () => {
	const data = importData(source, [preset]);
	expect(JSON.stringify(data)).not.toContain('PRIVATE-');
	expect(missingLayers(data, 0)).toEqual([0]);
	const fixed = patchLayer(data, 0, 0, { icon: 'fx:pcb' });
	expect(missingLayers(fixed, 0)).toEqual([]);
	expect(fixed.presets[0]).toMatchObject({
		values: {
			layout: { layers: [{ kind: 'icon', x: 2, y: 1, w: 10, h: 10, icon: 'fx:pcb' }, layers[1]] }
		}
	});
	expect(patchLayer(data, 0, 0, null).presets[0]).toMatchObject({
		values: { layout: { layers: [layers[1]] } }
	});
	expect(missingLayers(data, 0)).toEqual([0]);
});
it('не разрешает пути, подстановку внешней ссылки и неподходящий формат файла', () => {
	const png = 'a'.repeat(32) + '.png';
	expect(tokenFor(png)).toBe(png);
	for (const name of ['../' + png, 'https://example.invalid/' + png, 'foo.jpg'])
		expect(tokenFor(name)).toBeNull();
	expect(() => importData(source, {})).toThrow();
	expect(() => importData({ printer: {} }, [])).toThrow();
});
