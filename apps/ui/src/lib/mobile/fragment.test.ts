import { afterEach, expect, it } from 'vitest';
import { takeCode } from './fragment.js';

afterEach(() => history.replaceState(null, '', '/'));

it('убирает ключ из адреса ровно один раз, сохраняя состояние маршрута', () => {
	const code = '01ab'.repeat(16);
	history.replaceState({ key: 7 }, '', '/pair#' + code);
	expect(takeCode()).toBe(code);
	expect(location.pathname + location.hash).toBe('/pair');
	expect(history.state).toEqual({ key: 7 });
	expect(takeCode()).toBeNull();
});
it('отбрасывает неверный фрагмент', () => {
	history.replaceState(null, '', '/capture#invalid');
	expect(takeCode()).toBeNull();
	expect(location.hash).toBe('');
});
