import { afterEach, describe, expect, it, vi } from 'vitest';
import { SAVED_VIEWS_KEY, createSavedViews, savedViews } from './saved-views.svelte.js';
import { defaultView, viewFromSearch, viewToSearch } from './view.js';

afterEach(() => {
	vi.restoreAllMocks();
	localStorage.clear();
	savedViews.reset();
});

describe('saved views', () => {
	it('старый вид сохраняет колонки, новый запоминает приёмщика и выдающего', () => {
		localStorage.setItem(
			SAVED_VIEWS_KEY,
			JSON.stringify([
				{ name: 'Старый', search: 'columns=id,master&master_id=2' },
				{ name: 'Открытые', search: '' },
				{ name: 'Без выбора', search: 'chips=' }
			])
		);
		const views = createSavedViews();
		const view = {
			...defaultView(),
			columns: ['id', 'receiver', 'master', 'issuer'],
			filters: { receiver: '8', issuer: 'open' }
		};
		views.add('По сотрудникам', viewToSearch(view));
		const restored = createSavedViews().list.map((v) =>
			viewFromSearch(new URLSearchParams(v.search))
		);
		expect(restored).toEqual([
			{ ...defaultView(), chips: ['work'], columns: ['id', 'master'], filters: { masterId: 2 } },
			{ ...defaultView(), chips: ['work'] },
			{ ...defaultView(), chips: [] },
			view
		]);
	});

	it('при замене прежнего вида запоминает «Текущие», даже если адрес пуст', () => {
		localStorage.setItem(SAVED_VIEWS_KEY, JSON.stringify([{ name: 'Мои', search: '' }]));
		const views = createSavedViews();
		expect(views.list).toEqual([{ name: 'Мои', search: 'chips=work' }]);
		views.add('Мои', viewToSearch(defaultView()));
		expect(createSavedViews().list).toEqual([{ name: 'Мои', search: 'chips=current' }]);
	});

	it('are kept on this device under mw.views', () => {
		const views = createSavedViews();
		expect(SAVED_VIEWS_KEY).toBe('mw.views');
		expect(views.list).toEqual([]);
		views.add('  Готовые Samsung ', 'chips=3&brand=Samsung');
		views.add('Звонки', 'attention=call');
		expect(views.list).toEqual([
			{ name: 'Готовые Samsung', search: 'chips=3&brand=Samsung' },
			{ name: 'Звонки', search: 'chips=current&attention=call' }
		]);
		expect(JSON.parse(localStorage.getItem('mw.views')!)).toEqual(views.list);
		expect(createSavedViews().list).toEqual(views.list);
	});

	it('the same name replaces the view in its place; remove drops one; a blank name is not saved', () => {
		const views = createSavedViews();
		views.add('Звонки', 'attention=call');
		views.add('Готовые', 'chips=3');
		views.add('звонки', 'attention=call&brand=Asus');
		expect(views.list).toEqual([
			{ name: 'звонки', search: 'chips=current&attention=call&brand=Asus' },
			{ name: 'Готовые', search: 'chips=3' }
		]);
		views.add('   ', 'chips=all');
		expect(views.list).toHaveLength(2);
		views.remove(views.list[0]!);
		expect(views.list).toEqual([{ name: 'Готовые', search: 'chips=3' }]);
		expect(createSavedViews().list).toEqual(views.list);
	});

	it('перед записью из одной вкладки учитывает изменения из другой, даже до уведомления', () => {
		const first = createSavedViews();
		const second = createSavedViews();
		first.add('Готовые', 'chips=3');
		const selected = first.list[0]!;
		second.add('Звонки', 'attention=call');
		expect(createSavedViews().list).toEqual([
			selected,
			{ name: 'Звонки', search: 'chips=current&attention=call' }
		]);
		first.remove(selected);
		expect(createSavedViews().list).toEqual([
			{ name: 'Звонки', search: 'chips=current&attention=call' }
		]);
	});

	it('не удаляет другой вид после смещения строк или замены под прежним именем', () => {
		const first = createSavedViews();
		first.add('Готовые', 'chips=3');
		first.add('Звонки', 'attention=call');
		const second = createSavedViews();
		second.remove(second.list[0]!);
		second.add('Звонки', 'attention=call&brand=Asus');
		second.add('Новые', 'chips=1');
		first.remove(first.list[1]!);
		expect(createSavedViews().list).toEqual(second.list);
	});

	it('обновляет общий список после записи из соседней вкладки и очистки хранилища', () => {
		const second = createSavedViews();
		second.add('Звонки', 'attention=call');
		window.dispatchEvent(new StorageEvent('storage', { key: SAVED_VIEWS_KEY }));
		expect(savedViews.list).toEqual(second.list);
		localStorage.clear();
		window.dispatchEvent(new StorageEvent('storage', { key: null }));
		expect(savedViews.list).toEqual([]);
	});

	it('при отказе хранилища сохраняет список в памяти до выхода', () => {
		vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
			throw new Error('недоступно');
		});
		const views = createSavedViews();
		views.add('Готовые', 'chips=3');
		views.add('Звонки', 'attention=call');
		expect(views.list).toHaveLength(2);
		views.reset();
		expect(views.list).toEqual([]);
	});
});
