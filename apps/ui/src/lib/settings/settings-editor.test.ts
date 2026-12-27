// @vitest-environment node
import { afterEach, beforeEach, describe, expect, expectTypeOf, it, vi } from 'vitest';
import type { AppSettings } from '$api/AppSettings';
import type { FirmLink } from '$api/FirmLink';
import type { SettingsPatch } from '$api/SettingsPatch';
import { ApiError } from '#lib/api/client.js';
import { discardQueues, hasUnsaved, settleQueues } from '#lib/app/session-reset.js';
import { saveWithoutRejected } from './partial-save.js';
import { termsFields } from './terms-patch.js';
import { createSettingsEditor, type SettingsEditor } from './settings-editor.svelte.js';

const getSettings = vi.hoisted(() => vi.fn<() => Promise<AppSettings>>());
vi.mock('#lib/api/catalogs.js', () => ({ getSettings }));

const SERVER = {
	firm_name: 'Сервис',
	intake_terms: '  <p>Приём</p>\r\nТекст  ',
	intake_terms_formatted: false,
	issue_terms: 'Выдача',
	issue_terms_formatted: true,
	currency_symbol: '₽',
	master_percent: 40,
	diagnostics_overdue_days: 3,
	ready_stale_days: 30
} as AppSettings;

const validation = (field: string, code: string) =>
	new ApiError(422, 'validation', 'Ошибка', {
		code: 'validation',
		message: 'Ошибка',
		fields: [{ field, code, message: 'x' }],
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

let save: ReturnType<typeof vi.fn<(patch: SettingsPatch) => Promise<AppSettings>>>;
let refreshAccess: ReturnType<typeof vi.fn<() => Promise<void>>>;
let refresh: ReturnType<typeof vi.fn<() => Promise<void>>>;
let editor: SettingsEditor;

let server: AppSettings;
function make(can: boolean | (() => boolean) = true) {
	editor = createSettingsEditor({
		can: typeof can === 'boolean' ? () => can : can,
		refreshAccess,
		settings: () => server,
		save,
		refresh,
		delayMs: 600
	});
}

beforeEach(() => {
	vi.useFakeTimers();
	server = { ...SERVER };
	getSettings.mockReset().mockImplementation(async () => server);
	save = vi.fn(async (p: SettingsPatch) => ({ ...SERVER, ...p }) as AppSettings);
	refresh = vi.fn(async () => {});
	refreshAccess = vi.fn(async () => {});
});
afterEach(() => {
	editor.dispose();
	vi.useRealTimers();
});

describe('createSettingsEditor', () => {
	it('выход из ссылки до отказа телефона не оставляет таймер повтора', async () => {
		make();
		const first = Promise.withResolvers<AppSettings>();
		save.mockReturnValueOnce(first.promise);
		editor.edit('firm_phone', '123');
		const opening = editor.flush();
		editor.type('status_url', 'https://service.example');
		const leaving = editor.flush({ retryFailed: false });
		first.reject(new ApiError(503, 'unavailable', 'Нет связи', null));
		expect(await Promise.all([opening, leaving])).toEqual([false, false]);
		await vi.advanceTimersByTimeAsync(1200);
		expect(save).toHaveBeenCalledTimes(1);
		expect(editor.pendingFields()).toEqual(['firm_phone', 'status_url']);
		editor.retry();
		expect(await editor.flush({ retryFailed: false })).toBe(true);
		expect(save).toHaveBeenNthCalledWith(2, {
			firm_phone: '123',
			status_url: 'https://service.example'
		});
	});

	it('исправленный адрес после ошибки проверки сохраняется при выходе из поля', async () => {
		make();
		save.mockRejectedValueOnce(validation('status_url', 'invalid'));
		editor.type('status_url', 'не ссылка');
		expect(await editor.flush({ retryFailed: false })).toBe(false);
		editor.type('status_url', 'https://service.example');
		expect(await editor.flush({ retryFailed: false })).toBe(true);
		expect(save).toHaveBeenNthCalledWith(2, { status_url: 'https://service.example' });
		expect(editor.pendingFields()).toEqual([]);
	});

	it('ожидание без повтора не отправляет отказанные реквизиты вместе с новой ссылкой', async () => {
		make();
		save.mockRejectedValueOnce(new ApiError(503, 'unavailable', 'Нет связи', null));
		editor.edit('firm_phone', '123');
		expect(await editor.flush()).toBe(false);
		editor.type('status_url', 'https://service.example');
		expect(await editor.flush({ retryFailed: false })).toBe(false);
		await vi.advanceTimersByTimeAsync(600);
		expect(save).toHaveBeenCalledTimes(1);
		editor.retry();
		expect(await editor.flush({ retryFailed: false })).toBe(true);
		expect(save).toHaveBeenNthCalledWith(2, {
			firm_phone: '123',
			status_url: 'https://service.example'
		});
	});

	it('правка во время повтора без ошибочного поля не теряется', async () => {
		make();
		const retry = Promise.withResolvers<AppSettings>();
		const error = validation('master_percent', 'out_of_range');
		save.mockRejectedValueOnce(error).mockReturnValueOnce(retry.promise);
		editor.edit('master_percent', 120);
		editor.edit('firm_name', 'Ремонт');
		const first = editor.flush();
		await vi.advanceTimersByTimeAsync(0);
		expect(save).toHaveBeenLastCalledWith({ firm_name: 'Ремонт' });
		editor.edit('firm_name', 'Ремонт телефонов');
		retry.resolve(SERVER);
		await first;
		expect(editor.value('firm_name', SERVER.firm_name)).toBe('Ремонт телефонов');
		await vi.advanceTimersByTimeAsync(600);
		expect(save).toHaveBeenLastCalledWith({ firm_name: 'Ремонт телефонов', master_percent: 120 });
	});

	it('flush возвращает false при отказе и true после успеха, включая ввод без потери фокуса', async () => {
		make();
		const error = validation('timezone', 'invalid');
		save.mockRejectedValueOnce(error);
		editor.type('timezone', 'Mars/Olympus');
		expect(await editor.flush()).toBe(false);
		expect(editor.lastError).toBe(error);
		expect(editor.error).toBeNull();
		editor.type('timezone', 'Europe/Moscow');
		expect(await editor.flush()).toBe(true);
		expect(editor.lastError).toBeNull();
		expect(save).toHaveBeenLastCalledWith({ timezone: 'Europe/Moscow' });
	});

	it('sends nothing without the right to manage settings', async () => {
		make(false);
		editor.edit('intake_terms', 'Новое');
		editor.edit('firm_name', 'Новое');
		editor.commit('intake_required_fields', true);
		editor.editNumber('master_percent', '50');
		await vi.advanceTimersByTimeAsync(2000);
		await editor.flush();
		expect(save).not.toHaveBeenCalled();
		expect(editor.canEdit).toBe(false);
		expect(editor.value('firm_name', 'Сервис')).toBe('Сервис');
	});

	it('two quick changes go as one PATCH and the catalogs are read again after it', async () => {
		make();
		editor.edit('firm_name', 'Новое');
		await vi.advanceTimersByTimeAsync(200);
		editor.edit('currency_symbol', '$');
		await vi.advanceTimersByTimeAsync(700);
		expect(save).toHaveBeenCalledTimes(1);
		expect(save).toHaveBeenCalledWith({ firm_name: 'Новое', currency_symbol: '$' });
		expect(refresh).toHaveBeenCalledTimes(1);
	});

	it('shows the server error under its field and keeps the typed value', async () => {
		make();
		save.mockRejectedValueOnce(validation('diagnostics_overdue_days', 'out_of_range'));
		editor.editNumber('diagnostics_overdue_days', '0');
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldError('diagnostics_overdue_days')).toBe('От 1 до 365');
		expect(editor.draft('diagnostics_overdue_days', 3)).toBe('0');
		editor.editNumber('diagnostics_overdue_days', '5');
		expect(editor.fieldError('diagnostics_overdue_days')).toBeUndefined();
	});

	it('an empty currency is «Обязательное поле»', async () => {
		make();
		save.mockRejectedValueOnce(validation('currency_symbol', 'required'));
		editor.edit('currency_symbol', '');
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldError('currency_symbol')).toBe('Обязательное поле');
	});

	it('what is not a number is not sent', async () => {
		make();
		editor.editNumber('master_percent', '');
		expect(editor.fieldError('master_percent')).toBe('Обязательное поле');
		editor.editNumber('master_percent', '4x');
		expect(editor.fieldError('master_percent')).toBe('Введите целое число');
		await vi.advanceTimersByTimeAsync(2000);
		expect(save).not.toHaveBeenCalled();
		editor.leave('master_percent');
		expect(editor.fieldError('master_percent')).toBeUndefined();
		expect(editor.draft('master_percent', 40)).toBe('40');
	});

	it('a wrong field does not hold back the right one saved with it', async () => {
		make();
		save
			.mockRejectedValueOnce(validation('ready_stale_days', 'out_of_range'))
			.mockImplementation(async (p) => ({ ...SERVER, ...p }) as AppSettings);
		editor.editNumber('ready_stale_days', '0');
		editor.edit('firm_name', 'Новое');
		await vi.advanceTimersByTimeAsync(700);
		expect(save).toHaveBeenNthCalledWith(2, { firm_name: 'Новое' });
		expect(editor.fieldError('ready_stale_days')).toBe('От 1 до 365');
		expect(editor.fieldError('firm_name')).toBeUndefined();
		expect(editor.pendingFields()).toEqual(['ready_stale_days']);
	});

	it('a mistake in a row of the list is said under its path, in words of the field', async () => {
		make();
		const row: FirmLink = { id: 'telegram', name: 'Telegram', url: 't.me/example', enabled: true };
		const list = [row];
		save.mockRejectedValueOnce(validation('firm_links.0.url', 'not_a_link'));
		editor.edit('firm_links', list);
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldError('firm_links.0.url')).toBe('Нужна ссылка целиком, с https://');
		expect(save).toHaveBeenCalledTimes(1);
		save.mockRejectedValueOnce(validation('firm_links.0.url', 'too_long'));
		editor.edit('firm_links', [{ ...row, url: 'https://' + 'a'.repeat(500) }]);
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldError('firm_links.0.url')).toBe('Не длиннее 500 знаков');
		save.mockRejectedValueOnce(validation('firm_links.0.name', 'duplicate'));
		editor.edit('firm_links', [{ ...row, name: 'MAX' }]);
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldError('firm_links.0.name')).toBe('Такое название уже есть');
		// An edit of the list clears the mistakes of its rows.
		editor.edit('firm_links', [{ ...row, name: 'Telegram' }]);
		expect(editor.fieldError('firm_links.0.name')).toBeUndefined();
	});

	it('a typed time zone is sent as it is: the server decides if it exists', async () => {
		make();
		save.mockRejectedValueOnce(validation('timezone', 'invalid'));
		editor.edit('timezone', 'Mars/Olympus');
		await vi.advanceTimersByTimeAsync(700);
		expect(save).toHaveBeenCalledWith({ timezone: 'Mars/Olympus' });
		expect(editor.fieldError('timezone')).toBe('Неизвестный часовой пояс');
	});
});

describe('createSettingsEditor: a typed time zone and the state of the screen', () => {
	it('a time zone typed by hand waits for Enter or leaving the field, not for a pause', async () => {
		make();
		editor.type('timezone', 'Europe/Mos');
		await vi.advanceTimersByTimeAsync(5000);
		expect(save).not.toHaveBeenCalled();
		expect(editor.value('timezone', 'Europe/Moscow')).toBe('Europe/Mos');
		editor.type('timezone', 'Europe/Minsk');
		editor.commitTyped('timezone');
		await vi.advanceTimersByTimeAsync(1);
		await editor.flush();
		expect(save).toHaveBeenCalledTimes(1);
		expect(save).toHaveBeenCalledWith({ timezone: 'Europe/Minsk' });
	});

	it('leaving a typed field that was not changed sends nothing', async () => {
		make();
		editor.commitTyped('timezone');
		await vi.advanceTimersByTimeAsync(2000);
		expect(save).not.toHaveBeenCalled();
	});

	it('errors only of fields: the state is «error» with no failure of the whole', async () => {
		make();
		save.mockRejectedValueOnce(validation('timezone', 'invalid'));
		editor.commit('timezone', 'Mars/Olympus');
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.error).toBeNull();
		expect(editor.state).toBe('error');
		expect(editor.fieldsFailed).toBe(true);
	});

	it('no failure of fields once the wrong value is corrected', async () => {
		make();
		save.mockRejectedValueOnce(validation('timezone', 'invalid'));
		editor.commit('timezone', 'Mars/Olympus');
		await vi.advanceTimersByTimeAsync(700);
		editor.commit('timezone', 'Europe/Moscow');
		await vi.advanceTimersByTimeAsync(700);
		expect(editor.fieldsFailed).toBe(false);
	});
});

describe('signing out', () => {
	it('не повторяет запрос без ошибочного поля после явного отказа от сохранения', async () => {
		make();
		const first = Promise.withResolvers<AppSettings>();
		save.mockReturnValueOnce(first.promise);
		editor.edit('firm_name', 'Старый сеанс');
		editor.commit('master_percent', 120);
		const settling = editor.flush();
		discardQueues();
		first.reject(validation('master_percent', 'out_of_range'));
		await settling;
		expect(save).toHaveBeenCalledOnce();
		expect(hasUnsaved()).toBe(false);
	});

	it('a settings edit in its pause goes before the token does', async () => {
		make();
		editor.edit('firm_name', 'Новое');
		expect(hasUnsaved()).toBe(true);
		await expect(settleQueues(1000)).resolves.toBe(true);
		expect(save).toHaveBeenCalledWith({ firm_name: 'Новое' });
		expect(hasUnsaved()).toBe(false);
	});

	it('a typed time zone not yet left goes too', async () => {
		make();
		editor.type('timezone', 'Europe/Moscow');
		expect(hasUnsaved()).toBe(true);
		await expect(settleQueues(1000)).resolves.toBe(true);
		expect(save).toHaveBeenCalledWith({ timezone: 'Europe/Moscow' });
	});

	it('a save that fails is asked about; «Выйти без сохранения» gives the edit up', async () => {
		make();
		save.mockRejectedValue(new ApiError(0, 'network', 'Нет связи', null));
		editor.edit('firm_name', 'Новое');
		await expect(settleQueues(1000)).resolves.toBe(false);
		discardQueues();
		expect(hasUnsaved()).toBe(false);
		expect(editor.value('firm_name', 'Сервис')).toBe('Сервис');
	});

	it('a disposed editor is no longer asked', async () => {
		make();
		editor.edit('firm_name', 'Новое');
		editor.dispose();
		expect(hasUnsaved()).toBe(false);
		make();
	});
});

describe('Договоры мастерской', () => {
	it('передаёт исходные HTML, пробелы, CRLF и оформление с начала ввода даже после фонового обновления', async () => {
		make();
		editor.edit('intake_terms', 'Первая редакция');
		server = { ...server, intake_terms: 'Из другого окна', intake_terms_formatted: true };
		editor.edit('intake_terms', '  Новая редакция  ');
		await vi.advanceTimersByTimeAsync(600);
		expect(save).toHaveBeenCalledWith({
			intake_terms: '  Новая редакция  ',
			intake_terms_guard: {
				expected: { text: SERVER.intake_terms, formatted: false },
				formatted: false
			}
		});
	});

	it('следующая правка до ответа опирается на подтверждённый текст, а не на фоновое чтение', async () => {
		make();
		const first = Promise.withResolvers<AppSettings>();
		save.mockReturnValueOnce(first.promise);
		editor.edit('issue_terms', 'Первая ');
		await vi.advanceTimersByTimeAsync(600);
		server = { ...server, issue_terms: 'Чужой текст' };
		editor.edit('issue_terms', 'Первая и вторая');
		first.resolve({ ...SERVER, issue_terms: 'Первая ' });
		expect(await editor.flush()).toBe(true);
		expect(save).toHaveBeenNthCalledWith(2, {
			issue_terms: 'Первая и вторая',
			issue_terms_guard: { expected: { text: 'Первая ', formatted: true }, formatted: true }
		});
	});

	it('при изменении одного оформления отправляет исходную строку даже после ввода с переносами textarea', async () => {
		make();
		editor.edit('intake_terms', SERVER.intake_terms.replace('\r\n', '\n'));
		editor.terms.intake.setFormatted(true);
		expect(await editor.flush()).toBe(true);
		expect(save).toHaveBeenCalledExactlyOnceWith({
			intake_terms: SERVER.intake_terms,
			intake_terms_guard: {
				expected: { text: SERVER.intake_terms, formatted: false },
				formatted: true
			}
		});
	});

	it('при конфликте читает договор напрямую, даже если справочники ещё не обновились', async () => {
		make();
		const reading = Promise.withResolvers<AppSettings>();
		save.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Условия изменены', null));
		getSettings.mockReturnValueOnce(reading.promise);
		editor.edit('intake_terms', 'Набрано');
		const done = editor.flush();
		await vi.advanceTimersByTimeAsync(0);
		editor.edit('intake_terms', 'Дополнено во время чтения');
		reading.resolve({ ...SERVER, intake_terms: 'Только что сохранено' });
		expect(await done).toBe(false);
		expect(editor.terms.intake.conflict?.text).toBe('Только что сохранено');
		expect(editor.terms.intake.text).toBe('Дополнено во время чтения');
		await vi.advanceTimersByTimeAsync(600);
		expect(save).toHaveBeenCalledOnce();
	});

	it('после выхода без сохранения запоздалое чтение не возвращает конфликт', async () => {
		make();
		const reading = Promise.withResolvers<AppSettings>();
		save.mockRejectedValueOnce(new ApiError(409, 'conflict', 'Условия изменены', null));
		getSettings.mockReturnValueOnce(reading.promise);
		editor.edit('intake_terms', 'Не сохранять');
		const done = editor.flush();
		await vi.advanceTimersByTimeAsync(0);
		discardQueues();
		reading.resolve({ ...SERVER, intake_terms: 'Новый текст' });
		await done;
		expect(hasUnsaved()).toBe(false);
		expect(editor.terms.intake.conflict).toBeNull();
	});

	it('после ошибки сети не принимает фоновый ответ как основание для повтора', async () => {
		make();
		const error = new ApiError(0, 'network', 'Нет связи', null);
		save.mockRejectedValueOnce(error);
		editor.edit('intake_terms', 'Не потерять');
		expect(await editor.flush()).toBe(false);
		expect(editor.error).toBe(error);
		server = { ...server, intake_terms: 'Из другого окна' };
		editor.retry();
		expect(await editor.flush()).toBe(true);
		expect(save).toHaveBeenLastCalledWith({
			intake_terms: 'Не потерять',
			intake_terms_guard: {
				expected: { text: SERVER.intake_terms, formatted: false },
				formatted: false
			}
		});
		expect(editor.terms.intake.text).toBe('Не потерять');
	});

	it.each(['mine', 'server'])(
		'оставляет конфликт только в своём договоре и разрешает его явно — %s',
		async (choice) => {
			make();
			const conflict = new ApiError(409, 'conflict', 'Условия изменены', null);
			save.mockImplementation(async (patch) => {
				if (patch.issue_terms && patch.issue_terms_guard?.expected.text !== 'Уже сохранено')
					throw conflict;
				return { ...server, ...patch };
			});
			getSettings.mockResolvedValueOnce({
				...server,
				issue_terms: 'Уже сохранено',
				issue_terms_formatted: false
			});
			editor.edit('issue_terms', 'Моя правка');
			editor.edit('firm_phone', '123');
			editor.edit('intake_terms', 'Другой договор');
			expect(await editor.flush()).toBe(false);
			expect(save).toHaveBeenCalledWith({ firm_phone: '123' });
			expect(save).toHaveBeenCalledWith({
				intake_terms: 'Другой договор',
				intake_terms_guard: {
					expected: { text: SERVER.intake_terms, formatted: false },
					formatted: false
				}
			});
			expect(editor.pendingFields()).toEqual(['issue_terms']);
			expect(editor.lastError).toBe(conflict);
			expect(editor.value('issue_terms', server.issue_terms)).toBe('Моя правка');
			const issue = editor.terms.issue;
			expect(issue.conflict).toEqual({ text: 'Уже сохранено', formatted: false });
			server = { ...server, issue_terms: 'Ещё одна правка' };
			editor.edit('issue_terms', 'Моя правка с дополнением');
			editor.retry();
			await vi.advanceTimersByTimeAsync(1200);
			expect(await editor.flush()).toBe(false);
			expect(save).toHaveBeenCalledTimes(3);
			if (choice === 'mine') {
				issue.saveMine();
				expect(await editor.flush()).toBe(true);
				expect(save).toHaveBeenLastCalledWith({
					issue_terms: 'Моя правка с дополнением',
					issue_terms_guard: {
						expected: { text: 'Уже сохранено', formatted: false },
						formatted: true
					}
				});
			} else {
				issue.acceptServer();
				expect(await editor.flush()).toBe(true);
				expect(save).toHaveBeenCalledTimes(3);
				expect(editor.value('issue_terms', server.issue_terms)).toBe('Уже сохранено');
				expect(issue.formatted).toBe(false);
			}
			expect(issue.conflict).toBeNull();
			expect(hasUnsaved()).toBe(false);
			expect(editor.lastError).toBeNull();
		}
	);

	it.each([false, true])(
		'после 422 повторяет телефон отдельно от договора, с проверкой исходного текста — %s',
		async (guarded) => {
			make();
			const guard = { expected: { text: 'Старый', formatted: true }, formatted: false };
			const patch = {
				firm_phone: '123',
				intake_terms: 'Новый',
				...(guarded ? { intake_terms_guard: guard } : {})
			};
			const error = validation('intake_terms', 'update_required');
			const send = vi.fn().mockRejectedValueOnce(error).mockResolvedValueOnce(undefined);
			const queue = { pending: patch, discard: vi.fn() };
			await expect(
				saveWithoutRejected<SettingsPatch>(patch, {
					queue,
					send,
					dropRejected: false,
					rejected: () => ['intake_terms'],
					together: termsFields
				})
			).rejects.toBe(error);
			expect(send).toHaveBeenNthCalledWith(2, { firm_phone: '123' });
			expect(queue.discard).toHaveBeenCalledExactlyOnceWith('firm_phone');
		}
	);
});

describe('Договоры при смене прав', () => {
	// Отложенный ввод до ухода из поля исключает договоры и их проверки.
	type Protected = 'intake_terms' | 'issue_terms' | 'intake_terms_guard' | 'issue_terms_guard';
	type Delayed =
		Parameters<SettingsEditor['type']>[0] | Parameters<SettingsEditor['commitTyped']>[0];
	expectTypeOf<Extract<Delayed, Protected>>().toEqualTypeOf<never>();

	it('не повторяет отказанный договор без права, после его возврата сверяет исходную пару', async () => {
		let allowed = true;
		make(() => allowed);
		save.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Право отозвано', null));
		editor.edit('issue_terms', 'Черновик');
		expect(await editor.flush()).toBe(false);
		allowed = false;
		server = { ...server, issue_terms: 'Чужая правка' };
		editor.retry();
		expect(await editor.flush()).toBe(false);
		expect(await settleQueues(1000)).toBe(false);
		expect(save).toHaveBeenCalledTimes(1);
		expect(editor.terms.issue.text).toBe('Черновик');
		expect(editor.terms.issue.error?.status).toBe(403);
		allowed = true;
		editor.retry();
		expect(await editor.flush()).toBe(true);
		expect(save).toHaveBeenLastCalledWith({
			issue_terms: 'Черновик',
			issue_terms_guard: { expected: { text: 'Выдача', formatted: true }, formatted: true }
		});
	});

	it('проверяет право ещё раз по таймеру и даёт явно отказаться от набранного', async () => {
		let allowed = true;
		make(() => allowed);
		editor.edit('intake_terms', 'Не терять');
		allowed = false;
		await vi.advanceTimersByTimeAsync(600);
		expect(save).not.toHaveBeenCalled();
		expect(editor.terms.intake.text).toBe('Не терять');
		expect(editor.terms.intake.error?.status).toBe(403);
		expect(await editor.flush()).toBe(false);
		discardQueues();
		expect(hasUnsaved()).toBe(false);
		expect(editor.terms.intake.text).toBe(SERVER.intake_terms);
		expect(await editor.flush()).toBe(true);
		expect(editor.error).toBeNull();
		expect(save).not.toHaveBeenCalled();
	});
});

describe('Проверка права перед записью настроек', () => {
	it.each(['firm_phone', 'status_url'] as const)(
		'не отправляет %s при отзыве до таймера или blur и сохраняет локальное значение',
		async (field) => {
			let allowed = true;
			make(() => allowed);
			const value = field === 'firm_phone' ? '123' : 'https://service.example';
			if (field === 'firm_phone') editor.edit(field, value);
			else editor.type(field, value);
			allowed = false;
			if (field === 'firm_phone') await vi.advanceTimersByTimeAsync(600);
			else editor.commitTyped(field);
			expect(await editor.flush()).toBe(false);
			editor.retry();
			expect(await settleQueues(1000)).toBe(false);
			expect(save).not.toHaveBeenCalled();
			expect(editor.value(field, '')).toBe(value);
			expect(editor.pendingFields()).toEqual([field]);
			expect(editor.lastError?.status).toBe(403);
			editor.discard();
			expect(await editor.flush()).toBe(true);
			expect(save).not.toHaveBeenCalled();
			expect(editor.error).toBeNull();
		}
	);

	it.each(['firm_phone', 'status_url', 'intake_terms'] as const)(
		'не повторяет %s по устаревшему праву при отказе проверки, даже при явном retry',
		async (field) => {
			make();
			const value =
				field === 'firm_phone'
					? '123'
					: field === 'status_url'
						? 'https://service.example'
						: 'Договор';
			refreshAccess.mockRejectedValueOnce(new ApiError(0, 'network', 'Не удалось проверить', null));
			save.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Право отозвано', null));
			if (field === 'status_url') editor.type(field, value);
			else editor.edit(field, value);
			expect(await editor.flush()).toBe(false);
			editor.retry();
			expect(await editor.flush()).toBe(false);
			expect(await settleQueues(1000)).toBe(false);
			expect(save).toHaveBeenCalledTimes(1);
			expect(editor.value(field, '')).toBe(value);
			expect(editor.canEdit).toBe(false);
			expect(refreshAccess).toHaveBeenCalledTimes(1);
			await editor.checkAccess();
			expect(editor.canEdit).toBe(true);
			expect(await editor.flush()).toBe(false);
			expect(save).toHaveBeenCalledTimes(1);
			editor.retry();
			expect(await editor.flush()).toBe(true);
			expect(save).toHaveBeenCalledTimes(2);
			expect(save.mock.calls[1]).toEqual(save.mock.calls[0]);
		}
	);

	it.each(['firm_phone', 'intake_terms'] as const)(
		'таймер второй правки %s не отправляет черновик после 403 до нажатия «Повторить»',
		async (field) => {
			make();
			const first = Promise.withResolvers<AppSettings>();
			save.mockReturnValueOnce(first.promise);
			editor.edit(field, '123');
			const flushed = editor.flush();
			editor.edit(field, '1234');
			first.reject(new ApiError(403, 'forbidden', 'Право отозвано', null));
			expect(await flushed).toBe(false);
			await vi.advanceTimersByTimeAsync(600);
			expect(editor.canEdit).toBe(true);
			expect(save).toHaveBeenCalledTimes(1);
			expect(editor.value(field, '')).toBe('1234');
			expect(await editor.flush()).toBe(false);
			editor.retry();
			expect(await editor.flush()).toBe(true);
			expect(save).toHaveBeenCalledTimes(2);
			expect(save).toHaveBeenNthCalledWith(2, expect.objectContaining({ [field]: '1234' }));
		}
	);

	it('повтор после 403 отправляет последний отложенный адрес в одном PATCH без промежуточного flush', async () => {
		let allowed = true;
		make(() => allowed);
		const pending = Promise.withResolvers<AppSettings>();
		save.mockReturnValueOnce(pending.promise);
		refreshAccess.mockImplementationOnce(async () => {
			allowed = false;
		});
		editor.edit('firm_phone', '123');
		editor.type('status_url', 'https://first.example');
		editor.commitTyped('status_url');
		expect(save).toHaveBeenCalledExactlyOnceWith({
			firm_phone: '123',
			status_url: 'https://first.example'
		});
		editor.type('status_url', 'https://latest.example');
		pending.reject(new ApiError(403, 'forbidden', 'Право отозвано', null));
		await vi.advanceTimersByTimeAsync(0);
		expect(editor.canEdit).toBe(false);
		editor.commitTyped('status_url');
		expect(editor.value('status_url', '')).toBe('https://latest.example');
		allowed = true;
		await editor.checkAccess();
		expect(save).toHaveBeenCalledTimes(1);
		editor.retry();
		expect(save).toHaveBeenNthCalledWith(2, {
			firm_phone: '123',
			status_url: 'https://latest.example'
		});
		await vi.advanceTimersByTimeAsync(1000);
		expect(save).toHaveBeenCalledTimes(2);
		expect(editor.pendingFields()).toEqual([]);
		expect(editor.state).toBe('saved');
	});

	it('отзыв во время проверки полей исключает повтор остальной части PATCH', async () => {
		let allowed = true;
		make(() => allowed);
		const first = Promise.withResolvers<AppSettings>();
		save.mockReturnValueOnce(first.promise);
		editor.edit('firm_phone', '123');
		editor.edit('status_url', 'ошибка');
		const flushed = editor.flush();
		allowed = false;
		first.reject(validation('status_url', 'invalid'));
		expect(await flushed).toBe(false);
		expect(save).toHaveBeenCalledTimes(1);
		expect(editor.value('firm_phone', '')).toBe('123');
		expect(editor.value('status_url', '')).toBe('ошибка');
	});
});
