import type { Page } from '@playwright/test';

export const copied = (page: Page) =>
	page.evaluate(() => document.documentElement.dataset.copiedText);
export async function captureClipboard(page: Page) {
	// Перехватываем только конечную запись. Системный буфер разработчика остаётся нетронутым.
	await page.addInitScript(() => {
		Object.defineProperty(navigator, 'clipboard', {
			value: {
				async writeText(text: string) {
					document.documentElement.dataset.copiedText = text;
				},
				async write(items: ClipboardItem[]) {
					const data = await items[0]!.getType('text/plain');
					document.documentElement.dataset.copiedText = await data.text();
				}
			},
			configurable: true
		});
	});
}
