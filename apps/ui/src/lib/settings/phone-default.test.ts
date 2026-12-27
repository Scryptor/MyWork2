// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { PhoneDefault } from './phone-default.svelte.js';

afterEach(() => vi.unstubAllGlobals());

it('поздний ответ не меняет страну второй строки и старая версия снимает поддержку', async () => {
	const earlier = Promise.withResolvers<Response>();
	vi.stubGlobal(
		'fetch',
		vi
			.fn()
			.mockReturnValueOnce(earlier.promise)
			.mockResolvedValueOnce(Response.json({ phone_country: 'BY' }))
			.mockRejectedValueOnce(new TypeError('offline'))
			.mockResolvedValueOnce(Response.json({}))
	);
	const setting = new PhoneDefault(() => 'RU');
	expect(setting.country).toBe('RU');
	const first = setting.refresh(true);
	await setting.refresh();
	expect(setting.country).toBe('BY');
	earlier.resolve(Response.json({ phone_country: 'none' }));
	await first;
	expect(setting.country).toBe('BY');
	await setting.refresh();
	expect(setting.country).toBe('BY');
	await setting.refresh(true);
	expect(setting.country).toBeUndefined();
});
