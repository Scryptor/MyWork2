import type { LocalDateTime } from '#lib/format/date.js';
import { ru } from '#lib/i18n/ru.js';
import { isTauri } from '#lib/platform/tauri.js';

/** На сетевом HTTP браузер не предоставляет видеопоток даже при наличии камеры. */
export function canStreamVideo(): boolean {
	return (
		typeof navigator !== 'undefined' && typeof navigator.mediaDevices?.getUserMedia === 'function'
	);
}

/** На компьютере input с capture открывает выбор файлов, даже в узком окне. */
export function useSystemCamera(): boolean {
	if (isTauri() || typeof navigator === 'undefined' || canStreamVideo()) return false;
	// Safari на iPad может представляться настольным браузером Mac.
	return (
		/Android|iPhone|iPad|iPod/i.test(navigator.userAgent) ||
		(/Macintosh/i.test(navigator.userAgent) && navigator.maxTouchPoints > 1)
	);
}

/** What to tell a person whose camera did not start. */
export function cameraErrorText(e?: unknown): string {
	const name = typeof e === 'object' && e !== null && 'name' in e ? String(e.name) : '';
	if (name === 'NotAllowedError') return ru.camera.denied;
	if (!canStreamVideo()) {
		if (isTauri())
			return 'Камера недоступна. Проверьте доступ MyWork к камере в настройках системы или загрузите готовое фото.';
		if (globalThis.isSecureContext === false)
			return 'Камера недоступна по незащищённому соединению. Откройте страницу по HTTPS или загрузите готовое фото.';
		return ru.camera.unavailable;
	}
	if (name === 'NotFoundError' || name === 'OverconstrainedError') {
		return ru.camera.unavailable;
	}
	return ru.camera.failed;
}

const p2 = (n: number) => String(n).padStart(2, '0');

/** `camera-20260307-090501.jpg` */
export function cameraFileName(t: LocalDateTime): string {
	return `camera-${t.year}${p2(t.month)}${p2(t.day)}-${p2(t.hour)}${p2(t.minute)}${p2(t.second)}.jpg`;
}
