// @vitest-environment node
import { describe, expect, it } from 'vitest';
import { readAssignmentView, assignmentViewToSearch } from './view.js';

describe('вид доски поручений в адресе', () => {
	it('при открытии показывает поручения сотрудника, без отбора по сроку и срочности', () => {
		const view = readAssignmentView(new URLSearchParams());
		expect(view).toEqual({ scope: 'mine', urgent: false, period: 'any', assignment: null });
		expect(assignmentViewToSearch(view)).toBe('');
	});
	it('восстанавливает фильтры и выбранную карточку', () => {
		const view = { scope: 'given', urgent: true, period: 'overdue', assignment: 17 } as const;
		expect(readAssignmentView(new URLSearchParams(assignmentViewToSearch(view)))).toEqual(view);
	});
	it('пропускает неизвестный фильтр и некорректный номер карточки', () => {
		expect(
			readAssignmentView(new URLSearchParams('scope=no&period=no&assignment=-1&urgent=false'))
		).toEqual(readAssignmentView(new URLSearchParams()));
	});
});
