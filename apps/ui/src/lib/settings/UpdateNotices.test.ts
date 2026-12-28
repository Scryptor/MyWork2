import { render, waitFor } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import { trackQueue } from '#lib/app/session-reset.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import { ru } from '#lib/i18n/ru.js';
import UpdateNotices from './UpdateNotices.svelte';
import { reloadForUpdate } from './page-version.js';

const state = vi.hoisted(() => ({
	desktop: false,
	status: null as { mode: 'local' | 'host' | 'client'; current: string } | null,
	updated: false,
	check: vi.fn(async () => true),
	notice: null as string | null,
	dismiss: vi.fn(),
	navigate: vi.fn<(path: string) => void>(),
	reconnect: vi.fn()
}));
vi.mock('$app/state', async () => {
	const { SvelteURL } = await import('svelte/reactivity');
	const url = new SvelteURL('http://localhost/orders');
	state.navigate.mockImplementation((path) => {
		url.pathname = path;
	});
	return {
		page: { url },
		updated: {
			get current() {
				return state.updated;
			},
			check: state.check
		}
	};
});
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => '/' + path }));
vi.mock('#lib/app/context.svelte.js', () => ({ app: { server: { version: '0.1.0' } } }));
vi.mock('#lib/platform/tauri.js', () => ({ isTauri: () => state.desktop }));
vi.mock('#lib/api/order-events.js', () => ({ onReconnect: state.reconnect }));
vi.mock('./updates.svelte.js', () => ({
	updates: {
		watch: () => () => {},
		get status() {
			return state.status;
		},
		get notice() {
			return state.notice;
		},
		dismissNotice: state.dismiss
	}
}));

afterEach(() => {
	vi.clearAllMocks();
	state.updated = state.desktop = false;
	state.status = null;
	state.notice = null;
	state.navigate('/orders');
	for (const item of toast.items) toast.dismiss(item.id);
});

it.each([
	['local', '0.0.1', false],
	['host', '0.0.1', false],
	['client', '0.1.0', false],
	['client', '0.0.1', true]
] as const)(
	'версия рабочего места %s %s, предупреждение нужно — %s',
	async (mode, current, warn) => {
		state.desktop = true;
		state.status = { mode, current };
		state.navigate('/settings/about');
		render(UpdateNotices);
		await tick();
		if (warn) {
			expect(toast.items).toHaveLength(1);
			expect(toast.items[0]?.message).toContain('Обновите MyWork на этом компьютере');
		} else {
			expect(toast.items).toHaveLength(0);
		}
	}
);

it('переход к клиентам сохраняет предложение, раздел «О программе» закрывает его', async () => {
	state.desktop = true;
	state.notice = '0.1.1';
	render(UpdateNotices);
	const id = toast.items[0]?.id;
	expect(id).toBeDefined();
	state.navigate('/clients');
	await tick();
	expect(state.dismiss).not.toHaveBeenCalled();
	expect(toast.items[0]?.id).toBe(id);
	state.navigate('/settings/about');
	await waitFor(() => expect(toast.items).toHaveLength(0));
});

it('в браузере предупреждает об обновлении и не теряет несохранённые правки', async () => {
	state.updated = true;
	const untrack = trackQueue({ unsaved: () => true, flush: async () => false, discard: vi.fn() });
	try {
		render(UpdateNotices);
		const item = toast.items[0];
		expect(item?.duration).toBe(0);
		expect(item?.action?.label).toBe('Перезагрузить');
		const reload = vi.fn();
		await expect(reloadForUpdate(reload)).resolves.toBe(false);
		expect(reload).not.toHaveBeenCalled();
		await item?.action?.run();
		expect(toast.items.some(({ message }) => message === ru.updates.unsaved)).toBe(true);
	} finally {
		untrack();
	}
});

it('после сохранения правок перезагружает страницу по команде', async () => {
	const reload = vi.fn();
	await expect(reloadForUpdate(reload)).resolves.toBe(true);
	expect(reload).toHaveBeenCalledOnce();
});

it('в браузере запрашивает версию после восстановления связи', async () => {
	render(UpdateNotices);
	expect(state.reconnect).toHaveBeenCalledOnce();
	await state.reconnect.mock.calls[0]![0]();
	expect(state.check).toHaveBeenCalledOnce();
});

it('в настольной программе не предлагает перезагрузить страницу', () => {
	state.updated = state.desktop = true;
	render(UpdateNotices);
	expect(state.reconnect).not.toHaveBeenCalled();
	expect(toast.items).toHaveLength(0);
});
