// @vitest-environment node
import { expect, it, vi } from 'vitest';
import * as client from '#lib/api/client.js';
import * as api from '#lib/api/diagnostics.js';
vi.mock('#lib/api/client.js', () => ({ request: vi.fn(), upload: vi.fn(), requestFile: vi.fn() }));

it('работает с квитанцией через общий клиент, отправляет сам файл и передаёт отмену всем чтениям', async () => {
	const signal = new AbortController().signal;
	const file = new File(['report'], 'test.mwdiag');
	await api.listDiagnostics({ order_id: 12, offset: 50 }, signal);
	await api.importDiagnostic(file, null, signal);
	await api.importDiagnostic(file, 12, signal);
	await api.diagnosticView(103, signal);
	await api.diagnosticTarget(103, null, signal);
	await api.diagnosticTarget(103, 12, signal);
	await api.diagnosticSeries(103, 0, signal);
	await api.compareDiagnostics(101, 103, 12, signal);
	await api.diagnosticOriginal(103, signal);
	await api.decideDiagnostic(103, { kind: 'reject', version: 7 });
	expect(vi.mocked(client.request).mock.calls).toEqual([
		['GET', '/diagnostics', { query: { order_id: 12, offset: 50 }, signal }],
		['GET', '/diagnostics/103', { signal }],
		['GET', '/diagnostics/103/target', { query: {}, signal }],
		['GET', '/diagnostics/103/target', { query: { order_id: 12 }, signal }],
		['GET', '/diagnostics/103/series', { query: { channel: 0 }, signal }],
		['GET', '/diagnostics/101/compare', { query: { order_id: 12, after: 103 }, signal }],
		['POST', '/diagnostics/103/decision', { body: { kind: 'reject', version: 7 } }]
	]);
	expect(vi.mocked(client.upload).mock.calls).toEqual([
		['/diagnostics/import', file, {}, 'POST', undefined, signal],
		['/diagnostics/import', file, { order_id: 12 }, 'POST', undefined, signal]
	]);
	expect(client.requestFile).toHaveBeenCalledWith('/diagnostics/103/original', { signal });
});
