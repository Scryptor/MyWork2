import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { Tooltip } from 'bits-ui';
import { tick } from 'svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import type { Assignment } from '$api/Assignment';
import { ApiError } from '#lib/api/client.js';
import Toaster from '#lib/ui/toast/Toaster.svelte';
import Page from './+page.svelte';

const api = vi.hoisted(() => ({
	listAssignments: vi.fn(),
	markAssignment: vi.fn(),
	getAssignmentNotice: vi.fn()
}));
vi.mock('#lib/api/assignments.js', () => api);
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: () => true, settings: { timezone: 'Europe/Moscow' } }
}));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/assignments') } }));

function assignment(id: number): Assignment {
	return {
		id,
		title: `Поручение №${id}`,
		version: 1,
		assignees: [],
		whole_team: true,
		author_id: 1,
		author_name: 'Илья',
		due_at: null,
		urgent: false,
		note: '',
		done: false,
		overdue: false,
		today: false,
		can_complete: true,
		steps: []
	};
}

beforeEach(() => {
	vi.resetAllMocks();
	api.getAssignmentNotice.mockResolvedValue({ text: '', version: 1 });
});

it('фоновое обновление при сбое сети сохраняет строки', async () => {
	const items = Array.from({ length: 150 }, (_, i) => assignment(i + 1));
	api.listAssignments
		.mockResolvedValueOnce({ items, total: items.length })
		.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
	render(Page, {}, { wrapper: Tooltip.Provider });
	await screen.findByText('Поручение №150');
	window.dispatchEvent(new Event('focus'));
	await waitFor(() => expect(api.listAssignments).toHaveBeenCalledTimes(2));
	await tick();
	expect(api.listAssignments.mock.calls[1]?.[0]).toMatchObject({ offset: 0, limit: 150 });
	expect(screen.getAllByText(/^Поручение №/)).toHaveLength(150);
	expect(screen.queryByText('Повторить')).toBeNull();
});

it('ошибка отметки возвращает флажок', async () => {
	api.listAssignments.mockResolvedValue({ items: [assignment(1)], total: 1 });
	api.markAssignment.mockRejectedValue(
		new ApiError(403, 'forbidden', 'Нельзя закрыть поручение', null)
	);
	render(Page, {}, { wrapper: Tooltip.Provider });
	render(Toaster, {}, { wrapper: Tooltip.Provider });
	const check = await screen.findByRole('checkbox', { name: 'Выполнено: Поручение №1' });
	await fireEvent.click(check);
	expect(await screen.findByText('Нельзя закрыть поручение')).toBeVisible();
	expect(check).not.toBeChecked();
	expect(check).toBeEnabled();
});

it('описание кнопки поручения включает срочность, шаги, исполнителя и просроченный срок', async () => {
	const row: Assignment = {
		...assignment(9),
		whole_team: false,
		urgent: true,
		overdue: true,
		due_at: '2020-03-12T10:00:00',
		assignees: [{ id: 2, name: 'Марина' }],
		steps: [
			{ title: 'Проверить', done: true },
			{ title: 'Позвонить', done: false }
		]
	};
	api.listAssignments.mockResolvedValue({ items: [row], total: 1 });
	render(Page, {}, { wrapper: Tooltip.Provider });
	const button = await screen.findByRole('button', { name: row.title });
	expect(button).toHaveAccessibleDescription(/Срочно.*1 из 2.*Марина.*Просрочено.*12\.03\.2020/);
});
