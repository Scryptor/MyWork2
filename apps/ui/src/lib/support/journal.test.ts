import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import {
	beginSupport,
	recordPhoneRoute,
	recordSupport,
	snapshot,
	supportReport,
	type SupportEvent
} from './journal.js';

afterEach(() => {
	resetSession();
	vi.useRealTimers();
});

it.each([false, true])(
	'отделяет итог службы VPS после разрыва SSH от ошибки рабочего места (%s)',
	(ok) => {
		const data = snapshot();
		const operation = 'a'.repeat(32);
		const trace = '1'.repeat(32);
		const common = { at: data.at, operation, section: 'vps' as const };
		const cause = { source: 'workstation', stage: 'publish', code: 'retry', resource: 'ssh' };
		const issue = { source: 'server', stage: 'proxy', code: 'stopped', resource: 'nginx' };
		data.entries = [
			{
				...common,
				id: trace + '-1',
				message: 'Результат службы',
				failed: !ok,
				commandResult: { trace, action: 'publish', ok, issue: ok ? undefined : issue }
			},
			{ ...common, id: 'e', message: 'Проверка · workstation · publish/retry · ssh', failed: true },
			{
				...common,
				id: 'h',
				message: 'Публикация прервана',
				failed: true,
				httpsResult: true,
				httpsContext: { action: 'publish', cause }
			},
			{
				...common,
				id: 'd',
				operation: 'b'.repeat(32),
				message: 'Другой запуск',
				failed: true,
				commandResult: {
					trace: '2'.repeat(32),
					action: 'publish',
					ok: false,
					issue: { ...issue, resource: 'foreign' }
				}
			}
		];
		const top = supportReport('vps', 'history', undefined, data, undefined, undefined, {
			operation
		}).text.split('\n\n')[0]!;
		expect(top).toContain('publish/retry');
		expect(top).toContain('Ответ службы VPS · publish · ' + trace);
		expect(top).toContain(ok ? 'выполнено' : 'server · proxy/stopped · nginx');
		expect(top).not.toContain('foreign');
		expect(top).not.toContain('Первичная причина');
	}
);

it('показывает успешный повтор при запуске и оставляет первый отказ в полном тексте', () => {
	const data = snapshot();
	const operation = '4'.repeat(32);
	const common = { at: data.at, operation, section: 'vps' as const, failed: false };
	data.entries = [
		{
			...common,
			id: 'f',
			message: 'Попытка 1 · сброс соединения',
			failed: true,
			recoveredBy: 'ok'
		},
		{ ...common, id: 'ok', message: 'Попытка 2 · HTTP 401, ожидался 401', succeeded: true },
		{ ...common, id: 'end', message: 'Перенос завершён' },
		{
			...common,
			id: 'https',
			operation: 'a'.repeat(32),
			message: 'Публикация подтверждена',
			httpsResult: true,
			httpsContext: { action: 'publish', previous: operation }
		}
	];
	const report = () => supportReport('all', 'history', undefined, data).text;
	const top = () => report().split('\n\n')[0]!;
	expect(top()).toMatch(/Повторная проверка прошла.*Попытка 2/);
	expect(top()).not.toMatch(/Первичная причина|Последняя проблема/);
	expect(report()).toContain('Ошибка · Попытка 1 · сброс соединения');
	data.entries.splice(1, 1);
	expect(top()).toMatch(/Первичная причина.*сброс соединения/);
});

it('показывает последнее состояние HTTPS даже при ошибке другой операции, не связывая их', () => {
	const data = snapshot();
	const common = { at: data.at, section: 'vps' as const };
	const publish = 'a'.repeat(32);
	data.entries = [
		{
			...common,
			id: 'fail',
			operation: 'b'.repeat(32),
			message: 'Ранняя проверка SSH',
			failed: true
		},
		{
			...common,
			id: 'ok',
			operation: publish,
			message: 'Публикация подтверждена',
			failed: false,
			httpsResult: true,
			httpsContext: { action: 'publish' }
		}
	];
	const top = () => supportReport('all', 'history', undefined, data).text.split('\n\n')[0]!;
	expect(top()).toContain('Последняя проверка HTTPS · ' + publish + ' · Публикация подтверждена');
	expect(top()).toContain('Ранняя проверка SSH');
	expect(top()).not.toContain('Предыдущая попытка');
	data.entries.push({
		...common,
		id: 'app',
		operation: 'update',
		section: 'app',
		failed: true,
		message: 'Сбой обновления'
	});
	expect(top()).toContain('Последняя проверка HTTPS · ' + publish + ' · Публикация подтверждена');
	expect(top()).toContain('Сбой обновления');
});

it('связывает повтор установки с проверкой и отличает успешный этап от текста команды', () => {
	const data = snapshot();
	const common = { at: data.at, section: 'vps' as const, failed: false };
	const first = '1'.repeat(32),
		retry = '2'.repeat(32),
		check = '3'.repeat(32);
	data.entries = [
		{ ...common, id: 'a', operation: first, message: 'Установка прервана', failed: true },
		{ ...common, id: 'b', operation: retry, message: 'Повтор установки', previousOperation: first },
		{ ...common, id: 'c', operation: retry, message: 'TCP · подключено', succeeded: true },
		{ ...common, id: 'd', operation: retry, message: 'stdout · HTTP 200', succeeded: false },
		{ ...common, id: 'e', operation: retry, message: 'TLS · сертификат не принят', failed: true },
		{
			...common,
			id: 'f',
			operation: check,
			message: 'Итог',
			httpsResult: true,
			httpsContext: { action: 'diagnose', previous: retry }
		}
	];
	const top = supportReport('all', 'history', undefined, data).text.split('Все разделы')[0]!;
	expect(top).toContain('Попытка · ' + check);
	expect(top).toContain('Предыдущая попытка · ' + retry);
	expect(top).toContain('Предыдущая попытка · ' + first);
	expect(top).toMatch(/Последний успешный шаг.*TCP · подключено/);
	expect(top).not.toMatch(/Последний успешный шаг.*HTTP 200/);
});

it('в отчёт о подключении попадают назначение, протокол, адрес и порт', () => {
	recordPhoneRoute(true, 'https://workshop.example');
	recordPhoneRoute(false, 'http://192.168.0.10:8080');
	for (const origin of [
		'file:///secret',
		'http://name:secret@test:9876/token#code',
		'bad',
		'https://shop.example:65536',
		'http://test:0'
	])
		recordPhoneRoute(true, origin);
	const report = supportReport('phone').text;
	expect(report).toContain('Вход · HTTPS · порт 443');
	expect(report).toContain('Съёмка · HTTP · порт 8080');
	expect(report.match(/ · порт /g)).toHaveLength(2);
	expect(report).toContain('192.168.0.10');
	expect(report).toContain('workshop.example');
	expect(report).not.toMatch(/secret|9876|token|name|code/);
});

it('по умолчанию показывает всю историю за неделю, короткий период доступен отдельно', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date(2026, 11, 14, 19, 9, 10));
	recordSupport('qrIssued');
	vi.advanceTimersByTime(15 * 60_000);
	expect(supportReport().text).toContain('19:09:10');
	vi.advanceTimersByTime(1);
	recordSupport('qrExpired');
	const report = supportReport();
	expect(report.text).toContain('Срок действия QR-кода истёк');
	expect(report.text).toContain('19:09:10');
	expect(supportReport('all', 'recent').text).not.toContain('19:09:10');
	expect(report.name).toBe('MyWork-2026-12-14-1924.txt');
	expect(supportReport('phone', 'session').text).toContain('19:09:10');
	vi.advanceTimersByTime(7 * 24 * 60 * 60_000);
	expect(supportReport('all', 'session').text).not.toContain('19:09:10');
});

it('хранит больше 300 событий и позволяет выбрать раздел', () => {
	recordSupport('qrIssued');
	for (let i = 0; i < 299; i++) recordSupport('networkOpen');
	recordSupport('vpsOpen');
	const all = supportReport().text;
	expect(all.match(/Открыты настройки сети/g)).toHaveLength(299);
	expect(all).toContain('Открыта настройка своего сервера');
	expect(all).toContain('Показан QR-код');
	expect(supportReport('network').text).not.toContain('Открыта настройка своего сервера');
	expect(supportReport('vps').text).not.toContain('Открыты настройки сети');
	expect(supportReport('phone').text).toContain('Показан QR-код');
});

it('отбрасывает неизвестные события, строковые статусы и произвольный текст в номере версии', () => {
	for (const attempted of ['__proto__', 'constructor', 'https://secret', { code: 'secret' }]) {
		recordSupport(attempted as SupportEvent);
	}
	beginSupport()('networkOpen', 'secret' as unknown as number);
	const valid = supportReport('all', 'recent', '0.1.7-beta.1').text;
	expect(valid).toContain('0.1.7-beta.1');
	expect(valid).not.toMatch(/secret|proto|constructor/);
	for (const injection of ['0.1.7-secret', '1.2.3\nsecret', '1.2.3+secret', '123456.2.3']) {
		expect(supportReport('all', 'recent', injection).text).not.toContain(injection);
	}
});

it('при смене сеанса очищает события и игнорирует запоздалое завершение операции', () => {
	const finish = beginSupport();
	recordSupport('networkOpen');
	resetSession();
	finish('pairFailed');
	expect(supportReport('all', 'session').text).toContain('Нет событий');
});

it('сохраняет исходный текст, хеши, имена и коды без подмен', async () => {
	const { trace } = await import('./journal.js');
	const facts =
		'Сотрудник Иван · /tmp/Заказы/123-456.pdf · tokenizer=123-456\n' +
		'code=123456 · token=неизвестная лексема · SHA-256 ' +
		'ab'.repeat(32) +
		'\nпароль не задан · ticket: заказ #123 · https://user@shop.example/a#раздел';
	trace('api', facts, true);
	expect(snapshot().entries.at(-1)?.message).toBe(facts);
	expect(supportReport().text).toContain(facts);
});

it('в отчёте выбранной попытки остаются перенос, первичная причина и отдельный результат отката', async () => {
	const { trace } = await import('./journal.js');
	const operation = '1'.repeat(32);
	trace('vps', 'Перенос завершён', false, operation);
	trace('vps', 'Connection refused · token=ошибка синтаксиса · MW1.test', true, operation);
	trace('vps', 'Откат HTTPS · server · rollback/failed · nginx.service', true, operation);
	trace('vps', 'publish_failed', true, operation);
	trace('vps', 'Ошибка подписи · предыдущая попытка ' + operation, true, '2'.repeat(32));
	const report = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation
	});
	expect(report.text).toContain('Connection refused');
	expect(report.text).toContain('Перенос завершён');
	expect(report.text.split('\n\n')[0]).toMatch(/Первичная причина.*Connection refused/);
	expect(report.text.split('\n\n')[0]).toMatch(/Откат HTTPS.*rollback\/failed/);
	expect(report.text).toContain('token=ошибка синтаксиса · MW1.test');
	expect(report.text).not.toContain('Ошибка подписи');
});

it('после утраты точной записи не выдаёт пробную ошибку за причину отказа', async () => {
	const { trace } = await import('./journal.js');
	const operation = '4'.repeat(32);
	trace('vps', 'Connection refused', true, operation);
	trace('vps', 'Откат публикации HTTPS завершён', false, operation);
	trace('vps', 'publish_failed', true, operation);
	const report = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation,
		cause: { stage: 'tcp', code: 'timeout', source: 'workstation' }
	});
	expect(report.text.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/);
	expect(report.text.split('\n\n')[0]).toContain('Откат публикации HTTPS завершён');
	expect(report.text.split('\n\n')[0]).not.toContain('Connection refused');
});

it('при неполной истории не считает успешный ответ команды итогом проверки HTTPS', async () => {
	const { trace } = await import('./journal.js');
	const operation = '5'.repeat(32);
	trace('vps', 'Доступ коллег 55555555 · выполнено · 103 мс', false, operation);
	const { text } = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation,
		cause: { stage: 'tcp', code: 'timeout', source: 'workstation' }
	});
	const header = text.split('\n\n')[0];
	expect(header).toMatch(/tcp\/timeout.*Подробная запись недоступна/);
	expect(header).not.toMatch(/выполнено|Итог проверки HTTPS|pending/);
	expect(text).toContain('выполнено · 103 мс');
});

it('не связывает пробный отказ TCP с неудачным итогом HTTPS без подтверждённой причины', () => {
	const operation = '6'.repeat(32);
	const data = snapshot();
	const entry = { operation, at: data.at, section: 'vps' as const, failed: true };
	data.entries.push(
		{ ...entry, id: '1', message: 'Проверка · workstation · tcp/timeout · 192.0.2.7:8443' },
		{
			...entry,
			id: '2',
			message: 'HTTPS с рабочего места unchecked · HTTPS на сервере failed',
			httpsResult: true
		}
	);
	const { text } = supportReport('vps', 'failure', undefined, data, undefined, undefined, {
		operation
	});
	const [header, history] = text.split('\n\n');
	expect(header).toMatch(/Итог проверки HTTPS.*HTTPS на сервере failed/);
	expect(header).not.toMatch(/Первичная причина|tcp\/timeout/);
	expect(history).toContain('tcp/timeout');
});

it('при неудачном итоге HTTPS сохраняет точную причину и отмечает утрату подробностей', () => {
	const operation = '7'.repeat(32);
	const cause = { source: 'server', stage: 'certificate', code: 'expired' };
	const data = snapshot();
	const entry = { operation, at: data.at, section: 'vps' as const, failed: true };
	data.entries.push(
		{ ...entry, id: '1', message: 'Проверка · workstation · tcp/timeout · 192.0.2.7:8443' },
		{ ...entry, id: '2', message: 'Проверка · server · certificate/expired · server.crt' },
		{ ...entry, id: '3', message: 'HTTPS на сервере failed', httpsResult: true }
	);
	const header = () =>
		supportReport('vps', 'failure', undefined, data, undefined, undefined, {
			operation,
			cause
		}).text.split('\n\n')[0];
	expect(header()).toMatch(/Первичная причина.*certificate\/expired.*server\.crt/);
	data.entries.splice(1, 1);
	expect(header()).toMatch(/Первичная причина.*certificate\/expired.*Подробная запись недоступна/);
	expect(header()).not.toMatch(/tcp\/timeout|server\.crt/);
});

it('по номеру предыдущей попытки берёт подтверждённую причину вместо пробного отказа TCP', async () => {
	const { trace } = await import('./journal.js');
	const operation = '3'.repeat(32);
	trace('vps', 'Connection refused', true, operation);
	trace('vps', 'Проверка · workstation · tcp/timeout · 192.0.2.12:8443', true, operation);
	trace('vps', 'publish_failed', true, operation);
	const report = supportReport('vps', 'failure', undefined, undefined, undefined, undefined, {
		operation
	});
	expect(report.text.split('\n\n')[0]).toMatch(/Первичная причина.*tcp\/timeout/);
	expect(report.text).toContain('Connection refused');
});

it('успешный осмотр по SSH сохраняет отказ публикации, пояснение пропуска и историю остальных разделов', () => {
	const previous = '1'.repeat(32);
	const current = '2'.repeat(32);
	const data = snapshot();
	const common = { section: 'vps' as const, at: data.at, failed: false };
	const publish = { ...common, operation: previous };
	const check = { ...common, operation: current };
	const cause = { source: 'workstation', stage: 'tcp', code: 'timeout' };
	data.entries.push(
		{ ...common, id: '0', section: 'app', operation: 'order', message: 'Заказ 73 сохранён' },
		{ ...publish, id: '1', message: 'nginx -t · код выхода 0' },
		{
			...publish,
			id: '2',
			message: 'Проверка · workstation · tcp/timeout · 192.0.2.10:8443',
			failed: true
		},
		{ ...publish, id: '3', message: 'Откат публикации HTTPS завершён' },
		{
			...publish,
			id: '4',
			message: 'Маршрут SSH · HTTPS с рабочего места failed · откат ok',
			failed: true,
			httpsResult: true,
			httpsContext: { action: 'publish', cause }
		},
		{
			...check,
			id: '5',
			message: 'ufw status · код выхода 0\nstdout · Status: active\n8443/tcp ALLOW 192.0.2.0/24'
		},
		{ ...check, id: '6', message: 'HTTPS с рабочего места не проверялся · публикация выключена' },
		{
			...check,
			id: '7',
			message: 'Маршрут SSH · HTTPS с рабочего места unchecked · публикация off',
			httpsResult: true,
			httpsContext: { action: 'diagnose', previous }
		},
		{ ...common, operation: 'unrelated', id: '8', message: 'Ошибка другой операции', failed: true }
	);
	const { text, selected } = supportReport(
		'all',
		'history',
		undefined,
		data,
		undefined,
		undefined,
		{ operation: current }
	);
	const heading = text.split('\n\n')[0]!;
	expect(heading).toContain('Попытка · ' + current);
	expect(heading).toContain('Предыдущая попытка · ' + previous);
	expect(heading).toMatch(/Первичная причина.*tcp\/timeout.*192.0.2.10/);
	expect(heading).toMatch(/Последний успешный шаг.*nginx -t/);
	expect(heading).toContain('Откат публикации HTTPS завершён');
	expect(heading).toContain('публикация выключена');
	expect(heading).not.toContain('Ошибка другой операции');
	expect(text).toContain('Заказ 73 сохранён');
	expect(text).toContain('8443/tcp ALLOW 192.0.2.0/24');
	expect(text).toContain('Ошибка другой операции');
	expect(selected).toHaveLength(9);
	const general = supportReport('all', 'history', undefined, {
		...data,
		entries: data.entries.slice(0, -1)
	});
	const top = general.text.split('\n\n')[0]!;
	expect(top).toContain('Попытка · ' + current);
	expect(top).toContain('Предыдущая попытка · ' + previous);
	expect(top).toContain('публикация выключена');
	expect(top).toMatch(/Первичная причина.*tcp\/timeout/);
	const narrowed = supportReport('vps', 'failure', undefined, data, undefined, undefined, {
		operation: current
	});
	expect(narrowed.selected.map((e) => e.id)).toEqual(['5', '6', '7']);
	expect(narrowed.text).not.toMatch(/Заказ 73|nginx -t/);
});

it('показывает нехватку данных предыдущей попытки и завершает обход циклических ссылок', () => {
	const current = '3'.repeat(32);
	const previous = '4'.repeat(32);
	const data = snapshot();
	const common = {
		section: 'vps' as const,
		at: data.at,
		failed: false,
		httpsResult: true,
		message: 'Осмотр'
	};
	data.entries.push({
		...common,
		id: '1',
		operation: current,
		httpsContext: { action: 'diagnose', previous }
	});
	const report = () =>
		supportReport('all', 'history', undefined, data, undefined, undefined, { operation: current })
			.text;
	expect(report()).toContain('История этой попытки недоступна');
	data.entries.push({
		...common,
		id: '2',
		operation: previous,
		httpsContext: { action: 'diagnose', previous: current }
	});
	expect(report().match(/Предыдущая попытка ·/g)).toHaveLength(1);
});

it('в общем отчёте пробный отказ из успешно завершённой проверки не становится последней проблемой', () => {
	const data = snapshot();
	const operation = '4'.repeat(32);
	const common = { section: 'vps' as const, at: data.at, operation };
	data.entries.push(
		{ ...common, id: 'a', message: 'Пробный TCP', failed: true },
		{ ...common, id: 'b', message: 'Маршрут HTTPS', failed: false, httpsResult: true }
	);
	const report = supportReport('all', 'history', undefined, data).text;
	expect(report.split('\n\n')[0]).not.toMatch(/Последняя проблема|Пробный TCP/);
	expect(report).toContain('Пробный TCP');
});

it('отличает проверку ресурса от отката с тем же кодом и начало запроса от его успеха', () => {
	const data = snapshot();
	const operation = '5'.repeat(32);
	const resource = '192.0.2.17:8443';
	const cause = { source: 'server', stage: 'tls', code: 'timeout', resource, actual: '5000 мс' };
	const common = { section: 'vps' as const, at: data.at, operation, failed: true };
	data.entries.push(
		{ ...common, id: 'a', message: 'SSH · мастерская подтверждена', failed: false },
		{
			...common,
			id: 'b',
			message: 'HTTPS с рабочего места · ' + resource + ' · /api/v1/server-info',
			failed: false
		},
		{
			...common,
			id: 'c',
			message: 'Проверка · server · tls/timeout · ' + resource + ' · получено 5000 мс'
		},
		{ ...common, id: 'd', message: 'Откат HTTPS · server · tls/timeout · nginx.service' },
		{
			...common,
			id: 'e',
			message: 'Проверка HTTPS не удалась',
			httpsResult: true,
			httpsContext: { action: 'publish', cause }
		}
	);
	const top = () =>
		supportReport('vps', 'history', undefined, data, undefined, undefined, {
			operation
		}).text.split('\n\n')[0]!;
	expect(top()).toMatch(/Первичная причина.*192\.0\.2\.17:8443/);
	expect(top()).toMatch(/Последний успешный шаг.*мастерская подтверждена/);
	expect(top()).toContain('Откат HTTPS · server · tls/timeout · nginx.service');
	data.entries.splice(2, 1);
	expect(top()).toMatch(
		/Первичная причина.*192\.0\.2\.17:8443.*5000 мс.*Подробная запись недоступна/
	);
	expect(top()).not.toMatch(/Первичная причина.*nginx/);
});

it.each(['ok', 'failed'])(
	'не выносит предварительный пропуск в итог после проверки HTTPS с результатом %s',
	(result) => {
		const data = snapshot();
		const operation = '1'.repeat(32);
		const common = { operation, at: data.at, failed: false, section: 'vps' as const };
		const skip = 'HTTPS с рабочего места не проверялся · публикация выключена';
		data.entries.push(
			{ ...common, id: '1', message: skip },
			{
				...common,
				id: '2',
				message: 'HTTPS с рабочего места · 192.0.2.10:8443 · /api/v1/server-info'
			},
			{
				...common,
				id: '3',
				failed: result === 'failed',
				message: 'Маршрут SSH · HTTPS с рабочего места ' + result + ' · публикация pending',
				httpsResult: true,
				httpsContext: { action: 'publish' }
			}
		);
		const [header, full] = supportReport('vps', 'history', undefined, data, undefined, undefined, {
			operation
		}).text.split('\n\n');
		expect(header).not.toContain(skip);
		expect(full).toContain(skip);
		expect(header).toContain('с рабочего места ' + result);
	}
);

it('находит успех перед ошибкой, даже когда после отката успешно завершилась служебная команда', () => {
	const data = snapshot();
	const operation = '2'.repeat(32);
	const common = { operation, at: data.at, section: 'vps' as const };
	const cause = { source: 'server', stage: 'proxy', code: 'reload', resource: 'nginx.service' };
	for (const [i, [failed, message]] of (
		[
			[false, 'nginx -t · код выхода 0'],
			[true, 'systemctl reload nginx.service · код выхода 1'],
			[false, 'Начат откат публикации HTTPS'],
			[false, 'systemctl reload nginx.service · код выхода 0'],
			[false, 'Откат публикации HTTPS завершён'],
			[false, 'systemd-run --quiet --wait --pipe · код выхода 0'],
			[true, 'publish · server · proxy/reload · nginx.service'],
			[true, 'Проверка · server · proxy/reload · nginx.service']
		] as const
	).entries())
		data.entries.push({
			...common,
			id: String(i),
			failed,
			message: 'Доступ коллег · publish · ' + message
		});
	data.entries.push({
		...common,
		id: 'h',
		failed: true,
		message: 'Маршрут SSH · откат ok',
		httpsResult: true,
		httpsContext: { action: 'publish', cause }
	});
	const top = () =>
		supportReport('vps', 'history', undefined, data, undefined, undefined, {
			operation
		}).text.split('\n\n')[0]!;
	expect(top()).toMatch(/Последний успешный шаг.*nginx -t/);
	expect(top()).toContain('Откат публикации HTTPS завершён');
	data.entries.splice(2, 3);
	expect(top()).toMatch(/Последний успешный шаг.*nginx -t/);
});

it('в заголовке хранит причину выбранной попытки из другого раздела без добавления её событий', async () => {
	const { trace } = await import('./journal.js');
	const operation = 'b'.repeat(32);
	trace('vps', 'Connection refused', true, operation);
	trace('api', 'Сервер ответил');
	const [header, events] = supportReport(
		'api',
		'history',
		undefined,
		undefined,
		undefined,
		undefined,
		{ operation }
	).text.split('\n\n');
	expect(header).toMatch(/Первичная причина.*Connection refused/);
	expect(events).toContain('Сервер ответил');
	expect(events).not.toContain('Connection refused');
});
