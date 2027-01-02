import { afterEach, describe, expect, it } from 'vitest';
import { recentIds } from '#lib/app/recent.js';
import { orderPanel } from './panel.svelte.js';

afterEach(() => {
	orderPanel.close();
	localStorage.clear();
});

describe('orderPanel', () => {
	it('opens an order, remembers it in recent and closes', () => {
		orderPanel.open(15, { back: { label: 'Клиент', href: '/clients/3' } });
		expect(orderPanel.id).toBe(15);
		expect(orderPanel.back).toEqual({ label: 'Клиент', href: '/clients/3' });
		expect(recentIds()).toEqual([15]);
		orderPanel.close();
		expect(orderPanel.id).toBeNull();
		expect(orderPanel.back).toBeNull();
	});

	it('next goes along the neighbours as they are now and stops at the ends', () => {
		let list = [10, 11, 12];
		orderPanel.open(11, { neighbors: () => list });
		expect(orderPanel.hasNext(1)).toBe(true);
		orderPanel.next(1);
		expect(orderPanel.id).toBe(12);
		expect(orderPanel.hasNext(1)).toBe(false);
		orderPanel.next(1);
		expect(orderPanel.id).toBe(12);
		list = [12, 30, 10];
		orderPanel.next(-1);
		expect(orderPanel.id).toBe(12);
		orderPanel.next(1);
		expect(orderPanel.id).toBe(30);
		expect(recentIds()).toEqual([30, 12, 11]);
	});

	it('without neighbours, or out of the list, there is no next', () => {
		orderPanel.open(5);
		expect(orderPanel.hasNext(1)).toBe(false);
		orderPanel.next(1);
		expect(orderPanel.id).toBe(5);
		orderPanel.open(6, { neighbors: () => [1, 2] });
		expect(orderPanel.hasNext(-1)).toBe(false);
		orderPanel.next(-1);
		expect(orderPanel.id).toBe(6);
	});

	it('a guard decides whether the panel leaves the order: another one, a neighbour or closing', async () => {
		orderPanel.open(1, { neighbors: () => [1, 2, 3] });
		let allow = false;
		const asked: number[] = [];
		const off = orderPanel.guard(async () => {
			asked.push(orderPanel.id ?? 0);
			return allow;
		});

		await expect(orderPanel.open(2)).resolves.toBe(false);
		expect(orderPanel.id).toBe(1);
		await expect(orderPanel.next(1)).resolves.toBe(false);
		expect(orderPanel.id).toBe(1);
		await expect(orderPanel.close()).resolves.toBe(false);
		expect(orderPanel.id).toBe(1);
		expect(asked).toEqual([1, 1, 1]);

		// The same order again needs no check.
		await expect(orderPanel.open(1, { neighbors: () => [1, 2, 3] })).resolves.toBe(true);
		expect(asked).toHaveLength(3);

		allow = true;
		await expect(orderPanel.next(1)).resolves.toBe(true);
		expect(orderPanel.id).toBe(2);
		await expect(orderPanel.close()).resolves.toBe(true);
		expect(orderPanel.id).toBeNull();
		// Opening from closed needs no check either.
		allow = false;
		await expect(orderPanel.open(3)).resolves.toBe(true);
		off();
		await expect(orderPanel.open(2)).resolves.toBe(true);
		expect(orderPanel.id).toBe(2);
	});

	it('the order of the full card is not opened in the panel a second time', async () => {
		const off = orderPanel.cardShows(7);
		await expect(orderPanel.open(7)).resolves.toBe(true);
		expect(orderPanel.id).toBeNull();
		// Over the card another order makes way for it: the card shows the order asked for.
		await orderPanel.open(8);
		expect(orderPanel.id).toBe(8);
		await expect(orderPanel.open(7)).resolves.toBe(true);
		expect(orderPanel.id).toBeNull();
		expect(recentIds()).toEqual([8]);
		off();
		await orderPanel.open(7);
		expect(orderPanel.id).toBe(7);
		// The card comes for the order the panel shows: the panel goes.
		const again = orderPanel.cardShows(7);
		await Promise.resolve();
		expect(orderPanel.id).toBeNull();
		again();
	});

	it('the next order being the one of the card: the panel makes way for the card', async () => {
		const off = orderPanel.cardShows(2);
		await orderPanel.open(1, { neighbors: () => [1, 2, 3] });
		await expect(orderPanel.next(1)).resolves.toBe(true);
		expect(orderPanel.id).toBeNull();
		// Counted again after the guard: the list changed meanwhile and now the card's order is next.
		let list = [4, 5];
		await orderPanel.open(4, { neighbors: () => list });
		let allow: (ok: boolean) => void = () => {};
		const offGuard = orderPanel.guard(() => new Promise((r) => (allow = r)));
		const moving = orderPanel.next(1);
		list = [4, 2];
		allow(true);
		await moving;
		expect(orderPanel.id).toBeNull();
		offGuard();
		off();
	});

	it('разворот сохраняется при переходе и при отказе в закрытии, сбрасывается при закрытии и выходе', async () => {
		await orderPanel.open(1);
		orderPanel.expanded = true;
		await orderPanel.open(2);
		expect(orderPanel.expanded).toBe(true);
		const off = orderPanel.guard(async () => false);
		await expect(orderPanel.close()).resolves.toBe(false);
		off();
		expect(orderPanel.expanded).toBe(true);
		await orderPanel.close();
		expect(orderPanel.expanded).toBe(false);
		await orderPanel.open(3);
		orderPanel.expanded = true;
		orderPanel.reset();
		expect(orderPanel.expanded).toBe(false);
	});

	it('a guard that fails keeps the order', async () => {
		orderPanel.open(1);
		const off = orderPanel.guard(() => Promise.reject(new Error('нет связи')));
		await expect(orderPanel.close()).resolves.toBe(false);
		expect(orderPanel.id).toBe(1);
		off();
	});
});
it('действие из меню привязано к одному открытию и не переезжает в другую карточку', async () => {
	await orderPanel.open(17, { neighbors: () => [17, 20], action: { kind: 'comment' } });
	expect(orderPanel.action).toMatchObject({ kind: 'comment' });
	await orderPanel.next(1);
	expect(orderPanel.id).toBe(20);
	expect(orderPanel.action).toBeNull();
	await orderPanel.open(20, { action: { kind: 'pay' } });
	await orderPanel.close();
	expect(orderPanel.action).toBeNull();
});

it('переход отменяет команду и до открытия заказа, и в ожидании его данных', async () => {
	await orderPanel.open(1);
	const saving = Promise.withResolvers<boolean>();
	const off = orderPanel.guard(() => saving.promise);
	const opening = orderPanel.open(2, { action: { kind: 'print', document: 'sticker' } });
	orderPanel.cancelAction();
	saving.resolve(true);
	await expect(opening).resolves.toBe(false);
	off();
	expect(orderPanel.id).toBe(1);
	await orderPanel.open(2, { action: { kind: 'status', statusId: 3, version: 1 } });
	orderPanel.cancelAction();
	expect(orderPanel.id).toBe(2);
	expect(orderPanel.action).toBeNull();
});

it('позднее разрешение закрыть панель не прерывает новое открытие', async () => {
	await orderPanel.open(1);
	const saving = Promise.withResolvers<boolean>();
	const off = orderPanel.guard(() => saving.promise);
	const closing = orderPanel.close();
	await orderPanel.open(1, { action: { kind: 'comment' } });
	saving.resolve(true);
	await expect(closing).resolves.toBe(false);
	off();
	expect(orderPanel.id).toBe(1);
	expect(orderPanel.action).toEqual({ kind: 'comment' });
});
