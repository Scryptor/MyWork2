import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';
import html from '../../app.html?raw';

it('запускает MyWork на заказах без ссылки приглашения и с иконками для домашнего экрана', () => {
	const page = new DOMParser().parseFromString(html, 'text/html');
	expect(page.querySelector('link[rel=manifest]')?.getAttribute('href')).toBe(
		'/manifest.webmanifest'
	);
	const manifest = JSON.parse(readFileSync('static/manifest.webmanifest', 'utf8'));
	expect(manifest).toMatchObject({
		name: 'MyWork',
		short_name: 'MyWork',
		lang: 'ru',
		scope: '/',
		start_url: '/orders',
		display: 'standalone'
	});
	for (const size of [192, 512]) {
		const icon = manifest.icons.find((v: { sizes: string }) => v.sizes === size + 'x' + size);
		expect(icon.type).toBe('image/png');
		const image = readFileSync('static' + icon.src);
		expect([image.readUInt32BE(16), image.readUInt32BE(20)]).toEqual([size, size]);
	}
	expect(page.querySelector('link[rel=apple-touch-icon]')?.getAttribute('href')).toBe(
		'/mywork-192.png'
	);
});
