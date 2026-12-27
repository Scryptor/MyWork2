import { error } from '@sveltejs/kit';
import type { DocumentKind } from '$api/DocumentKind';
import { getDocumentTermsOrNull, getTemplate } from '#lib/api/document-templates.js';
import { app } from '#lib/app/context.svelte.js';
import { failLoad } from '#lib/app/load-error.js';
import { ru } from '#lib/i18n/ru.js';
import type { PageLoad } from './$types';

/** The documents with a template to edit (`DocumentKind::editable`): all but the calibration label. */
const EDITABLE: readonly DocumentKind[] = [
	'intake_act',
	'issue_act',
	'warranty_intake_act',
	'warranty_issue_act',
	'blank_intake_act',
	'sticker',
	'cell_sticker'
];

// The template editor (plan 7.1): the template of the document in the address. Reading it needs only a
// session; the screen itself checks the right to change it.
export const load: PageLoad = async ({ params, parent }) => {
	const kind = EDITABLE.find((k) => k === params.kind);
	if (kind === undefined) error(404, ru.templates.notFound);
	// The session first: the program's layout signs in or sets up before anything is asked for.
	await parent();
	// После изменения своей роли /auth/me обновляет app, но не данные раскладки.
	const canEditAtLoad = app.can('settings_manage');
	try {
		const [template, termsInfo] = await Promise.all([
			getTemplate(kind),
			canEditAtLoad && kind.endsWith('_act') ? getDocumentTermsOrNull() : null
		]);
		return { template, termsInfo, canEditAtLoad };
	} catch (e) {
		failLoad(e);
	}
};
