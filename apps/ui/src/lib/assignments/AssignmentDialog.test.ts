import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, it, vi } from 'vitest';
import AssignmentDialog from './AssignmentDialog.svelte';

const api = vi.hoisted(() => ({ assignmentEmployees: vi.fn(), createAssignment: vi.fn() }));
vi.mock('#lib/api/assignments.js', () => api);
vi.mock('#lib/app/context.svelte.js', () => ({ app: { settings: { timezone: 'Europe/Moscow' } } }));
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

it('проверяет обе части крайнего срока и отправляет их по местному времени', async () => {
	const user = userEvent.setup();
	render(AssignmentDialog, { open: true, oncreated: vi.fn() });
	await user.type(screen.getByRole('textbox', { name: 'Название' }), 'Сдать кассу');
	await user.click(screen.getByRole('checkbox', { name: 'Вся смена' }));
	const day = screen.getByRole('textbox', { name: 'Крайний срок' });
	const time = screen.getByRole('textbox', { name: 'Время' });
	const save = screen.getByRole('button', { name: 'Дать поручение' });
	await user.type(day, '27.12.2026');
	await user.click(save);
	expect(api.createAssignment).not.toHaveBeenCalled();
	await user.type(time, '12:30');
	await user.type(time, '8');
	await user.click(save);
	expect(api.createAssignment).not.toHaveBeenCalled();
	await user.clear(time);
	await user.type(time, '1530');
	await user.click(save);
	await waitFor(() =>
		expect(api.createAssignment).toHaveBeenCalledWith(
			expect.objectContaining({ due_at: '2026-12-27T15:30:00' })
		)
	);
});

it('открывает новое поручение с пустым сроком после ошибки в предыдущем', async () => {
	const user = userEvent.setup();
	const { rerender } = render(AssignmentDialog, { open: true, oncreated: vi.fn() });
	await user.type(screen.getByRole('textbox', { name: 'Время' }), '99');
	await user.click(screen.getByRole('button', { name: 'Отмена' }));
	await rerender({ open: true });
	await user.type(screen.getByRole('textbox', { name: 'Название' }), 'Сдать кассу');
	await user.click(screen.getByRole('checkbox', { name: 'Вся смена' }));
	expect(screen.getByRole('textbox', { name: 'Время' })).toHaveValue('');
	await user.click(screen.getByRole('button', { name: 'Дать поручение' }));
	await waitFor(() =>
		expect(api.createAssignment).toHaveBeenCalledWith(expect.objectContaining({ due_at: null }))
	);
});
