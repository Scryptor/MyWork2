// @vitest-environment node
import { expect, it } from 'vitest';
import { builtins } from './catalog.js';
import { combineTemplates, matchesDevice, modelDevice, suggestion } from './suggestions.js';

const laptop = builtins.find((t) => t.id === 'laptop')!;
const device = { device_type: 'Ноутбук', brand: 'Нова', model: 'Серия 3+' };
const profile = { ...laptop, device, id: 'new', name: 'Нова специальный' };

it('учитывает тип, бренд, точную модель и сохраняет значимые символы и цифры', () => {
	expect(matchesDevice(profile, modelDevice('ноутбук', 'НОВА', ' серия  3+  '))).toBe(true);
	expect(matchesDevice(profile, { ...device, model: 'Серия 3' })).toBe(false);
	expect(matchesDevice(profile, { ...device, model: 'Серия 3+ 2024' })).toBe(false);
	expect(matchesDevice(profile, { ...device, brand: 'Другая' })).toBe(false);
	expect(matchesDevice(profile, { ...device, device_type: 'Телефон' })).toBe(false);
	expect(matchesDevice(profile, undefined)).toBe(false);
	expect(matchesDevice(laptop, device)).toBe(false);
	expect(modelDevice('Ноутбук', 'Нова', ' ')).toBeUndefined();
	expect(modelDevice('Телефон', 'а'.repeat(257), 'Я')).toBeUndefined();
});

it('единственное совпадение приоритетнее общего шаблона, для нескольких остаётся выбор', () => {
	const custom = { ...laptop, name: 'Наша форма' };
	const options = combineTemplates([profile, custom]);
	expect(options.filter((t) => t.id === laptop.id)).toEqual([custom]);
	expect(suggestion(options, 'Ноутбук', device)).toEqual({ template: profile, ambiguous: false });
	expect(suggestion(options, 'Ноутбук')).toEqual({ template: custom, ambiguous: false });
	expect(suggestion([...options, { ...profile, id: 'second' }], 'Ноутбук', device)).toEqual({
		template: custom,
		ambiguous: true
	});
	expect(suggestion(options, 'Аппарат').template.id).toBe('universal');
});

const x550 = { device_type: 'Ноутбук', brand: 'Lenovo', model: 'X550' };
const fast = { ...profile, id: 'fast', name: 'Быстрый осмотр' };
const shared = { ...profile, other_devices: [x550] };

it('дополнительное назначение сильнее истории других форм, учитывает модель целиком', () => {
	const forms = combineTemplates([fast, shared]);
	const history = [{ id: 'fast', count: 6 }];
	const normalized = { ...x550, brand: ' LENOVO ', model: 'x550 ' };
	expect(matchesDevice(shared, normalized)).toBe(true);
	expect(matchesDevice(shared, { ...x550, model: 'X550A' })).toBe(false);
	expect(suggestion(forms, 'Ноутбук', normalized, history).template).toBe(shared);
});

it('учитывает частоту и при равенстве порядок свежести с сервера среди назначенных форм', () => {
	const forms = combineTemplates([shared, { ...fast, device: x550 }]);
	const history = [
		{ id: 'laptop', count: 12 },
		{ id: 'fast', count: 2 },
		{ id: 'new', count: 2 }
	];
	expect(suggestion(forms, 'Ноутбук', x550, history)).toMatchObject({
		template: { id: 'fast' },
		ambiguous: false
	});
	expect(suggestion(forms, 'Ноутбук', x550, history.slice(0, 1))).toEqual({
		template: laptop,
		ambiguous: true
	});
});

it('применяет актуальную редакцию из истории только по идентификатору и для полной модели', () => {
	const forms = combineTemplates([{ ...fast, id: 'copy' }, fast]);
	const history = [
		{ id: 'removed', count: 7 },
		{ id: 'fast', count: 4 },
		{ id: 'laptop', count: 2 }
	];
	expect(suggestion(forms, 'Ноутбук', x550, history).template).toBe(fast);
	expect(suggestion(forms, 'Ноутбук', undefined, history).template).toBe(laptop);
	expect(suggestion(forms, 'Ноутбук', x550, history.slice(0, 1)).template).toBe(laptop);
});
