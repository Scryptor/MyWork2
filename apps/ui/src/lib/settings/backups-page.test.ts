import { mockIPC } from '@tauri-apps/api/mocks';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { fakeDesktop, leaveDesktop } from '#lib/platform/fake-desktop.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';

// «Резервные копии» as a page: the copies, the progress of a copy, the restore at the next start, the offer
// of the settings of MyWork 2, the reasons that replace the screen, a refusal of the server under its field.
const api = vi.hoisted(() => ({
	getBackups: vi.fn(),
	updateBackupSettings: vi.fn(),
	startBackup: vi.fn(),
	deleteBackup: vi.fn(),
	requestRestore: vi.fn(),
	cancelRestore: vi.fn(),
	chooseLegacyBackup: vi.fn()
}));
vi.mock('#lib/api/backups.js', () => api);
const rights = vi.hoisted(() => ({ granted: ['settings_manage', 'users_manage'] as string[] }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: (p: string) => rights.granted.includes(p) }
}));

import Page from './BackupsPageHarness.test-helper.svelte';

const copy = (name: string, kind: string, at: string) => ({
	name,
	kind,
	created_at: at,
	app_version: '0.1.0',
	database_bytes: 2048,
	files: 3,
	files_bytes: 1024
});
const settings = { auto: true, keep: 7, folder: null, legacy_reviewed: true };
const overview = (over: Record<string, unknown> = {}) => ({
	supported: true,
	reason: null,
	settings,
	folder: '/data/backups',
	folder_problem: null,
	copies: [],
	job: null,
	pending: null,
	last_restore: null,
	legacy: null,
	...over
});
const toastTexts = () => toast.items.map((i) => i.message);
const validation = (field: string, code: string, message: string) =>
	new ApiError(422, 'validation', 'Проверьте введённые данные', {
		code: 'validation',
		message: 'Проверьте введённые данные',
		fields: [{ field, code, message }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

beforeEach(() => {
	vi.clearAllMocks();
	rights.granted = ['settings_manage', 'users_manage'];
	api.getBackups.mockResolvedValue(overview());
});
afterEach(() => {
	vi.useRealTimers();
	leaveDesktop();
	toast.clear();
});

describe('the copies', () => {
	it('после отказа выбор папок заказов сохраняется', async () => {
		const user = userEvent.setup();
		api.startBackup
			.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Копия уже делается', null))
			.mockResolvedValueOnce({ kind: 'manual', finished_at: '2026-11-25T10:00:00' });
		render(Page);
		const check = await screen.findByRole('checkbox', { name: /Включить папки заказов/ });
		const make = screen.getByRole('button', { name: 'Сделать копию сейчас' });
		await user.click(check);
		await user.click(make);
		expect(check).toBeChecked();
		await user.click(make);
		expect(api.startBackup.mock.calls).toEqual([[true], [true]]);
		await waitFor(() => expect(check).not.toBeChecked());
	});

	it('включает папки заказов только в одну копию по явному выбору', async () => {
		const user = userEvent.setup();
		const full = { ...copy('full', 'manual', '2026-11-25T10:00:00'), includes_workfiles: true };
		api.getBackups.mockResolvedValue(overview({ copies: [full] }));
		api.startBackup.mockResolvedValue({ kind: 'manual', finished_at: '2026-11-25T10:00:00' });
		render(Page);
		const check = await screen.findByRole('checkbox', { name: /Включить папки заказов/ });
		const make = screen.getByRole('button', { name: 'Сделать копию сейчас' });
		expect(check).not.toBeChecked();
		await user.click(check);
		await user.click(make);
		expect(api.startBackup).toHaveBeenLastCalledWith(true);
		expect(check).not.toBeChecked();
		await user.click(make);
		expect(api.startBackup).toHaveBeenLastCalledWith(false);
		expect(screen.getByRole('listitem')).toHaveTextContent('С папками заказов');
		await user.click(screen.getByRole('button', { name: /^Восстановить копию от/ }));
		expect(await screen.findByRole('alertdialog')).toHaveTextContent('Папки заказов заменятся');
	});

	it('shows the copies newest first with their kinds', async () => {
		api.getBackups.mockResolvedValue(
			overview({
				copies: [
					copy('c3', 'manual', '2026-11-25T10:00:00'),
					copy('c2', 'auto', '2026-11-24T03:00:00'),
					copy('c1', 'before_restore', '2026-11-23T09:00:00')
				]
			})
		);
		render(Page);
		const list = await screen.findByRole('list', { name: 'Копии' });
		const rows = within(list).getAllByRole('listitem');
		expect(rows).toHaveLength(3);
		expect(rows[0]).toHaveTextContent('25 ноября 2026, 10:00');
		expect(rows[0]).toHaveTextContent('Вручную');
		expect(rows[0]).toHaveTextContent('3 КБ · 3 файла');
		expect(rows[1]).toHaveTextContent('Авто');
		expect(rows[2]).toHaveTextContent('Перед восстановлением');
	});

	it('says there are none', async () => {
		render(Page);
		expect(await screen.findByText('Копий пока нет')).toBeInTheDocument();
	});

	it('polls while a copy is being made', async () => {
		vi.useFakeTimers({ shouldAdvanceTime: true });
		const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
		const running = { kind: 'manual', started_at: '2026-11-25T10:00:00', finished_at: null };
		api.startBackup.mockResolvedValue({ ...running, copy: null, error: null, note: null });
		api.getBackups
			.mockResolvedValueOnce(overview())
			.mockResolvedValueOnce(overview({ job: { ...running, copy: null, error: null, note: null } }))
			.mockResolvedValue(
				overview({
					copies: [copy('c1', 'manual', '2026-11-25T10:00:00')],
					job: {
						...running,
						finished_at: '2026-11-25T10:00:02',
						copy: 'c1',
						error: null,
						note: null
					}
				})
			);
		render(Page);
		await user.click(await screen.findByRole('button', { name: 'Сделать копию сейчас' }));
		expect(api.startBackup).toHaveBeenCalledOnce();
		const button = screen.getByText('Сделать копию сейчас').closest('button')!;
		await waitFor(() => expect(button).toHaveAttribute('aria-busy', 'true'));
		await vi.advanceTimersByTimeAsync(1000);
		await waitFor(() => expect(button).not.toHaveAttribute('aria-busy'));
		await waitFor(() => expect(toastTexts()).toContain('Копия сохранена'));
		expect(screen.getAllByRole('listitem')[0]).toHaveTextContent('Вручную');
		const calls = api.getBackups.mock.calls.length;
		await vi.advanceTimersByTimeAsync(5000);
		expect(api.getBackups.mock.calls.length).toBe(calls);
	});

	it('stops polling when the page is left', async () => {
		vi.useFakeTimers({ shouldAdvanceTime: true });
		api.getBackups.mockResolvedValue(
			overview({
				job: {
					kind: 'auto',
					started_at: '2026-11-25T10:00:00',
					finished_at: null,
					copy: null,
					error: null,
					note: null
				}
			})
		);
		const { unmount } = render(Page);
		await screen.findByText('Сделать копию сейчас');
		await vi.advanceTimersByTimeAsync(1000);
		unmount();
		const calls = api.getBackups.mock.calls.length;
		await vi.advanceTimersByTimeAsync(5000);
		expect(api.getBackups.mock.calls.length).toBe(calls);
	});

	it('shows the error and the note of a copy', async () => {
		api.getBackups.mockResolvedValue(
			overview({
				job: {
					kind: 'manual',
					started_at: '2026-11-25T10:00:00',
					finished_at: '2026-11-25T10:00:01',
					copy: null,
					error: 'Нет места на диске',
					note: 'Копия ушла в папку по умолчанию'
				}
			})
		);
		render(Page);
		expect(await screen.findByText('Нет места на диске')).toBeInTheDocument();
		expect(screen.getByText('Копия ушла в папку по умолчанию')).toBeInTheDocument();
	});

	it('waits for the local restore check before offering a restart', async () => {
		const user = userEvent.setup();
		const target = copy('s', 'before_import', '2026-11-25T10:00:00');
		const pending = { copy: target, requested_at: '2026-11-25T11:00:00', requested_by: 'Тест' };
		api.getBackups
			.mockResolvedValueOnce(overview({ copies: [target] }))
			.mockResolvedValue(overview({ pending }));
		let finish!: () => void;
		api.requestRestore.mockReturnValueOnce(
			new Promise((resolve) => {
				finish = () => resolve(pending);
			})
		);
		render(Page);
		await user.click(await screen.findByRole('button', { name: /^Восстановить копию от/ }));
		const dialog = screen.getByRole('alertdialog');
		expect(dialog).toHaveTextContent('Проверка базы и вложений может занять несколько минут');
		const confirm = within(dialog).getByRole('button', { name: 'Восстановить' });
		await user.click(confirm);
		expect(confirm).toHaveAttribute('aria-busy', 'true');
		expect(within(dialog).getByRole('button', { name: 'Отмена' })).toBeDisabled();
		finish();
		await waitFor(() => expect(dialog).not.toBeInTheDocument());
		expect(await screen.findByText(/при следующем запуске программы/)).toBeInTheDocument();
	});

	it('asks before deleting a copy', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValue(
			overview({ copies: [copy('c1', 'manual', '2026-11-25T10:00:00')] })
		);
		api.deleteBackup.mockResolvedValue(undefined);
		render(Page);
		await user.click(await screen.findByRole('button', { name: /^Удалить копию от/ }));
		const dialog = await screen.findByRole('alertdialog');
		expect(dialog).toHaveTextContent('Копия от 25 ноября 2026, 10:00 удалится без возврата.');
		await user.click(within(dialog).getByRole('button', { name: 'Удалить' }));
		await waitFor(() => expect(api.deleteBackup).toHaveBeenCalledWith('c1'));
	});

	it('opens the dialog of the same copy again after «Отмена»', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValue(
			overview({ copies: [copy('c1', 'manual', '2026-11-25T10:00:00')] })
		);
		render(Page);
		for (const button of [/^Удалить копию от/, /^Восстановить копию от/]) {
			for (let i = 0; i < 2; i++) {
				await user.click(await screen.findByRole('button', { name: button }));
				const dialog = await screen.findByRole('alertdialog');
				await user.click(within(dialog).getByRole('button', { name: 'Отмена' }));
				await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
			}
		}
	});

	it('leaves «Восстановить…» and «Удалить» to «Настройки» with «Пользователи»', async () => {
		rights.granted = ['settings_manage'];
		api.getBackups.mockResolvedValue(
			overview({ copies: [copy('c1', 'manual', '2026-11-25T10:00:00')] })
		);
		render(Page);
		await screen.findByText('Вручную');
		expect(screen.queryByRole('button', { name: /^Восстановить копию от/ })).toBeNull();
		expect(screen.queryByRole('button', { name: /^Удалить копию от/ })).toBeNull();
	});
});

describe('the restore', () => {
	const pending = {
		copy: copy('c1', 'manual', '2026-11-25T10:00:00'),
		requested_at: '2026-11-25T11:00:00',
		requested_by: 'Админ'
	};

	it('asks before restoring and offers a restart in the program', async () => {
		const user = userEvent.setup();
		const desktop = fakeDesktop();
		const calls: string[] = [];
		mockIPC((cmd) => {
			calls.push(cmd);
			return null;
		});
		void desktop;
		api.getBackups.mockResolvedValue(
			overview({ copies: [copy('c1', 'manual', '2026-11-25T10:00:00')] })
		);
		api.getBackups
			.mockResolvedValueOnce(overview({ copies: [copy('c1', 'manual', '2026-11-25T10:00:00')] }))
			.mockResolvedValue(overview({ pending }));
		api.requestRestore.mockResolvedValue(pending);
		render(Page);
		await user.click(await screen.findByRole('button', { name: /^Восстановить копию от/ }));
		const dialog = await screen.findByRole('alertdialog');
		expect(dialog).toHaveTextContent('Восстановить данные из копии?');
		expect(dialog).toHaveTextContent('25 ноября 2026, 10:00');
		expect(dialog).toHaveTextContent('Папки заказов останутся на месте');
		await user.click(within(dialog).getByRole('button', { name: 'Восстановить' }));
		await waitFor(() => expect(api.requestRestore).toHaveBeenCalledWith('c1'));
		expect(await screen.findByText(/при следующем запуске программы/)).toBeInTheDocument();
		await user.click(screen.getByRole('button', { name: 'Перезапустить сейчас' }));
		await waitFor(() => expect(calls).toContain('restart_app'));
	});

	it('in a browser there is no restart, only the words about mw-server', async () => {
		api.getBackups.mockResolvedValue(overview({ pending }));
		render(Page);
		expect(await screen.findByText(/при следующем запуске программы/)).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Перезапустить сейчас' })).toBeNull();
		expect(
			screen.getByText('Перезапустите сервер mw-server, чтобы восстановить данные.')
		).toBeInTheDocument();
	});

	it('cancels a pending restore', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValueOnce(overview({ pending })).mockResolvedValue(overview());
		api.cancelRestore.mockResolvedValue(undefined);
		render(Page);
		await user.click(await screen.findByRole('button', { name: 'Отменить восстановление' }));
		await waitFor(() => expect(api.cancelRestore).toHaveBeenCalledOnce());
		await waitFor(() => expect(screen.queryByText(/при следующем запуске программы/)).toBeNull());
	});

	it('without «Пользователи» there is no cancel', async () => {
		rights.granted = ['settings_manage'];
		api.getBackups.mockResolvedValue(overview({ pending }));
		render(Page);
		await screen.findByText(/при следующем запуске программы/);
		expect(screen.queryByRole('button', { name: 'Отменить восстановление' })).toBeNull();
	});

	it('reports the last restore and hides the report', async () => {
		const user = userEvent.setup();
		const done = {
			ok: true,
			copy: copy('c1', 'manual', '2026-11-25T10:00:00'),
			requested_at: '2026-11-25T11:00:00',
			requested_by: 'Админ',
			safety: 's',
			error: null
		};
		api.getBackups
			.mockResolvedValueOnce(overview({ last_restore: done }))
			.mockResolvedValue(overview());
		api.cancelRestore.mockResolvedValue(undefined);
		render(Page);
		expect(
			await screen.findByText(
				'Данные восстановлены из копии от 25 ноября 2026, 10:00. Прежние данные сохранены в копии «Перед восстановлением».'
			)
		).toBeInTheDocument();
		await user.click(screen.getByRole('button', { name: 'Скрыть' }));
		await waitFor(() => expect(api.cancelRestore).toHaveBeenCalledOnce());
		await waitFor(() => expect(screen.queryByText(/Данные восстановлены/)).toBeNull());
	});

	it('reports a failed restore', async () => {
		api.getBackups.mockResolvedValue(
			overview({
				last_restore: {
					ok: false,
					copy: copy('c1', 'manual', '2026-11-25T10:00:00'),
					requested_at: '2026-11-25T11:00:00',
					requested_by: 'Админ',
					safety: null,
					error: 'копия повреждена'
				}
			})
		);
		render(Page);
		expect(
			await screen.findByText(
				'Восстановить не удалось: копия повреждена. Программа работает с прежними данными.'
			)
		).toBeInTheDocument();
	});
});

describe('the settings of MyWork 2', () => {
	const legacy = { auto: false, folders: ['D:\\Backup'] };

	it('offers them, and «Не нужно» answers no', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValueOnce(overview({ legacy })).mockResolvedValue(overview());
		api.chooseLegacyBackup.mockResolvedValue(settings);
		render(Page);
		expect(
			await screen.findByText(
				'В MyWork 2 ежедневная копия была выключена, папка копий — D:\\Backup.'
			)
		).toBeInTheDocument();
		await user.click(screen.getByRole('button', { name: 'Не нужно' }));
		await waitFor(() => expect(api.chooseLegacyBackup).toHaveBeenCalledWith(false));
		await waitFor(() => expect(screen.queryByText(/В MyWork 2 ежедневная/)).toBeNull());
	});

	it('says so when the folder of MyWork 2 is not here', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValueOnce(overview({ legacy })).mockResolvedValue(overview());
		api.chooseLegacyBackup.mockResolvedValue(settings);
		render(Page);
		await user.click(await screen.findByRole('button', { name: 'Взять настройки MyWork 2' }));
		await waitFor(() => expect(api.chooseLegacyBackup).toHaveBeenCalledWith(true));
		await waitFor(() =>
			expect(toastTexts()).toContain(
				'Папки D:\\Backup на этом компьютере нет — копии остаются в папке по умолчанию'
			)
		);
	});
});

describe('what replaces the screen', () => {
	it('shows the reason of an unsupported base', async () => {
		api.getBackups.mockResolvedValue(
			overview({ supported: false, reason: 'Копии для PostgreSQL пока не сделаны' })
		);
		render(Page);
		expect(await screen.findByText('Копии для PostgreSQL пока не сделаны')).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Сделать копию сейчас' })).toBeNull();
		expect(screen.queryByRole('switch')).toBeNull();
	});

	it('shows the text of a refusal of the server', async () => {
		api.getBackups.mockRejectedValue(
			new ApiError(
				403,
				'forbidden',
				'Резервные копии настраиваются на компьютере, где работает сервер',
				null
			)
		);
		render(Page);
		expect(
			await screen.findByText('Резервные копии настраиваются на компьютере, где работает сервер')
		).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Сделать копию сейчас' })).toBeNull();
	});

	it('asks for the right «Настройки» without asking the server', async () => {
		rights.granted = [];
		render(Page);
		expect(
			await screen.findByText('Резервные копии доступны с правом «Настройки»')
		).toBeInTheDocument();
		expect(api.getBackups).not.toHaveBeenCalled();
	});
});

describe('the settings of the copies', () => {
	it('без управления пользователями показывает срок хранения без возможности изменить', async () => {
		rights.granted = ['settings_manage'];
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Хранить автокопий' });
		expect(field).toBeDisabled();
		expect(field).toHaveValue('7');
		expect(screen.getByRole('switch', { name: 'Делать копию каждый день' })).toBeEnabled();
	});

	it('saves the switch', async () => {
		const user = userEvent.setup();
		api.updateBackupSettings.mockResolvedValue({ ...settings, auto: false });
		render(Page);
		await user.click(await screen.findByRole('switch', { name: 'Делать копию каждый день' }));
		await waitFor(() => expect(api.updateBackupSettings).toHaveBeenCalledWith({ auto: false }));
	});

	it('keeps the error of the server under its field', async () => {
		vi.useFakeTimers({ shouldAdvanceTime: true });
		const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
		api.updateBackupSettings.mockRejectedValue(validation('keep', 'out_of_range', 'Слишком много'));
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Хранить автокопий' });
		await user.clear(field);
		await user.type(field, '50');
		expect(screen.queryByText('От 1 до 100')).toBeNull();
		await vi.advanceTimersByTimeAsync(700);
		await waitFor(() => expect(api.updateBackupSettings).toHaveBeenCalledWith({ keep: 50 }));
		expect(await screen.findByText('От 1 до 100')).toBeInTheDocument();
	});

	it('refuses a number out of range without asking the server', async () => {
		const user = userEvent.setup();
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Хранить автокопий' });
		await user.clear(field);
		await user.type(field, '500');
		expect(await screen.findByText('От 1 до 100')).toBeInTheDocument();
		expect(api.updateBackupSettings).not.toHaveBeenCalled();
	});

	async function pendingFolder() {
		const first = Promise.withResolvers<typeof settings>();
		api.getBackups.mockResolvedValue(
			overview({ settings: { ...settings, folder: '/mine' }, folder: '/mine' })
		);
		api.updateBackupSettings.mockReturnValueOnce(first.promise).mockResolvedValue(settings);
		const page = render(Page);
		const field = await screen.findByRole('textbox', { name: 'Папка копий' });
		await fireEvent.input(field, { target: { value: '/missing' } });
		await fireEvent.blur(field);
		expect(api.updateBackupSettings).toHaveBeenCalledWith({ folder: '/missing' });
		return {
			page,
			resolve: () => first.resolve(settings),
			reject: () => first.reject(validation('folder', 'folder_missing', 'Папки нет'))
		};
	}

	it('«По умолчанию» во время проверки неверной папки отправляет новый путь', async () => {
		const { reject } = await pendingFolder();
		await userEvent.click(screen.getByRole('button', { name: 'По умолчанию' }));
		reject();
		await waitFor(() =>
			expect(api.updateBackupSettings).toHaveBeenLastCalledWith({ folder: null })
		);
	});

	it('правка, ждавшая прошлого сохранения, уходит после закрытия экрана', async () => {
		const { page, resolve } = await pendingFolder();
		await fireEvent.input(screen.getByRole('textbox', { name: 'Хранить автокопий' }), {
			target: { value: '20' }
		});
		page.unmount();
		resolve();
		await waitFor(() => expect(api.updateBackupSettings).toHaveBeenLastCalledWith({ keep: 20 }));
		expect(api.updateBackupSettings).toHaveBeenCalledTimes(2);
		expect(api.getBackups).toHaveBeenCalledOnce();
	});

	it('после ухода сохраняет число копий и сообщает об отказе папки', async () => {
		const { page, reject } = await pendingFolder();
		await fireEvent.input(screen.getByRole('textbox', { name: 'Хранить автокопий' }), {
			target: { value: '12' }
		});
		page.unmount();
		reject();
		await waitFor(() => expect(toastTexts()).toContain('Настройки не сохранены: Папки нет'));
		expect(api.updateBackupSettings).toHaveBeenLastCalledWith({ keep: 12 });
	});

	it('shows the text of the server under the folder', async () => {
		const user = userEvent.setup();
		api.updateBackupSettings.mockRejectedValue(
			validation('folder', 'folder_missing', 'Папки нет на этом компьютере')
		);
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Папка копий' });
		await user.clear(field);
		await user.type(field, '/nowhere{Enter}');
		expect(await screen.findByText('Папки нет на этом компьютере')).toBeInTheDocument();
	});

	it('saves the folder on Enter, not while it is typed', async () => {
		vi.useFakeTimers({ shouldAdvanceTime: true });
		const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
		api.updateBackupSettings.mockResolvedValue({ ...settings, folder: 'D:\\Backup' });
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Папка копий' });
		await user.clear(field);
		await user.type(field, 'D:\\');
		await vi.advanceTimersByTimeAsync(2000);
		await user.type(field, 'Backup');
		await vi.advanceTimersByTimeAsync(2000);
		expect(api.updateBackupSettings).not.toHaveBeenCalled();
		await user.keyboard('{Enter}');
		await waitFor(() =>
			expect(api.updateBackupSettings).toHaveBeenCalledWith({ folder: 'D:\\Backup' })
		);
		expect(api.updateBackupSettings).toHaveBeenCalledOnce();
	});

	it('saves the folder when the field is left', async () => {
		const user = userEvent.setup();
		api.updateBackupSettings.mockResolvedValue({ ...settings, folder: '/mine' });
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Папка копий' });
		await user.clear(field);
		await user.type(field, ' /mine ');
		expect(api.updateBackupSettings).not.toHaveBeenCalled();
		await user.tab();
		await waitFor(() => expect(api.updateBackupSettings).toHaveBeenCalledWith({ folder: '/mine' }));
	});

	it('leaving the folder as it was saves nothing', async () => {
		const user = userEvent.setup();
		render(Page);
		const field = await screen.findByRole('textbox', { name: 'Папка копий' });
		await user.clear(field);
		await user.tab();
		await user.click(field);
		await user.tab();
		expect(api.updateBackupSettings).not.toHaveBeenCalled();
	});

	for (const inProgram of [false, true])
		it(`explains the manual restore ${inProgram ? 'in the program' : 'in a browser'}`, async () => {
			const user = userEvent.setup();
			if (inProgram) fakeDesktop();
			render(Page);
			await user.click(await screen.findByRole('button', { name: 'Что такое «Папка копий»' }));
			const dialog = await screen.findByRole('dialog', { name: 'Папка копий' });
			expect(dialog).toHaveTextContent('mw-server restore');
			expect(dialog).toHaveTextContent('attachments/workfiles');
		});

	it('returns the folder to the default', async () => {
		const user = userEvent.setup();
		api.getBackups.mockResolvedValue(
			overview({ settings: { ...settings, folder: '/mine' }, folder: '/mine' })
		);
		api.updateBackupSettings.mockResolvedValue(settings);
		render(Page);
		await user.click(await screen.findByRole('button', { name: 'По умолчанию' }));
		await waitFor(() => expect(api.updateBackupSettings).toHaveBeenCalledWith({ folder: null }));
	});

	it('warns that the chosen folder is not used', async () => {
		api.getBackups.mockResolvedValue(overview({ folder_problem: 'Папка только для чтения' }));
		render(Page);
		expect(await screen.findByText('Папка только для чтения')).toBeInTheDocument();
	});
});

describe('automatic backup status and retry', () => {
	it('показывает, что в копии не хватает файлов', async () => {
		api.getBackups.mockResolvedValue(
			overview({
				auto_missing_files: 3,
				copies: [
					{ ...copy('a', 'auto', '2026-11-24T03:00:00'), missing_files: 3 },
					{ ...copy('b', 'manual', '2026-11-24T02:00:00'), missing_files: 0 },
					copy('c', 'auto', '2026-11-23T03:00:00')
				]
			})
		);
		render(Page);
		expect(
			await screen.findByText(
				'В копии не хватает файлов вложений: 3. В папке данных их нет или они изменились'
			)
		).toBeInTheDocument();
		expect(screen.getByText('Не хватает файлов: 3')).toBeInTheDocument();
		expect(screen.queryByText('Не хватает файлов: 0')).not.toBeInTheDocument();
	});

	it('shows the last automatic success and failure independently of a manual copy', async () => {
		api.getBackups.mockResolvedValue(
			overview({
				last_auto_at: '2026-11-24T03:00:00',
				auto_error: 'Недостаточно места в папке копий',
				copies: [
					copy('c2', 'manual', '2026-11-25T10:00:00'),
					copy('c1', 'before_import', '2026-11-24T09:00:00')
				]
			})
		);
		render(Page);
		expect(
			await screen.findByText(/Последняя удачная автокопия.*24 ноября 2026, 03:00/)
		).toBeInTheDocument();
		expect(screen.getByText('Недостаточно места в папке копий')).toBeInTheDocument();
		expect(screen.getByText('Перед импортом')).toBeInTheDocument();
	});

	it('retries both a failed request and an unreadable copy folder', async () => {
		const user = userEvent.setup();
		api.getBackups
			.mockRejectedValueOnce(new ApiError(0, 'network', 'Сервер недоступен', null))
			.mockResolvedValueOnce(overview({ list_error: 'Папка недоступна' }))
			.mockResolvedValue(overview({ copies: [copy('a', 'auto', '2026-11-24T03:00:00')] }));
		render(Page);
		expect(await screen.findByText('Сервер недоступен')).toBeInTheDocument();
		await user.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(await screen.findByText('Папка недоступна')).toBeInTheDocument();
		expect(screen.queryByText('Копий пока нет')).not.toBeInTheDocument();
		await user.click(screen.getByRole('button', { name: 'Повторить' }));
		expect(await screen.findByText('Авто')).toBeInTheDocument();
		expect(screen.queryByText('Папка недоступна')).not.toBeInTheDocument();
	});
});
