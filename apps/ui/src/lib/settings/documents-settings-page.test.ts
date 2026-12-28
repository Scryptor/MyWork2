import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { SvelteMap } from 'svelte/reactivity';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { ApiError } from '#lib/api/client.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import Page from './DocumentsSettingsHarness.test-helper.svelte';

const permissions = new SvelteMap<string, boolean>();
const servers = new SvelteMap<string, object>();
const refreshMe = vi.hoisted(() => vi.fn<() => Promise<void>>());
const can = vi.hoisted(() => vi.fn(() => true));
const getDocumentTermsOrNull = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/document-templates.js', () => ({ getDocumentTermsOrNull }));
const updateSettings = vi.hoisted(() => vi.fn());
const openPreview = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/catalogs.js', () => ({ updateSettings }));
const getLogoInfo = vi.hoisted(() => vi.fn());
const removeLogo = vi.hoisted(() => vi.fn());
const uploadLogo = vi.hoisted(() => vi.fn());
vi.mock('#lib/api/logo.js', () => ({
	getLogoInfo,
	removeLogo,
	uploadLogo,
	logoUrl: async () => 'blob:logo',
	releaseLogoUrl: vi.fn()
}));
vi.mock('#lib/print/print.svelte.js', () => ({
	documentName: (kind: string) => kind,
	openPreview
}));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: {
		can,
		refreshMe,
		get server() {
			return servers.get('current');
		},
		settings: {
			firm_links: [],
			firm_phone: '',
			status_url: '',
			intake_terms: 'Мои условия',
			intake_terms_formatted: false,
			issue_terms: 'Моя выдача',
			issue_terms_formatted: true
		},
		refreshCatalogs: async () => {}
	}
}));

const info = {
	file_version: 7,
	standard: { text: '1. Доставка\n2. Диагностика', formatted: true },
	intake_kinds: ['blank_intake_act', 'issue_act'],
	issue_kinds: [],
	has_custom_code: true
};
beforeEach(() => {
	refreshMe.mockReset().mockResolvedValue(undefined);
	updateSettings.mockReset().mockResolvedValue({});
	getLogoInfo.mockResolvedValue(null);
	permissions.set('edit', true);
	servers.set('current', {});
	can.mockImplementation(() => permissions.get('edit') ?? false);
	getDocumentTermsOrNull.mockResolvedValue(info);
});

const toggle = (name: string) => screen.getByRole('button', { name });
const text = (name: string) => screen.getByRole('textbox', { name });

afterEach(() => {
	vi.clearAllMocks();
	toast.clear();
});

it.each([true, false])(
	'открывает образец и предупреждает только при отказе сохранения, успех — %s',
	async (ok) => {
		if (!ok) updateSettings.mockRejectedValueOnce(new ApiError(0, 'network', 'Нет связи', null));
		render(Page);
		await fireEvent.click(toggle('Фирма и реквизиты'));
		await fireEvent.input(screen.getByRole('textbox', { name: 'Телефон сервиса' }), {
			target: { value: '123' }
		});
		await fireEvent.click(screen.getByRole('button', { name: 'Образец: intake_act' }));
		await waitFor(() => expect(openPreview).toHaveBeenCalledWith('intake_act', {}));
		expect(updateSettings).toHaveBeenCalledExactlyOnceWith({ firm_phone: '123' });
		expect(toast.items.map((t) => t.message)).toEqual(
			ok ? [] : ['В образце — сохранённые настройки. Не сохранено — Телефон сервиса (Нет связи)']
		);
		if (!ok) {
			await fireEvent.click(
				within(screen.getByRole('status')).getByRole('button', { name: 'Повторить' })
			);
			await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('Сохранено'));
			expect(updateSettings).toHaveBeenCalledTimes(2);
			expect(openPreview).toHaveBeenCalledOnce();
		}
	}
);

it('образец ждёт сохранения только что введённого договора', async () => {
	const saved = Promise.withResolvers<{ intake_terms: string; intake_terms_formatted: boolean }>();
	updateSettings.mockReturnValueOnce(saved.promise);
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	const terms = 'Новый текст условий';
	await fireEvent.input(text('Условия приёма'), { target: { value: terms } });
	await fireEvent.click(toggle('Образец: intake_act'));
	await waitFor(() =>
		expect(updateSettings).toHaveBeenCalledWith({
			intake_terms: terms,
			intake_terms_guard: { expected: { text: 'Мои условия', formatted: false }, formatted: false }
		})
	);
	expect.soft(openPreview).not.toHaveBeenCalled();
	saved.resolve({ intake_terms: terms, intake_terms_formatted: false });
	await waitFor(() => expect(openPreview).toHaveBeenCalledExactlyOnceWith('intake_act', {}));
	expect(updateSettings).toHaveBeenCalledOnce();
	expect(toast.items.map((t) => t.message)).toEqual([]);
});

it('acts_first_on_document_settings', async () => {
	render(Page);
	const acts = screen.getByRole('list', { name: 'Акты' });
	const rows = within(acts).getAllByRole('listitem');
	expect(rows).toHaveLength(5);
	expect(within(acts).getAllByRole('button', { name: /^Образец: / })).toHaveLength(5);
	expect(await within(acts).findAllByRole('link', { name: /^Изменить шаблон: / })).toHaveLength(5);
	const labels = screen.getByRole('list', { name: 'Наклейки и калибровка' });
	expect(within(labels).getAllByRole('listitem')).toHaveLength(3);
	expect(within(labels).getAllByRole('link')).toHaveLength(2);
	expect(acts.compareDocumentPosition(labels) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	const intake = toggle('Условия приёма');
	expect(labels.compareDocumentPosition(intake) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
	expect(intake).toHaveAttribute('aria-expanded', 'false');
	expect(screen.queryByRole('textbox')).toBeNull();
	await fireEvent.click(intake);
	expect(text('Условия приёма')).toHaveValue('Мои условия');
	expect(screen.getByText(/Текст подставляется в .*blank_intake_act.*issue_act/)).toBeVisible();
	expect(
		within(screen.getByRole('region', { name: 'Условия приёма' })).getByText(/свой код Typst/i)
	).toBeVisible();
	await fireEvent.click(toggle('Вернуть типовой текст'));
	const dialog = within(screen.getByRole('alertdialog'));
	expect(dialog.getByText(/тариф/i)).toBeVisible();
	expect(dialog.getByRole('textbox')).toHaveValue(info.standard.text);
	expect(dialog.getByRole('textbox')).toHaveAttribute('readonly');
	await fireEvent.click(dialog.getByRole('button', { name: 'Отмена' }));
	expect(text('Условия приёма')).toHaveValue('Мои условия');
	expect(updateSettings).not.toHaveBeenCalled();
});

it('без права изменения оставляет образцы и чтение договора с клавиатуры', async () => {
	permissions.set('edit', false);
	render(Page);
	expect(screen.getAllByRole('button', { name: /^Образец: / })).toHaveLength(8);
	expect(screen.queryAllByRole('link', { name: /^Изменить шаблон: / })).toHaveLength(0);
	await fireEvent.click(toggle('Условия выдачи'));
	expect(text('Условия выдачи')).toHaveAttribute('readonly');
	expect(text('Условия выдачи')).toBeEnabled();
	expect(text('Условия выдачи')).toHaveValue('Моя выдача');
	expect(screen.queryByRole('button', { name: 'Вернуть типовой текст' })).toBeNull();
	expect(getDocumentTermsOrNull).not.toHaveBeenCalled();
	expect(updateSettings).not.toHaveBeenCalled();
});

it('на старом сервере остаются образцы и блоки, договор доступен только для чтения', async () => {
	getDocumentTermsOrNull.mockResolvedValue(null);
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	expect(text('Условия приёма')).toHaveAttribute('readonly');
	expect(screen.getByText(/обновите сервер/i)).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Вернуть типовой текст' })).toBeNull();
	expect(screen.getByRole('link', { name: 'Изменить шаблон: intake_act' })).toBeVisible();
	expect(toggle('Образец: intake_act')).toBeEnabled();
});

it.each([403, 0])('ошибка чтения условий %s не включает режим старого сервера', async (status) => {
	getDocumentTermsOrNull.mockRejectedValueOnce(
		new ApiError(status, status ? 'forbidden' : 'network', 'Справка недоступна', null)
	);
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	expect(screen.getByRole('alert')).toHaveTextContent('Справка недоступна');
	expect(screen.queryByText(/обновите сервер/i)).toBeNull();
	expect(text('Условия приёма')).toHaveAttribute('readonly');
	expect(screen.queryByRole('button', { name: 'Вернуть типовой текст' })).toBeNull();
	await fireEvent.click(toggle('Повторить'));
	expect(text('Условия приёма')).not.toHaveAttribute('readonly');
});

it('после ошибки в свёрнутой секции видны причина, название поля и введённое после раскрытия', async () => {
	updateSettings.mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
	render(Page);
	await fireEvent.click(toggle('Фирма и реквизиты'));
	const field = text('Телефон сервиса');
	await fireEvent.input(field, { target: { value: '123' } });
	await fireEvent.click(toggle('Фирма и реквизиты'));
	await fireEvent.blur(field);
	await waitFor(() => expect(screen.getByText(/Телефон сервиса.*Нет связи/)).toBeVisible());
	expect(toggle('Фирма и реквизиты')).toHaveAttribute('aria-expanded', 'false');
	await fireEvent.click(toggle('Фирма и реквизиты'));
	expect(text('Телефон сервиса')).toHaveValue('123');
});

it('не предлагает повтор договора при отзыве права после ввода', async () => {
	const denied = Promise.withResolvers<never>();
	updateSettings.mockReturnValueOnce(denied.promise);
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	const field = text('Условия приёма');
	await fireEvent.input(field, { target: { value: 'Не терять' } });
	await fireEvent.blur(field);
	permissions.set('edit', false);
	denied.reject(new ApiError(403, 'forbidden', 'Право отозвано', null));
	await waitFor(() => expect(screen.getByText(/Условия приёма.*Право отозвано/)).toBeVisible());
	expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
	expect(field).toHaveValue('Не терять');
	expect(field).toHaveAttribute('readonly');
	await fireEvent.blur(field);
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	permissions.set('edit', true);
	updateSettings.mockResolvedValueOnce({
		intake_terms: 'Не терять',
		intake_terms_formatted: false
	});
	await waitFor(() => expect(field).not.toHaveAttribute('readonly'));
	await fireEvent.click(toggle('Повторить'));
	expect(updateSettings).toHaveBeenLastCalledWith({
		intake_terms: 'Не терять',
		intake_terms_guard: { expected: { text: 'Мои условия', formatted: false }, formatted: false }
	});
});

it('после смены сервера поздний ответ не разблокирует старую базу', async () => {
	const previous = Promise.withResolvers<typeof info>();
	getDocumentTermsOrNull.mockReturnValueOnce(previous.promise).mockResolvedValueOnce(null);
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	servers.set('current', {});
	await waitFor(() => expect(screen.getByText(/обновите сервер/i)).toBeVisible());
	previous.resolve(info);
	await previous.promise;
	await tick();
	expect(text('Условия приёма')).toHaveAttribute('readonly');
	expect(screen.queryByRole('button', { name: 'Вернуть типовой текст' })).toBeNull();
});

it('не возвращает старый просмотр типового текста после смены права', async () => {
	render(Page);
	await fireEvent.click(toggle('Условия выдачи'));
	await fireEvent.click(toggle('Вернуть типовой текст'));
	expect(screen.getByRole('alertdialog')).toBeVisible();
	permissions.set('edit', false);
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	permissions.set('edit', true);
	await waitFor(() => expect(text('Условия выдачи')).not.toHaveAttribute('readonly'));
	expect(screen.queryByRole('alertdialog')).toBeNull();
	expect(updateSettings).not.toHaveBeenCalled();
});

it('сбой проверки совместимости после возврата права не отправляет ранее отказанный договор', async () => {
	updateSettings.mockRejectedValue(new ApiError(403, 'forbidden', 'Право отозвано', null));
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	const field = text('Условия приёма');
	await fireEvent.input(field, { target: { value: 'Оставить черновик' } });
	await fireEvent.blur(field);
	await waitFor(() => expect(screen.getByText(/Условия приёма.*Право отозвано/)).toBeVisible());
	permissions.set('edit', false);
	await waitFor(() => expect(field).toHaveAttribute('readonly'));
	getDocumentTermsOrNull.mockResolvedValueOnce(null);
	permissions.set('edit', true);
	await waitFor(() => expect(screen.getByText(/обновите сервер/i)).toBeVisible());
	await fireEvent.blur(field);
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(field).toHaveValue('Оставить черновик');
	expect(updateSettings).toHaveBeenCalledTimes(1);
	expect(screen.queryByRole('button', { name: 'Повторить' })).toBeNull();
	await fireEvent.click(toggle('Фирма и реквизиты'));
	const phone = text('Телефон сервиса');
	updateSettings.mockResolvedValueOnce({ firm_phone: '123' });
	await fireEvent.input(phone, { target: { value: '123' } });
	await fireEvent.blur(phone);
	expect(updateSettings).toHaveBeenCalledTimes(2);
	expect(updateSettings).toHaveBeenLastCalledWith({ firm_phone: '123' });
	expect(field).toHaveValue('Оставить черновик');
});

it('после реального 403 проверяет право и справку повторно до явного сохранения договора', async () => {
	const me = Promise.withResolvers<void>();
	refreshMe.mockReturnValueOnce(me.promise);
	updateSettings.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет разрешения', null));
	render(Page);
	await fireEvent.click(toggle('Условия приёма'));
	const field = text('Условия приёма');
	await fireEvent.input(field, { target: { value: 'Оставить черновик' } });
	await fireEvent.blur(field);
	await waitFor(() => expect(screen.getByText(/Условия приёма.*Нет разрешения/)).toBeVisible());
	expect(field).toHaveAttribute('readonly');
	expect(screen.queryAllByRole('link', { name: /^Изменить шаблон: / })).toHaveLength(0);
	await fireEvent.blur(field);
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	expect(refreshMe).toHaveBeenCalledTimes(1);
	me.reject(new ApiError(0, 'network', 'Проверка недоступна', null));
	await waitFor(() => expect(screen.getByText(/Проверка недоступна/)).toBeVisible());
	expect(field).toHaveValue('Оставить черновик');
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	const infoAgain = Promise.withResolvers<typeof info>();
	getDocumentTermsOrNull.mockReturnValueOnce(infoAgain.promise);
	await fireEvent.click(toggle('Проверить права'));
	expect(refreshMe).toHaveBeenCalledTimes(2);
	expect(getDocumentTermsOrNull).toHaveBeenCalledTimes(2);
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	infoAgain.resolve(info);
	await waitFor(() => expect(field).not.toHaveAttribute('readonly'));
	await fireEvent.blur(field);
	await fireEvent.click(toggle('Образец: intake_act'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	updateSettings.mockResolvedValueOnce({
		intake_terms: 'Оставить черновик',
		intake_terms_formatted: false
	});
	await fireEvent.click(toggle('Повторить'));
	expect(updateSettings).toHaveBeenCalledTimes(2);
	expect(updateSettings.mock.calls[1]).toEqual(updateSettings.mock.calls[0]);
});

it.each(['Телефон сервиса', 'Сайт для проверки статуса заказа'])(
	'после 403 в поле «%s» сохраняет ввод при открытии образца и получении новых прав',
	async (label) => {
		const phone = label === 'Телефон сервиса';
		const value = phone ? '123' : 'https://service.example';
		refreshMe.mockImplementationOnce(async () => {
			permissions.set('edit', false);
		});
		updateSettings.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет разрешения', null));
		render(Page);
		await fireEvent.click(toggle(phone ? 'Фирма и реквизиты' : 'Ссылки и QR-коды'));
		const field = text(label);
		await fireEvent.input(field, { target: { value } });
		await fireEvent.blur(field);
		await waitFor(() => expect(field).toHaveAttribute('readonly'));
		await fireEvent.click(toggle('Образец: intake_act'));
		expect(updateSettings).toHaveBeenCalledTimes(1);
		expect(field).toHaveValue(value);
		refreshMe.mockImplementationOnce(async () => {
			permissions.set('edit', true);
		});
		getDocumentTermsOrNull.mockRejectedValueOnce(
			new ApiError(0, 'network', 'Справка недоступна', null)
		);
		await fireEvent.click(toggle('Проверить права'));
		await waitFor(() => expect(field).not.toHaveAttribute('readonly'));
		await fireEvent.click(toggle('Образец: intake_act'));
		expect(updateSettings).toHaveBeenCalledTimes(1);
		updateSettings.mockResolvedValueOnce({ [phone ? 'firm_phone' : 'status_url']: value });
		await fireEvent.click(
			within(screen.getByRole('status')).getByRole('button', { name: 'Повторить' })
		);
		expect(updateSettings).toHaveBeenCalledTimes(2);
		expect(updateSettings.mock.calls[1]).toEqual(updateSettings.mock.calls[0]);
	}
);

it.each([true, false])('образец ждёт ответ на удаление логотипа, успех — %s', async (ok) => {
	const removed = Promise.withResolvers<void>();
	getLogoInfo.mockResolvedValueOnce({ width: 4, height: 2, size: 70 });
	removeLogo.mockReturnValueOnce(removed.promise);
	render(Page);
	const sample = toggle('Образец: intake_act');
	await fireEvent.click(toggle('Логотип'));
	await fireEvent.click(await screen.findByRole('button', { name: 'Удалить' }));
	await fireEvent.click(
		within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Удалить' })
	);
	await fireEvent.click(sample);
	await tick();
	expect.soft(openPreview).not.toHaveBeenCalled();
	if (ok) removed.resolve();
	else removed.reject(new ApiError(503, 'unavailable', 'Не удалось удалить логотип', null));
	await waitFor(() => expect(openPreview).toHaveBeenCalledWith('intake_act', {}));
	await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
	if (ok) {
		expect(screen.getByText('Логотип не загружен')).toBeVisible();
		expect(toast.items).toHaveLength(0);
	} else {
		expect(screen.getByRole('img', { name: 'Логотип сервиса' })).toBeVisible();
		expect(toast.items.map((t) => t.message)).toEqual([
			expect.stringContaining('Не удалось удалить логотип')
		]);
	}
});

it('образец ждёт и ввод, сделанный во время загрузки логотипа, и сообщает об обоих отказах', async () => {
	const upload = Promise.withResolvers<never>();
	const phone = Promise.withResolvers<never>();
	uploadLogo.mockReturnValueOnce(upload.promise);
	updateSettings.mockReturnValueOnce(phone.promise);
	render(Page);
	await fireEvent.click(toggle('Фирма и реквизиты'));
	await fireEvent.click(toggle('Логотип'));
	await fireEvent.change(await screen.findByLabelText('Файл логотипа'), {
		target: { files: [new File(['bad'], 'logo.png', { type: 'image/png' })] }
	});
	await fireEvent.click(toggle('Образец: intake_act'));
	await fireEvent.input(text('Телефон сервиса'), { target: { value: '123' } });
	upload.reject(new ApiError(503, 'unavailable', 'Не удалось загрузить файл', null));
	await waitFor(() => expect(updateSettings).toHaveBeenCalledWith({ firm_phone: '123' }));
	expect.soft(openPreview).not.toHaveBeenCalled();
	phone.reject(new ApiError(0, 'network', 'Нет связи', null));
	await waitFor(() => expect(openPreview).toHaveBeenCalledWith('intake_act', {}));
	expect(toast.items).toHaveLength(1);
	expect(toast.items[0]?.message).toContain('Логотип (Не удалось загрузить файл)');
	expect(toast.items[0]?.message).toContain('Телефон сервиса (Нет связи)');
});

async function sampleWithFailedPhone() {
	const upload = Promise.withResolvers<void>();
	getLogoInfo.mockResolvedValueOnce(null).mockResolvedValueOnce({ width: 4, height: 2, size: 70 });
	uploadLogo.mockReturnValueOnce(upload.promise);
	updateSettings.mockRejectedValueOnce(new ApiError(503, 'unavailable', 'Нет связи', null));
	render(Page);
	await fireEvent.click(toggle('Фирма и реквизиты'));
	await fireEvent.click(toggle('Логотип'));
	await fireEvent.change(await screen.findByLabelText('Файл логотипа'), {
		target: { files: [new File(['test'], 'logo.png', { type: 'image/png' })] }
	});
	await fireEvent.input(text('Телефон сервиса'), { target: { value: '123' } });
	await fireEvent.click(toggle('Образец: intake_act'));
	const repeat = await screen.findByRole('button', { name: 'Повторить' });
	return { upload, repeat };
}

it('завершение загрузки логотипа само по себе не повторяет запись телефона', async () => {
	const { upload } = await sampleWithFailedPhone();
	upload.resolve();
	await waitFor(() => expect(openPreview).toHaveBeenCalledTimes(1));
	await fireEvent.blur(text('Телефон сервиса'));
	expect(updateSettings).toHaveBeenCalledTimes(1);
	expect(toast.items[0]?.message).toContain('Телефон сервиса (Нет связи)');
});

it('после загрузки логотипа ждёт телефон, даже если отдельно отказано в записи договора', async () => {
	const { upload, repeat } = await sampleWithFailedPhone();
	const retry = Promise.withResolvers<object>();
	updateSettings
		.mockReturnValueOnce(retry.promise)
		.mockRejectedValueOnce(new ApiError(503, 'unavailable', 'Сбой договора', null));
	await fireEvent.click(repeat);
	await fireEvent.click(toggle('Условия приёма'));
	await fireEvent.input(text('Условия приёма'), { target: { value: 'Свой текст' } });
	await screen.findByRole('button', { name: 'Повторить' }, { timeout: 3000 });
	expect(updateSettings).toHaveBeenNthCalledWith(
		3,
		expect.objectContaining({ intake_terms: 'Свой текст' })
	);
	upload.resolve();
	await waitFor(() => expect(toggle('Заменить…')).toBeEnabled());
	await tick();
	expect.soft(openPreview).not.toHaveBeenCalled();
	retry.resolve({});
	await waitFor(() => expect(openPreview).toHaveBeenCalledTimes(1));
	await fireEvent.blur(text('Условия приёма'));
	expect(updateSettings).toHaveBeenCalledTimes(3);
	expect(toast.items.map((item) => item.message)).toEqual([
		'В образце — сохранённые настройки. Не сохранено — Условия приёма (Сбой договора)'
	]);
});

it.each([true, false])(
	'образец дожидается обеих записей, повтор телефона завершается первым — %s',
	async (phoneFirst) => {
		const { upload, repeat } = await sampleWithFailedPhone();
		const retry = Promise.withResolvers<object>();
		updateSettings.mockReturnValueOnce(retry.promise);
		await fireEvent.click(repeat);
		expect(updateSettings).toHaveBeenNthCalledWith(2, { firm_phone: '123' });
		if (phoneFirst) {
			retry.resolve({});
			await screen.findByText('Сохранено');
			expect(openPreview).not.toHaveBeenCalled();
			upload.resolve();
		} else {
			upload.resolve();
			await waitFor(() => expect(toggle('Заменить…')).toBeEnabled());
			await tick();
			expect.soft(openPreview).not.toHaveBeenCalled();
			retry.resolve({});
		}
		await waitFor(() => expect(openPreview).toHaveBeenCalledTimes(1));
		expect(updateSettings).toHaveBeenCalledTimes(2);
		expect(toast.items).toHaveLength(0);
	}
);
