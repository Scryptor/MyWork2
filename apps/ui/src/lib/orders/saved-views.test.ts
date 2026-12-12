import { afterEach, describe, expect, it } from 'vitest';
import { SAVED_VIEWS_KEY, createSavedViews } from './saved-views.svelte.js';
import { defaultView, viewFromSearch, viewToSearch } from './view.js';

afterEach(() => localStorage.clear());

describe('saved views', () => {
	it('старый вид сохраняет колонки, новый запоминает приёмщика и выдающего', () => {
		const views = createSavedViews();
		views.add('Старый', 'columns=id,master&master_id=2');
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
			{ ...defaultView(), columns: ['id', 'master'], filters: { masterId: 2 } },
			view
		]);
	});

	it('are kept on this device under mw.views', () => {
		const views = createSavedViews();
		expect(SAVED_VIEWS_KEY).toBe('mw.views');
		expect(views.list).toEqual([]);
		views.add('  Готовые Samsung ', 'chips=3&brand=Samsung');
		views.add('Звонки', 'attention=call');
		expect(views.list).toEqual([
			{ name: 'Готовые Samsung', search: 'chips=3&brand=Samsung' },
			{ name: 'Звонки', search: 'attention=call' }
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
			{ name: 'звонки', search: 'attention=call&brand=Asus' },
			{ name: 'Готовые', search: 'chips=3' }
		]);
		views.add('   ', 'chips=all');
		expect(views.list).toHaveLength(2);
		views.remove(0);
		expect(views.list).toEqual([{ name: 'Готовые', search: 'chips=3' }]);
		expect(createSavedViews().list).toEqual(views.list);
	});
});
