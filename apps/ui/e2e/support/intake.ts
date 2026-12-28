import { test as base } from '@playwright/test';

// Только приёмка через форму. Предпросмотр иначе закрывает карточку заказа.
// Playwright открывает каждый origin хранилища при создании контекста.
// Подготавливаем только текущую мастерскую и только в сценариях без печати.
export const test = base.extend({
	storageState: async ({ baseURL }, use) => {
		if (!baseURL) throw new Error('Для приёмки нужен адрес тестовой мастерской');
		await use({
			cookies: [],
			origins: [
				{
					origin: new URL(baseURL).origin,
					localStorage: [
						{
							name: 'mw.print',
							value: JSON.stringify({ v: 1, onIntake: { act: false, sticker: false } })
						}
					]
				}
			]
		});
	}
});
