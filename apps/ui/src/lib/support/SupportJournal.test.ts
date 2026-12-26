import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import { adoptStored, clearToken, setToken } from '#lib/api/session.js';
import { resetSession } from '#lib/app/session-reset.js';
import { beginSupport, recordSupport, supportReport } from './journal.js';
import SupportJournal from './SupportJournal.svelte';

afterEach(() => {
	vi.useRealTimers();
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

it('без связи скачивает и копирует точно просмотренный текст, предупреждает о личных данных в окне и самом файле', async () => {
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
	expect(shown).toContain('Включён доступ с других компьютеров');
	expect(shown).toContain('Все разделы · Вся история');
	expect(shown).toMatch(/личные данные.*[Нн]е пересылайте/);
	expect(screen.getByText(/личные данные.*[Нн]е пересылайте/, { selector: 'p' })).toBeVisible();
	recordSupport('qrExpired');
	await user.click(button('Скопировать текст'));
	expect(copy).toHaveBeenCalledExactlyOnceWith(shown);
	await user.click(button('Сохранить журнал (.txt)'));
	expect(name).toMatch(/^MyWork-\d{4}-\d{2}-\d{2}-\d{4}\.txt$/);
	expect(saved?.type).toBe('text/plain;charset=utf-8');
	expect(await saved?.text()).toBe(shown);
	expect(screen.getByText(name)).toBeVisible();
	expect(screen.queryByText(/отправить журнал автору/)).toBeNull();
	expect(screen.queryAllByRole('link')).toHaveLength(0);
	expect(fetch).not.toHaveBeenCalled();
});

it('на Mac сохраняет открытый снимок через системное окно даже при недоступном архиве', async () => {
	const user = userEvent.setup();
	vi.stubGlobal('__MW_SUPPORT_SAVE__', true);
	const invoke = vi.fn().mockImplementation(async (command: string) => {
		if (command === 'support_save') return '/tmp/Мой журнал.txt';
		throw new Error('offline');
	});
	vi.stubGlobal('__TAURI_INTERNALS__', { invoke });
	const blob = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	const save = button('Сохранить журнал (.txt)');
	await waitFor(() => expect(save).toBeEnabled());
	const shown = preview().value;
	recordSupport('qrIssued');
	await user.click(save);
	expect(invoke).toHaveBeenLastCalledWith(
		'support_save',
		{
			name: expect.stringMatching(/^MyWork-\d{4}-\d{2}-\d{2}-\d{4}\.txt$/),
			text: shown
		},
		undefined
	);
	expect(await screen.findByText('/tmp/Мой журнал.txt')).toBeVisible();
	expect(blob).not.toHaveBeenCalled();
});

it('отмена на Mac не сообщает об успехе, отказ показывает причину и сохраняет текст', async () => {
	const user = userEvent.setup();
	vi.stubGlobal('__MW_SUPPORT_SAVE__', true);
	const invoke = vi
		.fn()
		.mockResolvedValue({ entries: [], os: 'macos', version: '0.2.4', run: 'new' });
	vi.stubGlobal('__TAURI_INTERNALS__', { invoke });
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	const save = button('Сохранить журнал (.txt)');
	await waitFor(() => expect(save).toBeEnabled());
	const shown = preview().value;
	invoke.mockResolvedValueOnce(null).mockRejectedValueOnce('Файл уже есть');
	await user.click(save);
	await waitFor(() => expect(save).toBeEnabled());
	expect(invoke).toHaveBeenLastCalledWith('support_save', expect.anything(), undefined);
	expect(screen.queryByText(/Журнал сохранён|Загрузка началась/)).toBeNull();
	await user.click(save);
	expect(await screen.findByText(/Файл уже есть/)).toBeVisible();
	expect(button('Скопировать текст')).toBeEnabled();
	expect(preview().value).toBe(shown);
});

it('ошибка скачивания оставляет возможность скопировать текст', async () => {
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
	expect(await screen.findByText('Текст скопирован')).toBeVisible();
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
	expect(screen.getByText(/папку загрузок/)).toBeVisible();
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

it('по умолчанию показывает всю историю и подробности только известных запросов', async () => {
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
	expect(preview().value).toContain('Повтор');
	expect(preview().value).toContain('Старый отказ');
	expect(preview().value).not.toContain('Постороннее');
	expect(fetch).toHaveBeenCalledOnce();
	expect(JSON.parse(fetch.mock.calls[0]![1].body)).toEqual({ request_ids: [id] });
});

function withoutSignalHelpers() {
	vi.stubGlobal(
		'AbortSignal',
		Object.assign(class extends AbortSignal {}, { any: undefined, timeout: undefined })
	);
}

it('без AbortSignal.any показывает событие архива и его подробности с сервера', async () => {
	withoutSignalHelpers();
	const id = 'a'.repeat(32);
	const entries = [
		{
			id,
			operation: id,
			requestId: id,
			section: 'api',
			at: Date.now(),
			failed: true,
			message: 'Отказ из архива'
		}
	];
	vi.stubGlobal('__TAURI_INTERNALS__', {
		invoke: vi.fn().mockResolvedValue({ entries, os: 'macOS', version: '0.2.4', run: 'new' })
	});
	vi.stubGlobal(
		'fetch',
		vi.fn().mockResolvedValue(
			Response.json({
				entries: [{ request_id: id, at_ms: Date.now(), message: 'Подробности отказа' }]
			})
		)
	);
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
	expect(preview().value).toContain('Отказ из архива');
	expect(preview().value).toContain('Подробности отказа');
});

it('через 35 секунд перестаёт ждать архив, ещё через 4,5 секунды отменяет запрос и даёт сохранить местный журнал', async () => {
	const { trace } = await import('./journal.js');
	withoutSignalHelpers();
	const id = 'b'.repeat(32);
	trace('api', 'Местный отказ', true, id, id);
	const archive = Promise.withResolvers<unknown>();
	vi.stubGlobal('__TAURI_INTERNALS__', { invoke: () => archive.promise });
	let details: AbortSignal | undefined;
	vi.stubGlobal('fetch', (_url: string, init: RequestInit) => {
		details = init.signal!;
		return new Promise<Response>((_, reject) => {
			details!.addEventListener('abort', () => reject(new DOMException('Отмена', 'AbortError')));
		});
	});
	vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
	render(SupportJournal);
	await fireEvent.click(button('Журнал для поддержки'));
	await vi.advanceTimersByTimeAsync(34999);
	expect(button('Сохранить журнал (.txt)')).toBeDisabled();
	expect(details).toBeUndefined();
	await vi.advanceTimersByTimeAsync(1);
	expect(details?.aborted).toBe(false);
	archive.resolve({
		entries: [],
		notice: 'Опоздавший архив',
		os: 'macOS',
		version: '0.2.4',
		run: 'new'
	});
	await vi.advanceTimersByTimeAsync(4499);
	expect(details?.aborted).toBe(false);
	await vi.advanceTimersByTimeAsync(1);
	expect(details?.aborted).toBe(true);
	expect(button('Сохранить журнал (.txt)')).toBeEnabled();
	expect(preview().value).toContain('Местный отказ');
	expect(preview().value).toContain('Архив компьютера недоступен');
	expect(preview().value).toContain('Подробности сервера недоступны');
	expect(preview().value).not.toContain('Опоздавший архив');
});

it('при смене пользователя отменяет запрос и не показывает запоздалый отчёт', async () => {
	const { trace } = await import('./journal.js');
	withoutSignalHelpers();
	const id = '1'.repeat(32);
	trace('api', 'Отказ', true, id, id);
	const pending = Promise.withResolvers<Response>();
	const fetch = vi.fn().mockReturnValue(pending.promise);
	vi.stubGlobal('fetch', fetch);
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	expect(fetch).toHaveBeenCalledOnce();
	const signal: AbortSignal = fetch.mock.calls[0]![1].signal;
	expect(signal.aborted).toBe(false);
	setToken('new', false, 2);
	expect(signal.aborted).toBe(true);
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
	expect(preview().value.split('\n\n')[0]).not.toContain('Посторонняя ошибка');
	expect(preview().value).toContain('Посторонняя ошибка');
	expect(screen.getByRole('combobox', { name: 'Период' })).toHaveTextContent('Вся история');
	expect(screen.getByRole('combobox', { name: 'Раздел' })).toHaveTextContent('Все разделы');
	await chooseFilter('Период', 'За сутки');
	await waitFor(() => expect(preview().value).toContain('Посторонняя ошибка'));
	expect(preview().value.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/);
	await chooseFilter('Раздел', 'Подключение телефона');
	await waitFor(() =>
		expect(preview().value.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/)
	);
	await chooseFilter('Раздел', 'Все разделы');
	await chooseFilter('Период', 'Журнал этой попытки');
	await waitFor(() => expect(preview().value).not.toContain('Посторонняя ошибка'));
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
	expect(preview().value).toContain('Вся история');
	expect(screen.getByRole('combobox', { name: 'Период' })).toBeVisible();
});

it('запрашивает подробности всех отказов партиями, при отзыве доступа убирает предыдущие ответы', async () => {
	const { serverDetails } = await import('./details.js');
	const entries = Array.from({ length: 501 }, (_, i) => ({
		requestId: i.toString(16).padStart(32, '0'),
		at: Date.now(),
		id: String(i),
		message: 'Отказ',
		section: 'api' as const,
		operation: String(i),
		failed: true
	}));
	const batches: number[] = [];
	let deny = false;
	let offline = false;
	vi.stubGlobal(
		'fetch',
		vi.fn(async (_url: string, init: RequestInit) => {
			const ids = JSON.parse(init.body as string).request_ids as string[];
			batches.push(ids.length);
			if (offline && batches.length > 1) throw new TypeError('network');
			if (deny && batches.length > 1) return new Response(null, { status: 403 });
			return Response.json({
				entries: ids.map((request_id) => ({
					request_id,
					at_ms: Date.now(),
					message: 'token=параметр · 123-456'
				}))
			});
		})
	);
	const all = await serverDetails(entries, new AbortController().signal);
	expect(batches).toEqual([100, 100, 100, 100, 100, 1]);
	expect(all.messages.size).toBe(501);
	expect(all.messages.get(entries[0]!.requestId)?.[0]).toContain('token=параметр · 123-456');
	expect(all.notices).toHaveLength(0);
	batches.length = 0;
	deny = true;
	const revoked = await serverDetails(entries, new AbortController().signal);
	expect(revoked.messages.size).toBe(0);
	expect(revoked.notices[0]).toContain('Нет доступа');
	batches.length = 0;
	deny = false;
	offline = true;
	const partial = await serverDetails(entries, new AbortController().signal);
	expect(partial.messages.size).toBe(100);
	expect(partial.notices[0]).toContain('недоступны');
});

it.each([401, 403])(
	'после отзыва доступа %i с обрывом тела не показывает архив других сеансов и уже загруженные ответы',
	async (status) => {
		const { trace } = await import('./journal.js');
		trace('app', 'Мой текущий сеанс');
		const entries = Array.from({ length: 101 }, (_, i) => ({
			id: String(i),
			section: 'api',
			operation: String(i),
			at: Date.now() - 1000,
			failed: true,
			requestId: i.toString(16).padStart(32, '0'),
			message: 'Другой сеанс ' + i
		}));
		vi.stubGlobal('__TAURI_INTERNALS__', {
			invoke: vi.fn().mockResolvedValue({
				entries,
				notice: null,
				privileged: true,
				os: 'macOS',
				version: '0.2.4',
				run: 'new'
			})
		});
		const last = Promise.withResolvers<Response>();
		const fetch = vi
			.fn()
			.mockResolvedValueOnce(
				Response.json({
					entries: [
						{
							request_id: entries.at(-1)!.requestId,
							at_ms: Date.now(),
							message: 'Подробности доступа'
						}
					]
				})
			)
			.mockReturnValueOnce(last.promise);
		vi.stubGlobal('fetch', fetch);
		render(SupportJournal);
		await userEvent.click(button('Журнал для поддержки'));
		await waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
		const during = preview().value;
		last.resolve(
			new Response(
				new ReadableStream({
					start(c) {
						c.error(new Error('connection closed'));
					}
				}),
				{ status }
			)
		);
		await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
		expect(preview().value).toContain('Нет доступа');
		expect(preview().value).toContain('Мой текущий сеанс');
		expect(preview().value).not.toMatch(/Другой сеанс|Подробности доступа/);
		expect(during).not.toMatch(/Другой сеанс|Подробности доступа/);
	}
);

it('без доступа к серверу сохраняет уже разрешённые местные события первой установки', async () => {
	const { trace } = await import('./journal.js');
	const id = '4'.repeat(32);
	trace('api', 'Запрос без входа', true, id, id);
	const entries = [
		{
			id: '2',
			at: Date.now(),
			section: 'vps',
			operation: '3'.repeat(32),
			failed: false,
			message: 'Проба SSH первой установки'
		}
	];
	vi.stubGlobal('__TAURI_INTERNALS__', {
		invoke: vi
			.fn()
			.mockResolvedValue({ entries, privileged: false, os: 'macOS', version: '0.2.4', run: 'new' })
	});
	vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(null, { status: 401 })));
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	await waitFor(() => expect(button('Сохранить журнал (.txt)')).toBeEnabled());
	expect(preview().value).toContain('Нет доступа');
	expect(preview().value).toContain('Проба SSH первой установки');
});

it('сохраняет в файле и буфере те же строки многострочной ошибки Windows, что в поле просмотра', async () => {
	const { trace, snapshot } = await import('./journal.js');
	const raw = 'Путь C:\\Заказы\\123-456\r\nОшибка: token=синтаксис\rкод выхода 5';
	trace('app', raw, true);
	const user = userEvent.setup();
	const copy = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue();
	let blob: Blob | undefined;
	URL.createObjectURL = (value) => {
		if (value instanceof Blob) blob = value;
		return 'blob:test';
	};
	vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
	render(SupportJournal);
	await user.click(button('Журнал для поддержки'));
	const shown = preview().value;
	await user.click(button('Скопировать текст'));
	await user.click(button('Сохранить журнал (.txt)'));
	expect(await blob?.text()).toBe(shown);
	expect(copy).toHaveBeenCalledWith(shown);
	expect(shown).toContain('Путь C:\\Заказы\\123-456\nОшибка: token=синтаксис\nкод выхода 5');
	expect(snapshot().entries.at(-1)?.message).toBe(raw);
});

async function chooseFilter(name: string, option: string) {
	Element.prototype.scrollIntoView ??= () => {};
	screen.getByRole('combobox', { name }).focus();
	await userEvent.keyboard('{Enter}');
	const index = screen
		.getAllByRole('option', { hidden: true })
		.findIndex((item) => item.textContent?.trim() === option);
	expect(index).toBeGreaterThanOrEqual(0);
	await userEvent.keyboard('{Home}' + '{ArrowDown}'.repeat(index) + '{Enter}');
	expect(screen.getByRole('combobox', { name })).toHaveTextContent(option);
}

it('смена раздела сохраняет период и не возвращает старые события', async () => {
	const { trace } = await import('./journal.js');
	const clock = vi.spyOn(Date, 'now').mockReturnValue(Date.now() - 1_000_000);
	trace('phone', 'Старое событие');
	clock.mockRestore();
	trace('phone', 'Новое событие');
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	expect(preview().value).toContain('Старое событие');
	await chooseFilter('Период', 'Последние 15 минут');
	await chooseFilter('Раздел', 'Подключение телефона');
	expect(preview().value).not.toContain('Старое событие');
	expect(preview().value).toContain('Новое событие');
});

it('после смены раздела учитывает архив и отменяет фильтр проблемы только если ошибок нет', async () => {
	const entries = [
		{
			id: 'test',
			operation: 'test',
			section: 'vps',
			failed: true,
			at: Date.now(),
			message: 'Сбой сервера'
		}
	];
	vi.stubGlobal('__TAURI_INTERNALS__', {
		invoke: vi.fn().mockResolvedValue({ entries, os: 'Linux', version: '0.2.2', run: 'new' })
	});
	render(SupportJournal);
	await userEvent.click(button('Журнал для поддержки'));
	await waitFor(() => expect(preview().value).toContain('Сбой сервера'));
	await chooseFilter('Период', 'Последняя проблема');
	await chooseFilter('Раздел', 'Свой сервер');
	await waitFor(() => expect(preview().value).toContain('Сбой сервера'));
	expect(screen.getByRole('combobox', { name: 'Период' })).toHaveTextContent('Последняя проблема');
	await chooseFilter('Раздел', 'Подключение телефона');
	expect(screen.getByRole('combobox', { name: 'Период' })).toHaveTextContent('Вся история');
});
