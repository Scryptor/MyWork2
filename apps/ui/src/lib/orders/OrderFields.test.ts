import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, beforeAll, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { createAutosave } from './autosave.js';
import type { Conflict, OrderField, OrderValues } from './editor.svelte.js';
import OrderFields from './OrderFields.svelte';

vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can: (p: string) => p === 'orders_edit',
		me: { user_id: 3 },
		points: [],
		activePoints: [],
		statusById: () => undefined
	}
}));

beforeAll(() => {
	Element.prototype.hasPointerCapture ??= () => false;
	Element.prototype.releasePointerCapture ??= () => {};
	Element.prototype.scrollIntoView ??= () => {};
});

afterEach(() => toast.clear());

function show(masterId: number | null, master: string, conflict = false) {
	const pending = Promise.withResolvers<void>();
	const save = vi.fn(() => pending.promise);
	const autosave = createAutosave<OrderValues>({ save, delayMs: 600 });
	const ontake = vi.fn();
	const conflicts = new Map<OrderField, Conflict>();
	if (conflict) conflicts.set('master_user_id', { mine: 3, theirs: masterId });
	const masters = [
		{ id: 3, display_name: 'Антон', active: true },
		{ id: 5, display_name: 'Борис', active: true }
	];
	render(
		OrderFields,
		{
			order: order(7, { master_user_id: masterId, master }),
			autosave,
			dictionaries: { masters, warranty: [] },
			payments: null,
			client: null,
			warrantyCases: { items: [], active: undefined, failed: false, retry: vi.fn() },
			onwarranty: vi.fn(),
			conflicts,
			ontake
		},
		{ wrapper: Tooltip.Provider }
	);
	return {
		field: screen.getByRole('combobox', { name: 'Мастер' }),
		save,
		pending,
		ontake,
		autosave
	};
}

it('если отметку мастера сняли, отказ не мешает сохранить выполненные работы', async () => {
	const { field, save, pending, autosave } = show(null, '-');
	autosave.edit('work_done', 'Чистка');
	autosave.commit('master_user_id', 3);
	const message = 'Мастер не найден или отключён';
	save.mockResolvedValue(undefined);
	pending.reject(
		new ApiError(422, 'validation', message, {
			code: 'validation',
			message,
			fields: [{ field: 'master_user_id', code: 'invalid', message }],
			current_version: null,
			permission: null,
			retry_after_secs: null,
			diagnostics: []
		})
	);
	await waitFor(() => expect(autosave.pending).toEqual({}));
	expect(field).toHaveTextContent('Не выбран');
	expect(toast.items.at(-1)?.message).toBe(message);
	expect(save).toHaveBeenLastCalledWith({ work_done: 'Чистка' });
});

it('мастер может взять свободный заказ только на себя и не может сразу снять назначение', async () => {
	const { field, save, pending } = show(null, '-');
	field.focus();
	await userEvent.keyboard('{Enter}');
	const options = await screen.findAllByRole('option', { hidden: true });
	expect(options.map((o) => o.textContent?.trim())).toEqual(['Не выбран', 'Антон']);
	await userEvent.click(options[1]!);
	expect(save).toHaveBeenCalledWith({ master_user_id: 3 });
	expect(field).toBeDisabled();
	pending.resolve();
});

it.each([
	[3, 'Антон'],
	[5, 'Борис'],
	[null, 'Ⅲ'],
	[null, 'Указанный в старой базе']
] as const)('мастер видит назначение %s «%s», но не может его изменить', (id, name) => {
	const { field } = show(id, name);
	expect(field).toHaveTextContent(name);
	expect(field).toBeDisabled();
	expect(screen.getByRole('textbox', { name: 'Выполненные работы' })).toBeEnabled();
});

it('после одновременного назначения можно только принять нового мастера', async () => {
	const { ontake } = show(5, 'Борис', true);
	expect(screen.queryByRole('button', { name: 'Оставить моё' })).toBeNull();
	await userEvent.click(screen.getByRole('button', { name: 'Взять новое' }));
	expect(ontake).toHaveBeenCalledWith('master_user_id');
});
