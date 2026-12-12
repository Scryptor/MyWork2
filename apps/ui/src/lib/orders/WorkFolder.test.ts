import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen, within, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { Tooltip } from 'bits-ui';
import { afterEach, expect, it, vi } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { order } from '#lib/app/fixtures.test-helper.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import { toast } from '#lib/ui/toast/toast.svelte.js';
import WorkFolder from './WorkFolder.svelte';

const rights = vi.hoisted(() => ({ edit: true }));
vi.mock('#lib/app/context.svelte.js', () => ({
	app: { can: (p: string) => p === 'clients_view' || (p === 'orders_edit' && rights.edit) }
}));

afterEach(() => {
	leaveDesktop();
	resetSession();
	vi.unstubAllGlobals();
	rights.edit = true;
});

function show(kind: 'client' | 'order', id: number) {
	return render(WorkFolder, { kind, id }, { wrapper: Tooltip.Provider });
}

it.each(['local', 'host'])(
	'режим %s открывает встроенный список и по отдельной кнопке системную подпапку',
	async (mode) => {
		const calls: unknown[] = [];
		mockIPC((cmd, args) => {
			if (cmd === 'network_status') return { mode };
			calls.push([cmd, args]);
			return true;
		});
		vi.stubGlobal(
			'fetch',
			vi.fn(async (url: string) =>
				Response.json(url.endsWith('/files') ? [{ name: 'BIOS', size: 0, directory: true }] : [])
			)
		);
		show('order', 21);
		await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
		const pane = within(await screen.findByRole('region', { name: 'Содержимое папки' }));
		await userEvent.click(await pane.findByRole('button', { name: 'BIOS' }));
		expect(calls).toHaveLength(0);
		await userEvent.click(
			await pane.findByRole('button', { name: 'Открыть в файловом менеджере' })
		);
		expect(calls).toEqual([['open_work_folder', { token: '', id: 21, subfolder: 'BIOS' }]]);
	}
);

it('подключённое рабочее место не открывает локальную папку даже с правом редактирования', async () => {
	mockIPC(() => ({ mode: 'client' }));
	vi.stubGlobal(
		'fetch',
		vi.fn(async () => Response.json([]))
	);
	show('order', 21);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	expect(await screen.findByText('Файлов нет')).toBeVisible();
	expect(screen.queryByRole('button', { name: 'Открыть в файловом менеджере' })).toBeNull();
});

it('на рабочем месте в папке клиента видны подпапки заказов, в режиме чтения доступно только скачивание', async () => {
	rights.edit = false;
	mockIPC(() => false);
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string) => {
			if (url === '/api/v1/clients/6/folders') return Response.json([21, 20]);
			if (url === '/api/v1/orders/21/files')
				return Response.json([
					{ name: 'dump', size: 0, directory: true },
					{ name: 'dump/ROM.bin', size: 5 * 1024 ** 3, directory: false }
				]);
			return Response.json([]);
		})
	);
	show('client', 6);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку клиента' }));
	const client = within(await screen.findByRole('dialog', { name: 'Папка клиента № 6' }));
	await userEvent.click(await client.findByRole('button', { name: 'Заказ № 21' }));
	const order = within(await screen.findByRole('dialog', { name: 'Файлы заказа № 21' }));
	await userEvent.click(
		await within(order.getByRole('region', { name: 'Содержимое папки' })).findByRole('button', {
			name: 'dump'
		})
	);
	expect(await order.findByRole('button', { name: 'Скачать: ROM.bin' })).toBeVisible();
	expect(order.getByText('5 ГБ')).toBeVisible();
	expect(order.queryByRole('button', { name: /Добавить файл|^Удалить/ })).toBeNull();
	await userEvent.click(order.getByRole('button', { name: 'Все заказы клиента' }));
	expect(await screen.findByRole('button', { name: 'Заказ № 20' })).toBeVisible();
});

it('очередь переживает закрытие папки, после смены сеанса не отправляет следующий файл', async () => {
	const upload = Promise.withResolvers<Response>();
	const sent: string[] = [];
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit) => {
			if (init.method === 'POST') {
				sent.push(url);
				return upload.promise;
			}
			return Response.json([]);
		})
	);
	const pane = show('order', 7);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	const folder = await screen.findByRole('dialog');
	const input = folder.querySelector<HTMLInputElement>('input[type=file]')!;
	await userEvent.upload(input, [new File(['a'], 'first.bin'), new File(['b'], 'second.bin')]);
	await waitFor(() => expect(sent).toHaveLength(1));
	pane.unmount();
	const again = show('order', 7);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	expect(await screen.findByText(/second.bin/)).toBeVisible();
	again.unmount();
	resetSession();
	upload.resolve(Response.json({ name: 'first.bin', size: 1 }));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(sent).toEqual(['/api/v1/orders/7/files?name=first.bin']);
	expect(toast.items).toHaveLength(0);
});

it('отмена активной передачи прерывает запрос и запускает следующий без повторной отправки', async () => {
	const sent: string[] = [];
	let interrupted = false;
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit) => {
			if (init.method !== 'POST') return Response.json([]);
			sent.push(url);
			if (sent.length === 1) {
				return new Promise<Response>((_, reject) => {
					init.signal?.addEventListener('abort', () => {
						interrupted = true;
						reject(new DOMException('Aborted', 'AbortError'));
					});
				});
			}
			return Response.json({ name: 'board.png', size: 2 });
		})
	);
	show('order', 15);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	const input = (await screen.findByRole('dialog')).querySelector<HTMLInputElement>(
		'input[type=file]'
	)!;
	await userEvent.upload(input, [new File(['a'], 'dump.bin'), new File(['ab'], 'board.png')]);
	await userEvent.click(
		await screen.findByRole('button', { name: 'Отменить загрузку файла «dump.bin»' })
	);
	await waitFor(() => expect(sent).toHaveLength(2));
	expect(sent).toEqual([
		'/api/v1/orders/15/files?name=dump.bin',
		'/api/v1/orders/15/files?name=board.png'
	]);
	expect(interrupted).toBe(true);
	expect(toast.items).toHaveLength(0);
});

it('отмечает исходный заказ даже после перехода к другому ремонту и его подпапке', async () => {
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string) => {
			if (url === '/api/v1/clients/9/folders') return Response.json([8, 7]);
			if (url === '/api/v1/orders/8/files')
				return Response.json([{ name: 'BIOS', size: 0, directory: true }]);
			if (url === '/api/v1/orders/8')
				return Response.json(order(8, { client_id: 9, model: 'Ноутбук' }));
			return Response.json([]);
		})
	);
	render(
		WorkFolder,
		{ kind: 'order', id: 7, order: order(7, { client_id: 9 }) },
		{ wrapper: Tooltip.Provider }
	);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	const tree = within(await screen.findByRole('navigation', { name: 'Папки заказов' }));
	await userEvent.click(await tree.findByRole('button', { name: 'Заказ № 8' }));
	await userEvent.click(await tree.findByRole('button', { name: 'BIOS' }));
	expect(tree.getByRole('button', { name: 'Заказ № 7' })).toHaveTextContent('Текущий');
	expect(tree.getByRole('button', { name: 'BIOS' })).toHaveAttribute('aria-current', 'page');
	expect(screen.getByRole('dialog')).toHaveAccessibleName('Файлы заказа № 8');
	await userEvent.click(tree.getByRole('button', { name: 'Все заказы клиента' }));
	expect(screen.getByRole('dialog')).toHaveAccessibleName('Папка клиента № 9');
});

it('создаёт подпапку и отправляет выбранный файл именно туда', async () => {
	const sent: string[] = [];
	const directory = { name: 'BIOS', size: 0, directory: true };
	const original = { name: 'BIOS/dump.bin', size: 1, directory: false };
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit) => {
			if (init.method === 'POST') {
				sent.push(url);
				return Response.json(sent.length === 1 ? directory : original);
			}
			return Response.json(
				url.endsWith('/files') ? [directory, original].slice(0, sent.length) : []
			);
		})
	);
	show('order', 8);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	const pane = within(await screen.findByRole('region', { name: 'Содержимое папки' }));
	await userEvent.click(pane.getByRole('button', { name: 'Новая папка' }));
	const create = within(await screen.findByRole('dialog', { name: 'Новая папка' }));
	await userEvent.type(create.getByRole('textbox', { name: 'Имя папки' }), 'BIOS');
	await userEvent.click(create.getByRole('button', { name: /^Создать/ }));
	await userEvent.click(await pane.findByRole('button', { name: 'BIOS' }));
	const input = screen
		.getByRole('region', { name: 'Содержимое папки' })
		.querySelector<HTMLInputElement>('input[type=file]')!;
	await userEvent.upload(input, new File(['x'], 'dump.bin'));
	expect(await pane.findByText('dump.bin')).toBeVisible();
	expect(sent).toEqual([
		'/api/v1/orders/8/folders?name=BIOS',
		'/api/v1/orders/8/files?name=BIOS%2Fdump.bin'
	]);
});
