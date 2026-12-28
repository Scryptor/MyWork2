import {
	expect,
	test,
	type APIRequestContext,
	type Locator,
	type Page,
	type Request
} from '@playwright/test';
import type { ServicePoint } from '$api/ServicePoint';
import { uniq } from './api';
import { expectTidyLayout, SCREEN_CASES, scrollBodiesToEnd, type ScreenCase } from './layout';

/** Один набор режимов экрана и устройства ввода для всех обходов. */
export function layoutCases(register: (c: ScreenCase) => void) {
	test.describe.configure({ mode: 'parallel' });

	// Подписи Ctrl F длиннее ⌘F. Проверяем их и на Mac, чтобы заметить обрезанный текст.
	test.beforeEach(async ({ page }) => {
		await page.addInitScript(() =>
			Object.defineProperty(Navigator.prototype, 'platform', {
				get: () => 'Linux x86_64',
				configurable: true
			})
		);
	});
	for (const c of SCREEN_CASES) {
		test.describe(c.name, () => {
			test.use({
				viewport: c.viewport,
				screen: c.screen,
				deviceScaleFactor: c.dpr,
				...(c.touch ? { hasTouch: true, isMobile: true } : {})
			});

			register(c);
		});
	}
}

/** Данные доступны всем режимам в одном процессе. Ошибка не блокирует повторную подготовку. */
export function oncePerWorker<T>(make: (request: APIRequestContext) => Promise<T>) {
	let seeded: Promise<T> | undefined;
	return (request: APIRequestContext) => {
		seeded ??= make(request).catch((error: unknown) => {
			seeded = undefined;
			throw error;
		});
		return seeded;
	};
}

/** Длинное название точки занимает место в верхней панели и в списке точек. */
export async function createLayoutPoint(request: APIRequestContext, token?: string | null) {
	const marker = uniq('Обход');
	const created = await request.post('/api/v1/service-points', {
		data: { name: `ТЦ «Галерея», 2 этаж, ${marker}` },
		headers: token ? { Authorization: `Bearer ${token}` } : undefined
	});
	expect(created.ok(), await created.text()).toBe(true);
	return { marker, point: ((await created.json()) as ServicePoint).id };
}

// Общая открытая база. Точка вошедшего администратора создаётся отдельно на другом сервере.
export const layoutPoint = oncePerWorker(createLayoutPoint);

/** Настраиваем масштаб и точку до первого открытия приложения. После входа точку выбирают вручную. */
export async function prepareLayout(page: Page, c: ScreenCase, point?: number) {
	if (c.scale !== undefined || point !== undefined) {
		await page.addInitScript(
			({ scale, point }) => {
				if (scale !== null) localStorage.setItem('mw.prefs', JSON.stringify({ v: 2, scale }));
				if (point !== null) localStorage.setItem('mw.point', String(point));
			},
			{ scale: c.scale ?? null, point: point ?? null }
		);
	}
	return watchRequests(page);
}

/** Номер последнего начатого запроса, только когда все ответы уже получены. */
export type IdleRevision = () => number | null;

function watchRequests(page: Page): IdleRevision {
	const active = new Set<Request>();
	let revision = 0;
	page.on('request', (request) => {
		active.add(request);
		revision++;
	});
	page.on('requestfinished', (request) => active.delete(request));
	page.on('requestfailed', (request) => active.delete(request));
	return () => (active.size ? null : revision);
}

/** Данные сцены уже на экране. До замеров нужны два кадра без новых запросов и переходов. */
async function settle(page: Page, idleRevision: IdleRevision) {
	await expect
		.poll(
			async () => {
				const before = idleRevision();
				if (before === null) return false;
				const ready = await page.evaluate(async () => {
					const frame = () => new Promise((done) => requestAnimationFrame(done));
					const still = () =>
						document.fonts.status === 'loaded' &&
						!document.getAnimations().some((a) => {
							const end = a.effect?.getComputedTiming().endTime;
							return (
								(a.pending || a.playState === 'running') &&
								typeof end === 'number' &&
								Number.isFinite(end)
							);
						});
					await document.fonts.ready;
					await frame();
					if (!still()) return false;
					await frame();
					return still();
				});
				return ready && before === idleRevision();
			},
			{
				timeout: 5000,
				intervals: [16, 32, 64],
				message: 'Перед замером вёрстки должны завершиться запросы, загрузка шрифтов и переходы'
			}
		)
		.toBe(true);
}

// Геометрию проверяем на каждом экране. Полный комплект снимков нужен для ручного
// просмотра, сравнения с эталоном нет. При сбое снимок сохраняет сам Playwright.
/** Убираем курсор и ждём завершения переходов независимо от режима снимков. */
export async function scene(
	page: Page,
	c: ScreenCase,
	name: string,
	bars: Locator[],
	idleRevision: IdleRevision
) {
	await test.step(name, async () => {
		// Off every control: no hover, no tooltip in the picture.
		await page.mouse.move(0, c.viewport.height - 1);
		await settle(page, idleRevision);
		const info = test.info();
		const saveAll = info.config.metadata.layoutScreenshots;
		const capture = (suffix = '') =>
			page.screenshot({
				path: info.outputPath(`layout-${c.name}-${name}${suffix}.png`)
			});
		// Мягкая проверка продолжает обход. К концу теста на экране будет другая сцена.
		async function check(scrolled: boolean) {
			const before = info.errors.length;
			await expectTidyLayout(page, bars, {
				rootPx: c.rootPx,
				band: c.band,
				label: scrolled ? ' [scrolled to the end]' : ''
			});
			if (info.errors.length > before && (scrolled || !saveAll)) {
				await capture(scrolled ? '-end' : '');
			}
		}
		if (saveAll) await capture();
		await check(false);
		if ((await scrollBodiesToEnd(page)) > 0) {
			await settle(page, idleRevision);
			await check(true);
		}
	});
}

export const banner = (page: Page) => page.getByRole('banner');
export const bottomNav = (page: Page) =>
	page.getByRole('navigation', { name: 'Основная навигация' });
