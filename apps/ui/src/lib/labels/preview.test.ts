import { afterEach, expect, it, vi } from 'vitest';
import type { LabelPreview } from '$api/LabelPreview';
import type { LabelRequest } from '$api/LabelRequest';
import { resetSession } from '#lib/app/session-reset.js';
import * as api from '#lib/api/labels.js';
import { Preview } from './preview.svelte.js';

const request = {
	printer: { id: 1, version: 1 },
	profile: {},
	copies: 1,
	source: { kind: 'form', spec: { template: 'text', version: 1, values: { text: 'A' } } }
} as unknown as LabelRequest;
const view: LabelPreview = {
	token: 'one',
	copies: 1,
	index: 0,
	width: 200,
	height: 100,
	total: 2,
	png: 'img',
	warnings: [],
	blockers: [],
	title: 'Текст',
	codes: []
};
afterEach(() => {
	vi.restoreAllMocks();
	resetSession();
});
it('старое превью и ответ после выхода не возвращают доступ к печати', async () => {
	const old = Promise.withResolvers<LabelPreview>();
	const fresh = Promise.withResolvers<LabelPreview>();
	const load = vi
		.spyOn(api, 'previewLabel')
		.mockReturnValueOnce(old.promise)
		.mockReturnValueOnce(fresh.promise)
		.mockResolvedValue(view);
	const p = new Preview();
	const one = p.load(request);
	const two = p.load({ ...request, copies: 2 });
	expect(load.mock.calls[0]![1]?.aborted).toBe(true);
	old.resolve(view);
	await one;
	expect(p.canPrint).toBe(false);
	fresh.resolve({ ...view, token: 'two', copies: 2 });
	await two;
	expect(p.canPrint).toBe(true);
	expect(p.page?.token).toBe('two');
	const page = Promise.withResolvers<LabelPreview>();
	vi.spyOn(api, 'labelPreviewPage').mockReturnValueOnce(page.promise);
	const loading = p.go(1);
	expect(p.canPrint).toBe(false);
	resetSession();
	page.resolve({ ...view, index: 1, token: 'two' });
	await loading;
	expect(p.page).toBeNull();
	expect(p.canPrint).toBe(false);
	p.dispose();
});

it('без устройства, при ошибке и после правки печать блокируется немедленно', async () => {
	vi.spyOn(api, 'previewLabel')
		.mockResolvedValueOnce(view)
		.mockResolvedValueOnce({ ...view, blockers: ['Слой 1'] })
		.mockResolvedValue(view);
	const p = new Preview();
	await p.load({ ...request, printer: null });
	expect(p.canPrint).toBe(false);
	await p.load(request);
	expect(p.canPrint).toBe(false);
	await p.load(request);
	expect(p.canPrint).toBe(true);
	p.invalidate();
	expect(p.canPrint).toBe(false);
	p.dispose();
});
