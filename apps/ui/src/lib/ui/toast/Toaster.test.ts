import { render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { undo } from '#lib/app/undo.svelte.js';
import Toaster from './ToasterHarness.test-helper.svelte';
import { toast } from './toast.svelte.js';

afterEach(() => {
	for (const t of [...toast.items]) toast.dismiss(t.id);
});

const press = (el: Element) => {
	const e = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
	el.dispatchEvent(e);
	return e;
};

describe('Toaster', () => {
	it.each([
		['Win32', 'ctrlKey'],
		['MacIntel', 'metaKey']
	])('вне поля отменяет последнее действие ровно один раз (%s)', async (platform, modifier) => {
		const system = vi.spyOn(navigator, 'platform', 'get').mockReturnValue(platform);
		try {
			render(Toaster);
			const action = vi.fn(async () => {});
			undo.push('Заказ выдан', action);
			await tick();
			const event = () =>
				new KeyboardEvent('keydown', {
					key: 'z',
					code: 'KeyZ',
					[modifier]: true,
					bubbles: true,
					cancelable: true
				});
			document.body.dispatchEvent(event());
			await vi.waitFor(() => expect(action).toHaveBeenCalledOnce());
			document.body.dispatchEvent(event());
			expect(action).toHaveBeenCalledOnce();
			expect(toast.items).toHaveLength(0);
		} finally {
			system.mockRestore();
		}
	});

	it.each(['touch', 'mouse'])(
		'таймер не останавливается от касания, указатель %s',
		async (pointerType) => {
			vi.useFakeTimers();
			const { unmount } = render(Toaster);
			const close = vi.fn();
			try {
				toast.undoable('Фото удалено', vi.fn(), close);
				await tick();
				const region = screen.getByRole('status', { name: 'Уведомления' });
				region.dispatchEvent(new PointerEvent('pointerenter', { pointerType }));
				region.dispatchEvent(new MouseEvent('mouseenter'));
				await tick();
				await vi.advanceTimersByTimeAsync(6000);
				if (pointerType === 'mouse') {
					expect(close).not.toHaveBeenCalled();
					region.dispatchEvent(new PointerEvent('pointerleave', { pointerType }));
					await tick();
					await vi.advanceTimersByTimeAsync(6000);
				}
				expect(close).toHaveBeenCalledOnce();
				expect(toast.items).toHaveLength(0);
			} finally {
				unmount();
				vi.useRealTimers();
			}
		}
	);
	it('«Позже» убирает предложение без перехода к подробностям', async () => {
		render(Toaster);
		const run = vi.fn();
		toast.show({
			message: 'Доступно обновление',
			action: { label: 'Подробнее', run },
			dismissLabel: 'Позже'
		});
		await tick();
		screen.getByRole('button', { name: 'Позже' }).click();
		await tick();
		expect(run).not.toHaveBeenCalled();
		expect(toast.items).toHaveLength(0);
	});

	it('пока вкладка скрыта, сохраняет остаток времени на отмену удаления', async () => {
		vi.useFakeTimers();
		const hidden = vi.spyOn(document, 'hidden', 'get');
		const close = vi.fn();
		const { unmount } = render(Toaster);
		try {
			toast.undoable('Фото удалено', vi.fn(), close);
			await vi.advanceTimersByTimeAsync(2000);
			hidden.mockReturnValue(true);
			document.dispatchEvent(new Event('visibilitychange'));
			await tick();
			await vi.advanceTimersByTimeAsync(60_000);
			expect(close).not.toHaveBeenCalled();
			hidden.mockReturnValue(false);
			document.dispatchEvent(new Event('visibilitychange'));
			await tick();
			await vi.advanceTimersByTimeAsync(3999);
			expect(close).not.toHaveBeenCalled();
			await vi.advanceTimersByTimeAsync(1);
			expect(close).toHaveBeenCalledOnce();
		} finally {
			unmount();
			hidden.mockRestore();
			vi.useRealTimers();
		}
	});

	it('a press on a toast keeps the focus where it was; a press beside the toasts is the page’s (text selection)', async () => {
		render(Toaster);
		toast.show({ message: 'Сохранено' });
		await tick();
		const region = screen.getByRole('status', { name: 'Уведомления' });
		expect(region).toHaveAttribute('aria-live', 'polite');
		expect(region).toHaveAttribute('aria-atomic', 'false');
		expect(press(screen.getByText('Сохранено')).defaultPrevented).toBe(true);
		expect(press(region).defaultPrevented).toBe(false);
	});
});
