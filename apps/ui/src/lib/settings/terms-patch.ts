import type { AppSettings } from '$api/AppSettings';
import type { SettingsPatch } from '$api/SettingsPatch';
import type { TermsGroup } from '$api/TermsGroup';
import type { TermsValue } from '$api/TermsValue';

export const termsFields = [
	['intake_terms', 'intake_terms_guard'],
	['issue_terms', 'issue_terms_guard']
] as const satisfies readonly (readonly (keyof SettingsPatch)[])[];

export function termsValue(group: TermsGroup, settings: AppSettings): TermsValue {
	return {
		text: settings[`${group}_terms`] ?? '',
		// Старый сервер отдаёт только текст договора без признака оформления.
		formatted: settings[`${group}_terms_formatted`] ?? false
	};
}

/** Текст и оформление одного договора меняются только вместе. */
export function termsPatch(
	group: TermsGroup,
	expected: TermsValue,
	next: TermsValue
): SettingsPatch {
	const guard = { expected, formatted: next.formatted };
	return group === 'intake'
		? { intake_terms: next.text, intake_terms_guard: guard }
		: { issue_terms: next.text, issue_terms_guard: guard };
}
