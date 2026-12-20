import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { serveArgs, serverBinary, serverEnvironment } from './server-binary.mjs';

async function launch(port: number, dataDir: string, origin: string) {
	// Не принять ответ чужой базы за готовность нового сервера.
	const probe = createServer();
	probe.listen(port, '127.0.0.1');
	await once(probe, 'listening');
	await new Promise<void>((resolve) => probe.close(() => resolve()));

	const child = spawn(serverBinary(), serveArgs(port, dataDir), {
		env: serverEnvironment(),
		stdio: ['pipe', 'ignore', 'inherit']
	});
	const exited = once(child, 'close');
	child.stdin.on('error', () => {}); // Сервер мог закрыть канал первым.
	async function shutdown() {
		child.stdin.end();
		const timer = setTimeout(() => child.kill('SIGKILL'), 10_000);
		try {
			const [code, signal] = await exited;
			if (code !== 0) throw new Error(`Сервер ${origin} завершился с ошибкой (${signal ?? code})`);
		} finally {
			clearTimeout(timer);
		}
	}

	try {
		await once(child, 'spawn');
		const end = Date.now() + 15_000;
		while (Date.now() < end && child.exitCode === null && child.signalCode === null) {
			const response = await fetch(`${origin}/api/v1/server-info`, {
				signal: AbortSignal.timeout(1000)
			}).catch(() => null);
			await response?.body?.cancel();
			if (response?.ok) return shutdown;
			await delay(100);
		}
		throw new Error(`Сервер ${origin} не ответил при запуске`);
	} catch (error) {
		await shutdown();
		throw error;
	}
}

/** У перезапусков общая база. Удаляем её только после завершения последнего процесса. */
export async function startServer(port: number) {
	const origin = `http://127.0.0.1:${port}`;
	const dataDir = await mkdtemp(join(tmpdir(), 'mw-e2e-restart-'));
	let shutdown: (() => Promise<void>) | undefined;
	async function stop() {
		try {
			await shutdown?.();
		} finally {
			shutdown = undefined;
			await rm(dataDir, { recursive: true, force: true, maxRetries: 5 });
		}
	}
	try {
		shutdown = await launch(port, dataDir, origin);
	} catch (error) {
		await stop();
		throw error;
	}
	return {
		origin,
		async restart() {
			await shutdown?.();
			shutdown = undefined;
			shutdown = await launch(port, dataDir, origin);
		},
		stop
	};
}
