import { once } from 'node:events';
import { createServer, request } from 'node:http';
import type { AddressInfo } from 'node:net';
import { devices, type Browser, type Locator, type Page } from '@playwright/test';
import type { LanHttp } from '#lib/platform/network.js';
import {
	BinaryBitmap,
	DecodeHintType,
	HybridBinarizer,
	QRCodeReader,
	RGBLuminanceSource
} from '@zxing/library';

export type LanOptions = Omit<LanHttp, 'ip'>;

// У тестового сервера нет отдельного сетевого слушателя. Подставляем только
// ответ Tauri о его адресе. Вход, одноразовые коды, фото и WebSocket настоящие.
export async function emulateHost(page: Page, http?: LanOptions) {
	await page.evaluate((http) => {
		const ip = http ? '192.168.10.2' : '192.0.2.1';
		Object.defineProperty(window, '__TAURI_INTERNALS__', {
			configurable: true,
			value: {
				async invoke(name: string) {
					if (name !== 'network_status') throw new Error('Неожиданный вызов Tauri ' + name);
					return {
						mode: 'host',
						port: 8443,
						addresses: [ip + ':8443'],
						http: http ? { ip, ...http } : null,
						code: 'ABCD',
						discoverable: true
					};
				}
			}
		});
	}, http);
}

// Настоящий HTTP-адрес без привилегий localhost. WebKit при перехвате через route.fetch()
// теряет тело File. Пропускаем исходные байты через прокси только к тестовому mw-server.
export async function withLanPhone(
	browser: Browser,
	pc: Page,
	link: URL,
	use: (phone: Page) => Promise<void>
) {
	const { port, host } = new URL(pc.url());
	const proxy = createServer((incoming, outgoing) => {
		const url = new URL(incoming.url!, link.origin);
		if (url.origin !== link.origin || incoming.headers.host !== link.host) {
			outgoing.writeHead(403).end();
			return;
		}
		const upstream = request(
			{
				hostname: '127.0.0.1',
				port,
				path: url.pathname + url.search,
				method: incoming.method,
				headers: { ...incoming.headers, host }
			},
			(response) => {
				outgoing.writeHead(response.statusCode!, response.headers);
				response.pipe(outgoing);
			}
		);
		upstream.on('error', () => outgoing.destroy());
		incoming.pipe(upstream);
	});
	proxy.listen(0, '127.0.0.1');
	await once(proxy, 'listening');
	const address = proxy.address() as AddressInfo;
	let phone: Page | undefined;
	try {
		phone = await browser.newPage({
			userAgent:
				devices[browser.browserType().name() === 'webkit' ? 'iPhone 13' : 'Pixel 5']!.userAgent,
			viewport: { width: 360, height: 740 },
			hasTouch: true,
			proxy: { server: 'http://127.0.0.1:' + address.port, bypass: '127.0.0.1' }
		});
		// Подписка на заказы идёт напрямую на тот же сервер.
		await phone.addInitScript((host) => {
			window.WebSocket = class extends WebSocket {
				constructor(url: string | URL, protocols?: string | string[]) {
					const target = new URL(url);
					target.host = host;
					super(target, protocols);
				}
			};
		}, host);
		await phone.goto(link.href);
		await use(phone);
	} finally {
		proxy.close();
		await phone?.close();
	}
}

// Телефон видит только изображение на экране. Читаем QR из снимка, включая реальные цвета и поля.
export async function readLink(qr: Locator) {
	const image = await qr.screenshot({ animations: 'disabled' });
	const { pixels, width, height } = await qr.page().evaluate(async (png) => {
		const img = new Image();
		img.src = 'data:image/png;base64,' + png;
		await img.decode();
		const canvas = document.createElement('canvas');
		const width = (canvas.width = img.width);
		const height = (canvas.height = img.height);
		const ctx = canvas.getContext('2d')!;
		ctx.drawImage(img, 0, 0);
		const data = ctx.getImageData(0, 0, width, height).data;
		const pixels = Array.from({ length: width * height }, (_, i) => data[i * 4 + 1]!);
		return { pixels, width, height };
	}, image.toString('base64'));
	const source = new RGBLuminanceSource(Uint8ClampedArray.from(pixels), width, height);
	// Снимок уже вырезан по границам QR. При округлении ширины ячеек чистый растр
	// иногда не читается. Тогда ищем угловые метки на том же снимке, как у камеры.
	const hints = new Map([[DecodeHintType.PURE_BARCODE, true]]);
	const bitmap = new BinaryBitmap(new HybridBinarizer(source));
	const reader = new QRCodeReader();
	let decoded;
	try {
		decoded = reader.decode(bitmap, hints);
	} catch {
		decoded = reader.decode(bitmap);
	}
	return new URL(decoded.getText());
}
