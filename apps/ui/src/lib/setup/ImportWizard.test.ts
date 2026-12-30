import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { FolderCheck } from '$api/FolderCheck';
import { ApiError } from '#lib/api/client.js';

// The first run on a base that already has users (an administrator made by `mw-server create-admin`): the
// server answers the check with `replace_required` (SQLite), and the wizard offers the replacement with the
// same confirmation as «Настройки», naming the folder of the copy.
const api = vi.hoisted(() => ({
	checkLegacyFolder: vi.fn(),
	startLegacyImport: vi.fn(),
	currentLegacyImport: vi.fn()
}));
vi.mock('#lib/api/import.js', () => api);
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (p: string) => `/${p}` }));

import ImportWizard from './ImportWizardHarness.test-helper.svelte';

const PATH = '/Users/u/MyWork2';
const found = (over: Partial<FolderCheck> = {}): FolderCheck => ({
	ok: true,
	problem: null,
	schema_version: 'колонок в заказах — 32',
	orders: 11,
	prepayments: 50000,
	currency_symbol: 'руб.',
	clients: 9,
	files: 6,
	files_bytes: 45,
	replace_required: false,
	backups_dir: null,
	...over
});
const notEmpty = (replace_required: boolean): FolderCheck =>
	found({
		ok: false,
		problem: 'В базе MyWork 3 уже есть данные (пользователи: 1). Перенести можно только с заменой',
		schema_version: null,
		orders: 0,
		prepayments: 0,
		clients: 0,
		files: 0,
		files_bytes: 0,
		replace_required
	});

beforeEach(() => {
	for (const f of Object.values(api)) f.mockReset();
	api.currentLegacyImport.mockResolvedValue(null);
	api.startLegacyImport.mockReturnValue(new Promise(() => {}));
});

async function check() {
	await userEvent.type(screen.getByRole('textbox', { name: /Путь к папке MyWork 2/ }), PATH);
	await userEvent.click(screen.getByRole('button', { name: 'Проверить' }));
}

describe('ImportWizard on a base that already has users', () => {
	it.each([
		['Начать кассу без предоплат', false],
		['Учесть предоплаты в кассе', true]
	] as const)('новый сервер требует выбора «%s» для проверенной папки', async (label, include) => {
		api.checkLegacyFolder.mockResolvedValue(found());
		render(ImportWizard, { legacyCashReviewSupported: true });
		await check();
		const start = () => screen.getByRole('button', { name: 'Перенести' });
		const option = () => screen.getByRole('radio', { name: label });
		expect(screen.getByRole('radiogroup')).toHaveAccessibleName(
			/Предоплаты из MyWork 2.*500\sруб\./
		);
		expect(start()).toBeDisabled();
		await userEvent.click(option());
		expect(start()).toBeEnabled();
		await userEvent.type(screen.getByRole('textbox', { name: /Путь к папке MyWork 2/ }), '-новая');
		await userEvent.click(screen.getByRole('button', { name: 'Проверить' }));
		expect(option()).not.toBeChecked();
		expect(start()).toBeDisabled();
		await userEvent.click(option());
		await userEvent.click(start());
		expect(api.startLegacyImport).toHaveBeenCalledWith({
			path: `${PATH}-новая`,
			replace: false,
			include_prepayments_in_cash: include
		});
	});

	it('не требует сверки, если по заказам нет предоплат', async () => {
		api.checkLegacyFolder.mockResolvedValue(found({ prepayments: 0 }));
		render(ImportWizard, { legacyCashReviewSupported: true });
		await check();
		expect(screen.queryByRole('radiogroup')).toBeNull();
		await userEvent.click(screen.getByRole('button', { name: 'Перенести' }));
		expect(api.startLegacyImport).toHaveBeenCalledWith({ path: PATH, replace: false });
	});

	it('после обрыва до записи в базу не открывает чужой отчёт', async () => {
		render(ImportWizard, {
			resume: { stage: 'copying', percent: 31, import_id: null, error: null }
		});
		expect(await screen.findByText(/Сервер перезапустился/, {}, { timeout: 3000 })).toBeVisible();
		expect(screen.queryByRole('link', { name: 'Открыть отчёт' })).toBeNull();
	});

	it('offers the replacement, checks again with it and asks for the confirmation of «Настройки»', async () => {
		api.checkLegacyFolder
			.mockResolvedValueOnce(notEmpty(true))
			.mockResolvedValueOnce(found({ backups_dir: '/data/MyWork3/backups' }));
		render(ImportWizard, {});
		await check();
		expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({ path: PATH, replace: false });
		expect(await screen.findByText(/уже есть данные \(пользователи: 1\)/)).toBeInTheDocument();
		// Not «Перенести нельзя» next to «Перенести с заменой»: the base has data, that is all.
		expect(screen.getByText('В базе уже есть данные')).toBeInTheDocument();
		expect(screen.queryByText('Перенести нельзя')).not.toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Перенести' })).not.toBeInTheDocument();

		await userEvent.click(screen.getByRole('button', { name: 'Перенести с заменой' }));
		expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({ path: PATH, replace: true });
		await userEvent.click(await screen.findByRole('button', { name: 'Перенести' }));
		const dialog = await screen.findByRole('alertdialog');
		expect(within(dialog).getByText('Заменить данные?')).toBeInTheDocument();
		const text = within(dialog).getByText(/Пользователи и пароли станут такими, как в MyWork 2/);
		expect(text).toHaveTextContent('/data/MyWork3/backups');
		expect(api.startLegacyImport).not.toHaveBeenCalled();
		await userEvent.click(within(dialog).getByRole('button', { name: 'Заменить' }));
		expect(api.startLegacyImport).toHaveBeenCalledWith({ path: PATH, replace: true });
	});

	it('«Перенести с заменой» has a hint: what is replaced and where the copy goes', async () => {
		api.checkLegacyFolder.mockResolvedValueOnce(notEmpty(true));
		render(ImportWizard, {});
		await check();
		await userEvent.click(
			await screen.findByRole('button', { name: 'Что такое «Перенос с заменой»' })
		);
		const hint = await screen.findByRole('dialog', { name: 'Перенос с заменой' });
		expect(hint).toHaveTextContent('пользователи и пароли');
		expect(hint).toHaveTextContent('backups');
	});

	it.each([false, true])(
		'ответ о прежней папке не показывается после смены пути, замена %s',
		async (replace) => {
			const late = Promise.withResolvers<FolderCheck>();
			if (replace) api.checkLegacyFolder.mockResolvedValueOnce(notEmpty(true));
			api.checkLegacyFolder.mockReturnValueOnce(late.promise).mockResolvedValueOnce(found());
			render(ImportWizard, {});
			await check();
			if (replace)
				await userEvent.click(await screen.findByRole('button', { name: 'Перенести с заменой' }));
			expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({ path: PATH, replace });
			await userEvent.type(
				screen.getByRole('textbox', { name: /Путь к папке MyWork 2/ }),
				'-новая'
			);
			late.resolve(found());
			await late.promise;
			await tick();
			expect(screen.queryByRole('button', { name: 'Перенести' })).toBeNull();
			await userEvent.click(screen.getByRole('button', { name: 'Проверить' }));
			expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({
				path: `${PATH}-новая`,
				replace: false
			});
			await userEvent.click(await screen.findByRole('button', { name: 'Перенести' }));
			expect(api.startLegacyImport).toHaveBeenCalledWith({ path: `${PATH}-новая`, replace: false });
		}
	);

	it('ошибка предыдущей проверки не прерывает новую', async () => {
		const old = Promise.withResolvers<FolderCheck>();
		const fresh = Promise.withResolvers<FolderCheck>();
		api.checkLegacyFolder.mockReturnValueOnce(old.promise).mockReturnValueOnce(fresh.promise);
		render(ImportWizard, {});
		await check();
		await userEvent.type(screen.getByRole('textbox', { name: /Путь к папке MyWork 2/ }), '-копия');
		await userEvent.click(screen.getByRole('button', { name: 'Проверить' }));
		expect(api.checkLegacyFolder).toHaveBeenCalledTimes(2);
		old.reject(new ApiError(400, 'bad_request', 'Ошибка старой проверки', null));
		await tick();
		expect(screen.queryByText('Ошибка старой проверки')).toBeNull();
		const checkAgain = screen.getByRole('button', { name: /^Проверить/ });
		expect(checkAgain).toHaveAttribute('aria-busy', 'true');
		await userEvent.click(checkAgain);
		expect(api.checkLegacyFolder).toHaveBeenCalledTimes(2);
		fresh.resolve(found());
		expect(await screen.findByRole('button', { name: 'Перенести' })).toBeInTheDocument();
	});

	it('a new path forgets the replacement chosen for the old one', async () => {
		api.checkLegacyFolder
			.mockResolvedValueOnce(notEmpty(true))
			.mockResolvedValueOnce(found())
			.mockResolvedValueOnce(notEmpty(true));
		render(ImportWizard, {});
		await check();
		await userEvent.click(await screen.findByRole('button', { name: 'Перенести с заменой' }));
		expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({ path: PATH, replace: true });
		await screen.findByRole('button', { name: 'Перенести' });
		await userEvent.type(screen.getByRole('textbox', { name: /Путь к папке MyWork 2/ }), '-копия');
		await userEvent.click(screen.getByRole('button', { name: 'Проверить' }));
		expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({
			path: `${PATH}-копия`,
			replace: false
		});
		expect(await screen.findByRole('button', { name: 'Перенести с заменой' })).toBeInTheDocument();
	});

	it('does not offer it where the server cannot replace (PostgreSQL)', async () => {
		api.checkLegacyFolder.mockResolvedValueOnce(notEmpty(false));
		render(ImportWizard, {});
		await check();
		expect(await screen.findByText(/уже есть данные/)).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Перенести с заменой' })).not.toBeInTheDocument();
	});

	it('an empty base is transferred without a confirmation', async () => {
		api.checkLegacyFolder.mockResolvedValueOnce(found());
		render(ImportWizard, {});
		await check();
		expect(screen.queryByRole('radiogroup')).toBeNull();
		await userEvent.click(await screen.findByRole('button', { name: 'Перенести' }));
		expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
		expect(api.startLegacyImport).toHaveBeenCalledWith({ path: PATH, replace: false });
	});

	it('without the folder of the copy the confirmation says where it goes', async () => {
		api.checkLegacyFolder.mockResolvedValueOnce(found());
		render(ImportWizard, { replace: true });
		await check();
		expect(api.checkLegacyFolder).toHaveBeenLastCalledWith({ path: PATH, replace: true });
		await userEvent.click(await screen.findByRole('button', { name: 'Перенести' }));
		const dialog = await screen.findByRole('alertdialog');
		expect(
			within(dialog).getByText(/папке backups внутри папки данных программы/)
		).toBeInTheDocument();
	});

	it('a check the connection cut (a slow folder) gets advice instead of «Нет связи»', async () => {
		api.checkLegacyFolder.mockRejectedValueOnce(
			new ApiError(0, 'network', 'Нет связи с сервером', null)
		);
		render(ImportWizard, {});
		await check();
		expect(
			await screen.findByText(
				'Проверка не успела закончиться. Скопируйте папку MyWork 2 на этот компьютер и проверьте снова.'
			)
		).toBeInTheDocument();
		expect(screen.queryByText('Нет связи с сервером')).not.toBeInTheDocument();
	});

	it('the server time limit counts as a cut check, other 503 keep the words of the server', async () => {
		api.checkLegacyFolder.mockRejectedValueOnce(
			new ApiError(503, 'timeout', 'Срок ожидания истёк', null)
		);
		render(ImportWizard, {});
		await check();
		expect(await screen.findByText(/Проверка не успела закончиться/)).toBeInTheDocument();
	});

	it('503 «папка данных не задана» is shown as the server says it', async () => {
		api.checkLegacyFolder.mockRejectedValueOnce(
			new ApiError(503, 'unavailable', 'Папка данных сервера не задана', null)
		);
		render(ImportWizard, {});
		await check();
		expect(await screen.findByText('Папка данных сервера не задана')).toBeInTheDocument();
		expect(screen.queryByText(/Проверка не успела закончиться/)).not.toBeInTheDocument();
	});

	it('other errors of the check keep the words of the server', async () => {
		api.checkLegacyFolder.mockRejectedValueOnce(
			new ApiError(403, 'forbidden', 'Импорт по пути доступен только на этом компьютере', null)
		);
		render(ImportWizard, {});
		await check();
		expect(
			await screen.findByText('Импорт по пути доступен только на этом компьютере')
		).toBeInTheDocument();
	});
});
