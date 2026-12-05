import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import AssignmentDialog from './AssignmentDialog.svelte';

const api = vi.hoisted(() => ({ assignmentEmployees: vi.fn(), createAssignment: vi.fn() }));
vi.mock('#lib/api/assignments.js', () => api);
beforeEach(() => {
	vi.resetAllMocks();
	api.assignmentEmployees.mockResolvedValue([
		{ id: 8, name: 'Анна' },
		{ id: 9, name: 'Илья' }
	]);
	api.createAssignment.mockResolvedValue({ id: 1 });
});

it('создаёт одно поручение на двух сотрудников с общими шагами', async () => {
	const user = userEvent.setup();
	render(AssignmentDialog, { open: true, oncreated: vi.fn() });
	await user.type(screen.getByRole('textbox', { name: 'Название' }), 'Передать возвраты');
	await user.click(await screen.findByRole('checkbox', { name: 'Анна' }));
	await user.click(screen.getByRole('checkbox', { name: 'Илья' }));
	await user.type(
		screen.getByRole('textbox', { name: 'Шаги' }),
		'Собрать коробки{enter}Передать курьеру'
	);
	await user.click(screen.getByRole('button', { name: 'Дать поручение' }));
	await waitFor(() =>
		expect(api.createAssignment).toHaveBeenCalledWith(
			expect.objectContaining({
				title: 'Передать возвраты',
				assignee_ids: [8, 9],
				whole_team: false,
				steps: ['Собрать коробки', 'Передать курьеру']
			})
		)
	);
});

it('после выбора всей смены исполнители не передаются', async () => {
	const user = userEvent.setup();
	render(AssignmentDialog, { open: true, oncreated: vi.fn() });
	await user.type(screen.getByRole('textbox', { name: 'Название' }), 'Сдать кассу');
	await user.click(await screen.findByRole('checkbox', { name: 'Анна' }));
	await user.click(screen.getByRole('checkbox', { name: 'Вся смена' }));
	await user.click(screen.getByRole('button', { name: 'Дать поручение' }));
	await waitFor(() =>
		expect(api.createAssignment).toHaveBeenCalledWith(
			expect.objectContaining({ assignee_ids: [], whole_team: true })
		)
	);
});
