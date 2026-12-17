import { beginFailure } from '#lib/support/journal.js';
import { ru } from '#lib/i18n/ru.js';

type FrameReader = (video: HTMLVideoElement) => string | null;

/** Декодер загружается только после разрешения камеры. Не запускаем два разбора кадра параллельно. */
export function readCamera(
	video: HTMLVideoElement,
	oncode: (code: string) => void,
	onerror: (message: string) => void,
	load: () => Promise<FrameReader> = async () => (await import('./decoder.js')).createDecoder(),
	ignore?: string
) {
	let stream: MediaStream | undefined;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let closed = false;

	function stop() {
		if (closed) return;
		closed = true;
		clearTimeout(timer);
		stream?.getTracks().forEach((track) => track.stop());
		video.srcObject = null;
	}

	const record = beginFailure('Камера сканера', 'phone');
	function fail(e: unknown) {
		if (closed) return;
		record(e);
		stop();
		onerror(
			e instanceof DOMException && e.name === 'NotAllowedError' ? ru.scan.denied : ru.scan.noCamera
		);
	}

	function read(decode: FrameReader) {
		if (closed) return;
		try {
			const code = video.readyState >= 2 && video.videoWidth > 0 ? decode(video) : null;
			if (code && code !== ignore) {
				stop();
				oncode(code);
				return;
			}
			timer = setTimeout(() => read(decode), 180);
		} catch (e) {
			fail(e);
		}
	}

	async function start() {
		const next = await navigator.mediaDevices.getUserMedia({
			video: {
				facingMode: { ideal: 'environment' },
				width: { ideal: 1280 },
				height: { ideal: 720 }
			},
			audio: false
		});
		if (closed) {
			next.getTracks().forEach((track) => track.stop());
			return;
		}
		stream = next;
		video.srcObject = next;
		read(await load());
	}
	void start().catch(fail);
	return stop;
}
