import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import {
	beginSupport,
	recordPhoneRoute,
	recordSupport,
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
