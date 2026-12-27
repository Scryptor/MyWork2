// @vitest-environment node
import { expect, it } from 'vitest';
import { splitWorks } from './works.js';

const work = 'Замена дисплея\nПроклейка';

it.each(['\n', '\r\n', '\r'])('собирает название старой работы с разделителем %j', (nl) => {
	const item = work.replace('\n', nl);
	expect(splitWorks(work + '\nЧистка', [item])).toEqual([work, 'Чистка']);
	expect(splitWorks(item + nl + 'Чистка', [work])).toEqual([work, 'Чистка']);
	expect(splitWorks('Проклейка', [item])).toEqual(['Проклейка']);
});

it('выбирает самое длинное совпадение и сохраняет исходный текст остальных строк', () => {
	const entered = 'замена дисплея\nПРОКЛЕЙКА\nЧистка';
	expect(splitWorks(entered + '\n\n Проверено ', [work, work + '\nЧистка'])).toEqual([
		entered,
		'',
		' Проверено '
	]);
});
