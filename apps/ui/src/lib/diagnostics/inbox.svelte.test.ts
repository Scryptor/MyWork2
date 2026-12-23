import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import type { DiagnosticPage } from '$api/DiagnosticPage';
import { ApiError } from '#lib/api/client.js';
import { listDiagnostics } from '#lib/api/diagnostics.js';
import { app } from '#lib/app/context.svelte.js';
import { resetSession } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { receipt } from './examples.test-helper.js';
import { inbox, openDiagnostics, startInbox, POLL_MS } from './inbox.svelte.js';

vi.mock('#lib/api/diagnostics.js', () => ({ listDiagnostics: vi.fn() }));
const first: DiagnosticPage = {
	total: 1,
	items: [{ receipt: receipt(3), suggested_order_id: 1050, latest_revision: 1 }],
	waiting: []
};
const empty: DiagnosticPage = { items: [], total: 0, waiting: [] };
const list = vi.mocked(listDiagnostics);

beforeEach(() => {
	vi.useFakeTimers();
	list.mockReset().mockResolvedValue(first);
	vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
});
afterEach(() => {
	resetSession();
	vi.useRealTimers();
	vi.restoreAllMocks();
});

it('при входе восстанавливает ожидающий отчёт, открывает его только по нажатию и не повторяет извещение', async () => {
	const input = document.createElement('input');
	document.body.append(input);
	input.focus();
	const stop = startInbox();
	await tick();
	expect(inbox.total).toBe(1);
	expect(inbox.view).toBeNull();
	expect(document.activeElement).toBe(input);
	expect(toast.items).toHaveLength(1);
	const item = toast.items[0]!;
	expect(item.message).toBe('Получены данные диагностики по заказу № 1050');
	await item.action?.run();
	expect(inbox.view).toMatchObject({ orderId: null, reportId: 3 });
	inbox.close();
	await vi.advanceTimersByTimeAsync(POLL_MS);
	expect(toast.items).toHaveLength(0);
	list.mockResolvedValue(empty);
	window.dispatchEvent(new Event('focus'));
	await tick();
	expect(inbox.total).toBe(0);
	stop();
	input.remove();
	expect(inbox.active).toBe(false);
});

it('при скрытии приостанавливает опрос и возобновляет его с актуальными данными', async () => {
	const state = vi.spyOn(document, 'visibilityState', 'get');
	state.mockReturnValue('hidden');
	const stop = startInbox();
	await vi.advanceTimersByTimeAsync(POLL_MS * 4);
	expect(list).not.toHaveBeenCalled();
	state.mockReturnValue('visible');
	document.dispatchEvent(new Event('visibilitychange'));
	await tick();
	expect(list).toHaveBeenCalledTimes(1);
	expect(inbox.total).toBe(1);
	state.mockReturnValue('hidden');
	document.dispatchEvent(new Event('visibilitychange'));
	await vi.advanceTimersByTimeAsync(POLL_MS * 4);
	expect(list).toHaveBeenCalledTimes(1);
	stop();
});

it('запоздавшая очередь не меняет другой сеанс, кнопка старой подсказки больше не открывает окно', async () => {
	const stop = startInbox();
	await tick();
	const old = toast.items[0]!;
	let reply!: (v: DiagnosticPage) => void;
	list.mockReturnValueOnce(
		new Promise((done) => {
			reply = done;
		})
	);
	window.dispatchEvent(new Event('focus'));
	openDiagnostics(1050);
	const request = list.mock.calls.at(-1)![1]!;
	resetSession();
	expect(request.aborted).toBe(true);
	expect(inbox.view).toBeNull();
	expect(inbox.total).toBe(0);
	expect(inbox.active).toBe(false);
	list.mockResolvedValue(empty);
	const end = startInbox();
	stop();
	reply(first);
	await tick();
	await old.action?.run();
	expect(inbox.active).toBe(true);
	expect(inbox.view).toBeNull();
	expect(inbox.total).toBe(0);
	expect(toast.items).toHaveLength(0);
	end();
});

it('отзыв права закрывает окно и останавливает опрос, временный сбой допускает повтор', async () => {
	const refresh = vi.spyOn(app, 'refreshMe').mockResolvedValue();
	list.mockRejectedValueOnce(new ApiError(0, 'network', 'Не удалось подключиться', null));
	startInbox();
	await tick();
	expect(inbox.error).toContain('Не удалось подключиться');
	await inbox.refresh();
	expect(inbox.error).toBe('');
	expect(inbox.total).toBe(1);
	openDiagnostics();
	list.mockRejectedValueOnce(new ApiError(403, 'forbidden', 'Нет права', null));
	await inbox.refresh();
	expect(inbox.active).toBe(false);
	expect(inbox.view).toBeNull();
	expect(inbox.total).toBe(0);
	expect(refresh).toHaveBeenCalledTimes(1);
	const count = list.mock.calls.length;
	await vi.advanceTimersByTimeAsync(POLL_MS * 3);
	expect(list).toHaveBeenCalledTimes(count);
});
