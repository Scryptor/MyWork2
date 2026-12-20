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

it('на рабочем месте в папке клиента видны подпапки заказов, в режиме чтения нельзя менять файлы', async () => {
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

it('оставляет файлы удалённого ремонта доступными для скачивания при переходах по папкам', async () => {
	mockIPC(() => ({ mode: 'local' }));
	const deleted = order(7, { client_id: 9, deleted_at: '2026-12-01T10:00:00' });
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string) => {
			if (url === '/api/v1/clients/9/folders') return Response.json([8, 7, 6]);
			if (url.endsWith('/files'))
				return Response.json([{ name: 'ROM.bin', size: 3, directory: false }]);
			if (url === '/api/v1/orders/8') return Response.json(order(8, { client_id: 9 }));
			if (url === '/api/v1/orders/6') return Response.json({ ...deleted, id: 6 });
			return Response.json([]);
		})
	);
	render(WorkFolder, { kind: 'order', id: 7, order: deleted }, { wrapper: Tooltip.Provider });
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	const tree = within(await screen.findByRole('navigation', { name: 'Папки заказов' }));
	const readOnly = async () => {
		expect(await screen.findByRole('button', { name: 'Скачать: ROM.bin' })).toBeVisible();
		expect(
			screen.queryByRole('button', { name: /Добавить файл|^Удалить|Открыть в файловом менеджере/ })
		).toBeNull();
	};
	await readOnly();
	await userEvent.click(await tree.findByRole('button', { name: 'Заказ № 8' }));
	expect(await screen.findByRole('button', { name: 'Открыть в файловом менеджере' })).toBeVisible();
	await userEvent.click(await tree.findByRole('button', { name: 'Заказ № 6' }));
	await readOnly();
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

async function openFiles(
	names: string[],
	download: (url: string, init: RequestInit) => Response | Promise<Response>
) {
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
		}
	);
	vi.stubGlobal(
		'fetch',
		vi.fn(async (url: string, init: RequestInit) => {
			if (url.includes('/download?')) return download(url, init);
			return Response.json(
				url.endsWith('/files') ? names.map((name) => ({ name, size: 12, directory: false })) : []
			);
		})
	);
	show('order', 42);
	await userEvent.click(screen.getByRole('button', { name: 'Открыть папку заказа' }));
	await screen.findByText(names[0]!);
}

it.each([
	['local', 'PCB.BRD'],
	['client', 'board.brd'],
	['local', 'plan.pdf'],
	['client', 'A4.PdF']
] as const)(
	'в режиме %s имя %s передаёт программе только билет, стрелка скачивает отдельно',
	async (mode, file) => {
		const calls: unknown[] = [];
		mockIPC((cmd, args) => {
			if (cmd === 'network_status') return { mode };
			calls.push([cmd, args]);
		});
		const requests: string[] = [];
		await openFiles([file, 'backup.brd.exe'], (url) => {
			requests.push(url);
			return Response.json('once-' + requests.length);
		});
		const saved: string[] = [];
		const spy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
			this: HTMLAnchorElement
		) {
			saved.push(this.download);
		});
		try {
			await userEvent.click(screen.getByText(file));
			expect(calls).toEqual([
				['prepare_order_file', { id: 42, ticket: 'once-1' }],
				['finish_order_file', { ticket: 'once-1', open: true }]
			]);
			expect(saved).toEqual([]);
			await userEvent.click(screen.getByRole('button', { name: 'Скачать: ' + file }));
			await userEvent.click(screen.getByText('backup.brd.exe'));
			expect(saved).toEqual([file, 'backup.brd.exe']);
			expect(calls).toHaveLength(2);
			expect(requests).toEqual([
				'/api/v1/orders/42/download?name=' + file,
				'/api/v1/orders/42/download?name=' + file,
				'/api/v1/orders/42/download?name=backup.brd.exe'
			]);
		} finally {
			spy.mockRestore();
		}
	}
);

it('при смене сеанса не передаёт программе запоздавший билет', async () => {
	const calls: string[] = [];
	rights.edit = false;
	mockIPC((cmd) => {
		calls.push(cmd);
	});
	const ticket = Promise.withResolvers<Response>();
	const requested = vi.fn(() => ticket.promise);
	await openFiles(['board.brd'], requested);
	await userEvent.click(screen.getByText('board.brd'));
	expect(requested).toHaveBeenCalledOnce();
	resetSession();
	ticket.resolve(Response.json('old'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	expect(calls).toEqual([]);
});

it('после выхода во время загрузки программа удаляет готовую копию без открытия', async () => {
	rights.edit = false;
	const pending = Promise.withResolvers<void>();
	const calls: unknown[] = [];
	mockIPC((cmd, args) => {
		calls.push([cmd, args]);
		if (cmd === 'prepare_order_file') return pending.promise;
	});
	await openFiles(['plan.pdf'], () => Response.json('once'));
	await userEvent.click(screen.getByText('plan.pdf'));
	expect(calls).toEqual([['prepare_order_file', { id: 42, ticket: 'once' }]]);
	resetSession();
	pending.resolve();
	await waitFor(() => expect(calls).toHaveLength(2));
	expect(calls[1]).toEqual(['finish_order_file', { ticket: 'once', open: false }]);
});

it('открывает изображение в режиме чтения и освобождает его при закрытии', async () => {
	rights.edit = false;
	const requests: string[] = [];
	const revoked: string[] = [];
	URL.createObjectURL = (blob) => 'blob:' + (blob as Blob).type;
	URL.revokeObjectURL = (url) => {
		revoked.push(url);
	};
	await openFiles(['board #1.JpG'], (url, init) => {
		requests.push(init.method + ' ' + url);
		return init.method === 'POST' ? Response.json('view+1') : new Response('jpg');
	});
	await userEvent.click(screen.getByText('board #1.JpG'));
	const viewer = within(screen.getByRole('dialog', { name: 'board #1.JpG' }));
	expect(await viewer.findByRole('img', { name: 'board #1.JpG' })).toHaveAttribute(
		'src',
		'blob:image/jpeg'
	);
	expect(requests).toEqual([
		'POST /api/v1/orders/42/download?name=board+%231.JpG',
		'GET /api/v1/orders/42/download?ticket=view%2B1'
	]);
	await userEvent.keyboard('{Escape}');
	await waitFor(() => expect(revoked).toEqual(['blob:image/jpeg']));
	expect(screen.getByRole('dialog', { name: 'Файлы заказа № 42' })).toBeVisible();
});

it('при закрытии просмотра изображения отменяет загрузку, оставляя папку открытой', async () => {
	let signal: AbortSignal | undefined;
	const pending = Promise.withResolvers<Response>();
	await openFiles(['plan.png'], (_, init) => {
		if (init.method === 'POST') return Response.json('pdf');
		signal = init.signal ?? undefined;
		return pending.promise;
	});
	await userEvent.click(screen.getByText('plan.png'));
	expect(signal?.aborted).toBe(false);
	await userEvent.keyboard('{Escape}');
	expect(signal?.aborted).toBe(true);
	pending.resolve(new Response('late'));
	expect(screen.getByRole('dialog', { name: 'Файлы заказа № 42' })).toBeVisible();
});

it('при смене файла на большой не читает всё содержимое и оставляет кнопку скачивания', async () => {
	const cancel = vi.fn();
	await openFiles(['large.png'], (_, init) => {
		if (init.method === 'POST') return Response.json('once');
		return new Response(new ReadableStream({ cancel }), {
			headers: { 'Content-Length': String(5 * 1024 ** 3) }
		});
	});
	await userEvent.click(screen.getByText('large.png'));
	const viewer = within(screen.getByRole('dialog', { name: 'large.png' }));
	expect(await viewer.findByRole('alert')).toHaveTextContent('100 МБ');
	expect(cancel).toHaveBeenCalledOnce();
	expect(viewer.getByRole('button', { name: 'Скачать' })).toBeEnabled();
});

it('при ошибке открытия платы показывает подсказку и не начинает скачивание снова', async () => {
	rights.edit = false;
	mockIPC(() => {
		throw new Error('Назначьте программу для BRD');
	});
	const requested = vi.fn(() => Response.json('once'));
	await openFiles(['pcb.brd'], requested);
	await userEvent.click(screen.getByText('pcb.brd'));
	expect(toast.items.at(-1)?.message).toBe('Назначьте программу для BRD');
	expect(requested).toHaveBeenCalledOnce();
});
