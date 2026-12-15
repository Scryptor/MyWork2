import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { cameraErrorText, cameraFileName, useSystemCamera } from './camera.js';

const err = (name: string) => new DOMException('x', name);

describe('системная съёмка без видеопотока', () => {
	afterEach(() => vi.unstubAllGlobals());

	it('не принимает компьютер с сенсорным экраном за телефон', () => {
		vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Windows NT 10.0)', maxTouchPoints: 10 });
		expect(useSystemCamera()).toBe(false);
	});

	it('распознаёт iPad с настольным профилем Safari и исключает программу для компьютера', () => {
		vi.stubGlobal('navigator', {
			userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X)',
			maxTouchPoints: 5
		});
		expect(useSystemCamera()).toBe(true);
		vi.stubGlobal('__TAURI_INTERNALS__', {});
		expect(useSystemCamera()).toBe(false);
	});
});

describe('cameraErrorText', () => {
	beforeEach(() => vi.stubGlobal('navigator', { mediaDevices: { getUserMedia: vi.fn() } }));
	afterEach(() => vi.unstubAllGlobals());
	it('says what to do for a denied camera', () => {
		expect(cameraErrorText(err('NotAllowedError'))).toBe(
			'Нет доступа к камере. Разрешите его в настройках системы или добавьте фото файлами'
		);
	});
	it('says the camera is unavailable when there is none', () => {
		const text = 'Камера недоступна — добавьте фото файлами';
		expect(cameraErrorText(err('NotFoundError'))).toBe(text);
		expect(cameraErrorText(err('OverconstrainedError'))).toBe(text);
		vi.stubGlobal('navigator', {});
		expect(cameraErrorText(new Error('boom'))).toBe(text);
	});
	it('объясняет недоступность видео на незащищённой странице', () => {
		vi.stubGlobal('navigator', {});
		vi.stubGlobal('isSecureContext', false);
		expect(cameraErrorText(new Error())).toMatch(/Камера недоступна.*HTTPS/);
	});
	it('в программе без getUserMedia подсказывает проверить разрешение системы', () => {
		vi.stubGlobal('navigator', { mediaDevices: {} });
		vi.stubGlobal('__TAURI_INTERNALS__', {});
		expect(cameraErrorText(new Error())).toMatch(/Камера недоступна.*MyWork.*настройках системы/);
	});
	it('has a general text for anything else', () => {
		expect(cameraErrorText(err('AbortError'))).toBe(
			'Камера не запустилась — добавьте фото файлами'
		);
		expect(cameraErrorText('x')).toBe('Камера не запустилась — добавьте фото файлами');
	});
});

describe('cameraFileName', () => {
	it('is camera-YYYYMMDD-HHMMSS.jpg in local time', () => {
		expect(cameraFileName({ year: 2026, month: 3, day: 7, hour: 9, minute: 5, second: 1 })).toBe(
			'camera-20260307-090501.jpg'
		);
	});
});
