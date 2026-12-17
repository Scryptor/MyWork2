import type { HandleClientError } from '@sveltejs/kit/hooks';
import { ru } from '#lib/i18n/ru.js';

import { startJournal } from '#lib/support/archive.js';
import { beginFailure, trace } from '#lib/support/journal.js';

export function init() {
	startJournal();
	window.addEventListener('error', (event) =>
		beginFailure('Ошибка JavaScript')(event.error ?? event.message)
	);
	window.addEventListener('unhandledrejection', (event) =>
		beginFailure('Необработанная ошибка')(event.reason)
	);
	window.addEventListener(
		'invalid',
		(event) => {
			if (event.target instanceof HTMLInputElement)
				trace(
					'app',
					'Проверка формы · ' +
						location.pathname +
						' · ' +
						event.target.name +
						' · ' +
						(event.target.validity.valueMissing
							? 'Обязательное поле не заполнено'
							: 'Недопустимое значение'),
					true
				);
		},
		true
	);
}

// Errors the program throws with error() keep their text; SvelteKit's own and unknown ones get a
// Russian one instead of «Not Found» / «Internal Error».
export const handleError: HandleClientError = ({ kind, error }) => {
	beginFailure('Загрузка страницы ' + location.pathname)(error);
	if (kind === 'app') return;
	if (kind === 'framework' && error.status === 404) return { message: ru.app.notFound };
	if (kind === 'unknown') console.error(error);
	return { message: ru.app.unexpected };
};
