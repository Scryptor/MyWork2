import { Tooltip } from 'bits-ui';
import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { Assignment } from '$api/Assignment';
import AssignmentCard from './AssignmentCard.svelte';

const api = vi.hoisted(() => ({ markAssignmentStep: vi.fn(), markAssignment: vi.fn() }));
vi.mock('#lib/api/assignments.js', () => api);
const item: Assignment = {
	id: 3,
	version: 1,
	title: 'Собрать посылку',
	assignees: [
		{ id: 5, name: 'Илья' },
		{ id: 7, name: 'Анна' }
	],
	whole_team: false,
	author_id: 2,
	author_name: 'Игорь',
	due_at: null,
	urgent: false,
	note: '',
	done: false,
	overdue: false,
	today: false,
	can_complete: true,
	steps: [
		{ title: 'Упаковать', done: true },
		{ title: 'Отправить', done: false }
	]
};

it('отмечает общий шаг и показывает обновлённый прогресс обоим исполнителям', async () => {
	const user = userEvent.setup();
	api.markAssignmentStep.mockResolvedValue({
		...item,
		done: true,
		version: 2,
		steps: item.steps.map((s) => ({ ...s, done: true }))
	});
	render(
		AssignmentCard,
		{ item, onchanged: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.getByText('Илья, Анна')).toBeInTheDocument();
	expect(screen.getByText('1 из 2')).toBeInTheDocument();
	await user.click(screen.getByRole('checkbox', { name: 'Отправить' }));
	expect(await screen.findByText('2 из 2')).toBeInTheDocument();
	expect(api.markAssignmentStep).toHaveBeenCalledWith(3, 1, true);
});
it('сотрудник может читать чужой чек-лист', () => {
	render(
		AssignmentCard,
		{ item: { ...item, can_complete: false }, onchanged: vi.fn(), onclose: vi.fn() },
		{ wrapper: Tooltip.Provider }
	);
	expect(screen.getByRole('checkbox', { name: 'Отправить' })).toBeDisabled();
});

it.each([
	{ label: 'Отправить', steps: item.steps, operation: api.markAssignmentStep },
	{ label: 'Выполнено', steps: [], operation: api.markAssignment }
])(
	'отказ сервера возвращает отметку «$label» и позволяет повторить действие',
	async ({ label, steps, operation }) => {
		const user = userEvent.setup();
		let reject!: (e: Error) => void;
		operation.mockReturnValue(new Promise((_resolve, fail) => (reject = fail)));
		render(
			AssignmentCard,
			{ item: { ...item, steps }, onchanged: vi.fn(), onclose: vi.fn() },
			{ wrapper: Tooltip.Provider }
		);
		const check = screen.getByRole('checkbox', { name: label });
		await user.click(check);
		reject(new Error('offline'));
		await screen.findByRole('alert');
		expect(check).not.toBeChecked();
		const updated = {
			...item,
			steps: steps.map((s) => ({ ...s, done: true })),
			done: true,
			version: 2
		};
		operation.mockResolvedValue(updated);
		await user.click(check);
		expect(check).toBeChecked();
		expect(operation.mock.lastCall?.at(-1)).toBe(true);
	}
);
