// @vitest-environment node
import { afterEach, expect, it, vi } from 'vitest';
import { loadTemplateUsage } from './checklists.js';

afterEach(() => vi.unstubAllGlobals());

it('запрашивает историю для полной модели, не теряя пробелы, плюсы и другие знаки', async () => {
	const device = { device_type: 'Ноутбук', brand: 'Нова & Ко', model: '3+ 4' };
	const history = [{ id: 'fast', count: 4 }];
	const send = vi.fn<(url: string, init: RequestInit) => Promise<Response>>(async () =>
		Response.json(history)
	);
	vi.stubGlobal('fetch', send);
	const record = { ...device, serial: 'EXAMPLE-001' };
	expect(await loadTemplateUsage(record)).toEqual(history);
	const [path, init] = send.mock.calls[0]!;
	const url = new URL(path, 'http://localhost');
	expect(init.method).toBe('GET');
	expect(url.pathname).toBe('/api/v1/checklist-templates/usage');
	expect(Object.fromEntries(url.searchParams)).toEqual(device);
});
