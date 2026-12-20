import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import NoticeDialog from './NoticeDialog.svelte';

const api = vi.hoisted(() => ({ getAssignmentNotice: vi.fn(), saveAssignmentNotice: vi.fn() }));
vi.mock('#lib/api/assignments.js', () => api);

it.each(['Оставить мой текст', 'Взять новый текст'])(
	'спор версий объявления — %s',
	async (choice) => {
		vi.resetAllMocks();
		api.saveAssignmentNotice
			.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Изменено', null))
			.mockResolvedValueOnce({ text: 'мой', version: 8 });
		api.getAssignmentNotice.mockResolvedValue({ text: 'чужой', version: 7 });
		const onsaved = vi.fn();
		render(NoticeDialog, { open: true, notice: { text: 'первый', version: 6 }, onsaved });
		const field = screen.getByRole('textbox', { name: 'Текст объявления' });
		await fireEvent.input(field, { target: { value: 'мой' } });
		const save = screen.getByRole('button', { name: 'Сохранить' });
		await fireEvent.click(save);
		await fireEvent.click(await screen.findByRole('button', { name: choice }));
		if (choice === 'Взять новый текст') {
			expect(field).toHaveValue('чужой');
			expect(api.saveAssignmentNotice).toHaveBeenCalledTimes(1);
		} else {
			expect(field).toHaveValue('мой');
			await fireEvent.click(save);
			await waitFor(() => expect(onsaved).toHaveBeenCalledWith({ text: 'мой', version: 8 }));
			expect(api.saveAssignmentNotice).toHaveBeenNthCalledWith(2, { text: 'мой', version: 7 });
		}
	}
);
