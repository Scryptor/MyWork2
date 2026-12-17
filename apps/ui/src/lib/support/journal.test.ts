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

it('по умолчанию показывает последние 15 минут, за сеанс хранит не больше недели', () => {
	vi.useFakeTimers();
	vi.setSystemTime(new Date(2026, 11, 14, 19, 9, 10));
	recordSupport('qrIssued');
	vi.advanceTimersByTime(15 * 60_000);
	expect(supportReport().text).toContain('19:09:10');
	vi.advanceTimersByTime(1);
	recordSupport('qrExpired');
	const report = supportReport();
	expect(report.text).toContain('Срок действия QR-кода истёк');
	expect(report.text).not.toContain('19:09:10');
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

it('сохраняет диагностические коды и пути, удаляет только секреты', async () => {
	const { clean } = await import('./sanitize.js');
	const facts =
		'код выхода 7 · code: error · code=ECONNREFUSED · заказ #123 · foreign key constraint · /tmp/заказ #123.pdf';
	expect(clean(facts)).toBe(facts);
	expect(
		clean('api_key=hidden\n/pair#hidden\n/capture#hidden\nкод: 123456\ncode=123456')
	).not.toMatch(/hidden|123456/);
});

it('в отчёте выбранной попытки остаются перенос, первичная причина и отдельный результат отката', async () => {
	const { trace } = await import('./journal.js');
	const operation = '1'.repeat(32);
	trace('vps', 'Перенос завершён', false, operation);
	trace('vps', 'Connection refused · password=hidden · MW1.test', true, operation);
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
	expect(report.text).not.toMatch(/hidden|MW1\.test|Ошибка подписи/);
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
