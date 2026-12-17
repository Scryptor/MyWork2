import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { adoptStored, clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { beginSupport, recordSupport, supportReport } from './journal.js';
import SupportJournal from './SupportJournal.svelte';

afterEach(() => {
	clearToken();
	localStorage.clear();
	resetSession();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
});

const button = (name: string) => screen.getByRole('button', { name });
const preview = () =>
	screen.getByRole('textbox', { name: 'Содержимое файла' }) as HTMLTextAreaElement;

it.each(['вход', 'принятие сеанса', 'новый токен', 'выход', 'смена пользователя'])(
	'%s закрывает журнал и сбрасывает события без общей очистки приложения',
	async (change) => {
		if (!['вход', 'принятие сеанса'].includes(change)) setToken('one', true, 1);
		const finish = beginSupport();
		recordSupport('qrIssued');
		render(SupportJournal);
		await userEvent.click(button('Журнал для поддержки'));
		expect(preview().value).toContain('Показан QR-код');
		if (change === 'вход') setToken('two', false, 2);
		else {
			if (change === 'выход') localStorage.removeItem('mw.session');
			else
				localStorage.setItem(
					'mw.session',
					JSON.stringify({
						token: 'two',
						user_id: change === 'новый токен' ? 1 : 2
					})
				);
			if (change === 'принятие сеанса') adoptStored();
			else window.dispatchEvent(new StorageEvent('storage', { key: 'mw.session' }));
		}
		finish('signedIn');
		expect(supportReport().text).toContain('Нет событий');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	}
);

it('повторная запись того же токена оставляет события', () => {
	setToken('one', true, 1);
	recordSupport('phoneHelp');
	setToken('one', true, 1);
	expect(supportReport().text).toContain('Открыта помощь');
});

it('без связи скачивает и копирует точно просмотренный текст, предлагает только личные контакты автора', async () => {
	const user = userEvent.setup();
	const fetch = vi.fn().mockRejectedValue(new Error('offline'));
	vi.stubGlobal('fetch', fetch);
	const copy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
	let saved: Blob | undefined;
	let name = '';
	URL.createObjectURL = (blob) => {
		if (blob instanceof Blob) saved = blob;
		return 'blob:test';
	};
	vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
		this: HTMLAnchorElement
	) {
		name = this.download;
	});

	recordSupport('qrIssued');
	recordSupport('hostStarted');
	render(SupportJournal, { props: { section: 'phone', label: 'Помощь и журнал' } });
	await user.click(button('Помощь и журнал'));
	await screen.findByRole('dialog', { name: 'Журнал для поддержки' });
	const shown = preview().value;
	expect(preview()).toHaveAttribute('readonly');
	expect(shown).toContain('Показан QR-код');
	expect(shown).not.toContain('Включён доступ с других компьютеров');
	recordSupport('qrExpired');
	await user.click(button('Скопировать текст'));
	expect(copy).toHaveBeenCalledExactlyOnceWith(shown);
	await user.click(button('Сохранить журнал (.txt)'));
	expect(name).toMatch(/^MyWork-\d{4}-\d{2}-\d{2}-\d{4}\.txt$/);
	expect(saved?.type).toBe('text/plain;charset=utf-8');
	expect(await saved?.text()).toBe(shown);
	expect(screen.getByText(name)).toBeVisible();
	expect(screen.getByText(/скрепк/)).toBeVisible();
	const links = screen.getAllByRole('link');
	expect(links.map((link) => link.getAttribute('href')).sort()).toEqual([
		'https://t.me/scrpto89',
		'https://vk.com/scrypto'
	]);
	for (const link of links)
		expect(link).toHaveAttribute('rel', expect.stringContaining('noreferrer'));
	expect(fetch).not.toHaveBeenCalled();
});

it('ошибка скачивания оставляет возможность передать текст, в программе ссылки открывает система', async () => {
	const user = userEvent.setup();
	vi.stubGlobal('__TAURI_INTERNALS__', {});
	vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
	URL.createObjectURL = () => {
		throw new Error('secret');
	};
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
	await user.click(button('Сохранить журнал (.txt)'));
	expect(await screen.findByText(/Не удалось начать загрузку/)).toBeVisible();
	expect(screen.queryByText(/secret/)).toBeNull();
	await user.click(button('Скопировать текст'));
	expect(await screen.findByText(/Вставьте скопированный текст/)).toBeVisible();
	for (const link of screen.getAllByRole('link')) {
		expect(link).not.toHaveAttribute('target', '_blank');
		expect(link).toHaveAttribute('rel', expect.stringContaining('external'));
	}
});

it('при запрете копирования выделяет текст для ручного копирования и при выходе закрывает окно', async () => {
	const user = userEvent.setup();
	vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('denied'));
	recordSupport('networkOpen');
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	await user.click(button('Скопировать текст'));
	expect(await screen.findByText(/Скопируйте выделенный текст/)).toBeVisible();
	expect(preview()).toHaveFocus();
	expect(preview().selectionEnd - preview().selectionStart).toBe(preview().value.length);
	resetSession();
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	await user.click(button('Журнал для поддержки'));
	expect(preview().value).toContain('Нет событий');
});

it('показывает подсказку на узком экране и не заменяет её запоздалым ответом буфера обмена', async () => {
	const user = userEvent.setup();
	const pending = Promise.withResolvers<void>();
	vi.spyOn(navigator.clipboard, 'writeText').mockReturnValue(pending.promise);
	const scroll = vi.fn();
	Element.prototype.scrollIntoView = scroll;
	URL.createObjectURL = () => 'blob:test';
	vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	await user.click(button('Скопировать текст'));
	await user.click(button('Сохранить журнал (.txt)'));
	pending.resolve();
	await pending.promise;
	await waitFor(() => expect(scroll).toHaveBeenCalledWith({ block: 'nearest' }));
	expect(screen.getByText(/скрепк/)).toBeVisible();
});

it('при смене раздела обновляет предпросмотр и убирает сообщение от предыдущего файла', async () => {
	const user = userEvent.setup();
	vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
	recordSupport('networkOpen');
	recordSupport('phoneHelp');
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	await user.click(button('Скопировать текст'));
	expect(await screen.findByText('Текст скопирован')).toBeVisible();
	Element.prototype.scrollIntoView ??= () => {};
	screen.getByRole('combobox', { name: 'Раздел' }).focus();
	await user.keyboard('{Enter}{ArrowDown}{Enter}');
	expect(preview().value).not.toContain('Открыты настройки сети');
	expect(preview().value).toContain('Открыта помощь');
	expect(screen.queryByText('Текст скопирован')).toBeNull();
});

it('по умолчанию выбирает последний отказ с началом операции, ответ сервера только по выбранному запросу', async () => {
	const { trace } = await import('./journal.js');
	const id = '1'.repeat(32);
	trace('api', 'Старый отказ', true);
	trace('api', 'Начало', false, id);
	trace('api', 'Конфликт', true, id, id);
	trace('api', 'Повтор');
	const fetch = vi.fn().mockResolvedValue(
		Response.json({
			entries: [
				{ request_id: id, at_ms: Date.now(), message: 'Ограничение таблицы' },
				{ request_id: '2'.repeat(32), at_ms: Date.now(), message: 'Постороннее' }
			]
		})
	);
	vi.stubGlobal('fetch', fetch);
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	await waitFor(() => expect(preview().value).toContain('Ограничение таблицы'));
	expect(preview().value).toContain('Начало');
	expect(preview().value).not.toMatch(/Повтор|Постороннее|Старый отказ/);
	expect(fetch).toHaveBeenCalledOnce();
	expect(JSON.parse(fetch.mock.calls[0]![1].body)).toEqual({ request_ids: [id] });
});

it('при смене пользователя не показывает запоздалый отчёт', async () => {
	const { trace } = await import('./journal.js');
	const id = '1'.repeat(32);
	trace('api', 'Отказ', true, id, id);
	const pending = Promise.withResolvers<Response>();
	vi.stubGlobal('fetch', vi.fn().mockReturnValue(pending.promise));
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	setToken('new', false, 2);
	pending.resolve(
		Response.json({ entries: [{ request_id: id, at_ms: Date.now(), message: 'Причина' }] })
	);
	await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
	await userEvent.click(button('Журнал для поддержки'));
	expect(preview().value).not.toMatch(/Причина|Отказ/);
});

it('при запасном рендеринге HTTP 200 и отказе диагностики сохраняет местный отчёт', async () => {
	const { requestFile } = await import('#lib/api/client.js');
	const fetch = vi
		.fn()
		.mockResolvedValueOnce(new Response('pdf', { headers: { 'x-mw-support-error': '1' } }))
		.mockResolvedValueOnce(new Response(null, { status: 401 }));
	vi.stubGlobal('fetch', fetch);
	await requestFile('/print');
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
	expect(preview().value).toContain('HTTP 200');
	expect(preview().value).toContain('запасной');
	expect(preview().value).toContain('Нет доступа');
	expect(fetch).toHaveBeenCalledTimes(2);
});

it.each(['/capture', '/pair'])('не читает архив и серверные детали на %s', async (path) => {
	const { trace } = await import('./journal.js');
	setToken('employee', true, 1);
	history.replaceState(null, '', path);
	try {
		const invoke = vi.fn();
		const fetch = vi.fn();
		vi.stubGlobal('__TAURI_INTERNALS__', { invoke });
		vi.stubGlobal('fetch', fetch);
		trace('phone', 'Ошибка приглашения', true, 'a', 'a');
		render(SupportJournal);
		await userEvent.click(button('Журнал для поддержки'));
		await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
		expect(preview().value).toContain('Ошибка приглашения');
		expect(invoke).not.toHaveBeenCalled();
		expect(fetch).not.toHaveBeenCalled();
	} finally {
		history.replaceState(null, '', '/');
	}
});

it('после перезапуска находит точную попытку по номеру, отделяет проверку с компьютера от пробного запуска и новой ошибки', async () => {
	const operation = '1'.repeat(32);
	const entries = [
		'Connection refused',
		'Проверка · workstation · tcp/timeout · 192.0.2.7:8443 · <b>текст</b>',
		'publish_failed',
		'Посторонняя ошибка'
	].map((message, i) => ({
		id: String(i),
		operation: i === 3 ? '2'.repeat(32) : operation,
		at: Date.now(),
		failed: true,
		section: 'vps',
		message
	}));
	vi.stubGlobal('__TAURI_INTERNALS__', {
		invoke: vi.fn().mockResolvedValue({ entries, os: 'Linux', version: '0.2.2', run: 'new' })
	});
	render(SupportJournal, {
		section: 'vps',
		attempt: { operation, cause: { source: 'workstation', stage: 'tcp', code: 'timeout' } }
	});
	await userEvent.click(button('Журнал этой попытки'));
	await waitFor(() => expect(preview().value).toContain('Connection refused'));
	expect(preview().value.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/);
	expect(preview().value).toContain('<b>текст</b>');
	expect(preview().value).not.toContain('Посторонняя ошибка');
	expect(screen.getByRole('combobox', { name: 'Проблема' })).toHaveTextContent('tcp/timeout');
});
it('после входа показывает итог HTTPS отдельно от пробного отказа и ответа команды', async () => {
	const operation = 'a'.repeat(32);
	const entries = [
		{ failed: true, message: 'Проверка · workstation · tcp/refused · 192.0.2.7:8443' },
		{ failed: false, message: 'HTTPS · confirmed · SSH', httpsResult: true },
		{ failed: false, message: 'vps_https · ответ получен' }
	].map((e, i) => ({ ...e, id: String(i), operation, at: Date.now(), section: 'vps' }));
	vi.stubGlobal('__TAURI_INTERNALS__', {
		invoke: vi.fn().mockResolvedValue({ entries, os: 'Linux', version: '0.2.2', run: 'new' })
	});
	render(SupportJournal, { section: 'vps', attempt: { operation } });
	await userEvent.click(button('Журнал этой попытки'));
	await waitFor(() => expect(preview().value).toContain('tcp/refused'));
	const header = preview().value.split('\n\n')[0];
	expect(header).toContain('confirmed');
	expect(header).not.toMatch(/Первичная причина|tcp\/refused/);
	expect(preview().value).toContain('ответ получен');
});

it('при потере истории не подставляет чужую ошибку и оставляет ручной выбор проблемы', async () => {
	recordSupport('vpsFailed');
	render(SupportJournal, { section: 'vps', attempt: { operation: 'a'.repeat(32) } });
	await userEvent.click(button('Журнал этой попытки'));
	expect(preview().value).toContain('История этой попытки недоступна');
	expect(preview().value).not.toContain('Последняя проблема');
	expect(screen.getByRole('combobox', { name: 'Проблема' })).toBeVisible();
});
