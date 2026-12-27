// @vitest-environment node
import { expect, it } from 'vitest';
import { fitStatuses } from './status-fit.js';

const more = (count: number) => (count >= 10 ? 48 : 40);

it('все статусы на точной границе не требуют места под меню', () => {
	expect(fitStatuses([45, 50, 53], 2, 156, 4, more)).toEqual([0, 1, 2]);
	expect(fitStatuses([45, 50, 53], 2, 155, 4, more)).toEqual([0, 2]);
	expect(fitStatuses([], -1, 200, 4, more)).toEqual([]);
});

it('сохраняет порядок и резервирует место для выбранного статуса в конце', () => {
	expect(fitStatuses([50, 55, 60, 65, 75], 4, 232, 4, more)).toEqual([0, 1, 4]);
	expect(fitStatuses([50, 55, 60, 65, 75], 4, 231, 4, more)).toEqual([0, 4]);
	expect(fitStatuses([50, 55, 60, 65, 750], 4, 220, 4, more)).toEqual([4]);
	expect(fitStatuses([50, 55, 60, 65, 75], 1, 220, 4, more)).toEqual([0, 1, 2]);
});

it('пересчитывает ширину кнопки при переходе от десяти скрытых статусов к девяти', () => {
	expect(fitStatuses(Array(11).fill(60), 0, 168, 4, more)).toEqual([0, 1]);
	expect(fitStatuses(Array(11).fill(60), 0, 167, 4, more)).toEqual([0]);
});
