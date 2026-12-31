import type { LabelCancel } from '$api/LabelCancel';
import type { LabelCatalog } from '$api/LabelCatalog';
import type { LabelChallenge } from '$api/LabelChallenge';
import type { LabelIcon } from '$api/LabelIcon';
import type { LabelId } from '$api/LabelId';
import type { LabelImage } from '$api/LabelImage';
import type { LabelImportInput } from '$api/LabelImportInput';
import type { LabelImportReview } from '$api/LabelImportReview';
import type { LabelJob } from '$api/LabelJob';
import type { LabelLocal } from '$api/LabelLocal';
import type { LabelPage } from '$api/LabelPage';
import type { LabelPreview } from '$api/LabelPreview';
import type { LabelPrinter } from '$api/LabelPrinter';
import type { LabelPrinterEdit } from '$api/LabelPrinterEdit';
import type { LabelRequest } from '$api/LabelRequest';
import type { LabelResume } from '$api/LabelResume';
import type { LabelRoll } from '$api/LabelRoll';
import type { LabelRollEdit } from '$api/LabelRollEdit';
import type { LabelServiceRequest } from '$api/LabelServiceRequest';
import type { LabelSize } from '$api/LabelSize';
import type { LabelSpec } from '$api/LabelSpec';
import type { LabelState } from '$api/LabelState';
import type { LabelSwitch } from '$api/LabelSwitch';
import type { LabelSubmission } from '$api/LabelSubmission';
import type { LabelTemplate } from '$api/LabelTemplate';
import type { LabelTemplateEdit } from '$api/LabelTemplateEdit';
import type { Measurement } from '$api/Measurement';
import type { VersionedId } from '$api/VersionedId';
import { sessionGuard, uncertainWrite } from '#lib/orders/write-context.js';
import { request, requestBlob, upload } from './client.js';

export function labelState(signal?: AbortSignal): Promise<LabelState> {
	return request('GET', '/labels/state', { signal });
}

export function enableLabels(body: LabelSwitch): Promise<LabelState> {
	return request('PUT', '/labels/state', { body });
}

export function labelCatalog(signal?: AbortSignal): Promise<LabelCatalog> {
	return request('GET', '/labels/catalog', { signal });
}

export function labelIcons(query: string, offset = 0, signal?: AbortSignal): Promise<LabelIcon[]> {
	return request('GET', '/labels/icons', { query: { query, offset, limit: 48 }, signal });
}

export function labelExample(body: LabelSize): Promise<LabelSpec> {
	return request('POST', '/labels/example', { body });
}

export function inspectLabelImport(
	body: LabelImportInput,
	signal?: AbortSignal
): Promise<LabelImportReview> {
	return request('POST', '/labels/import', { body, signal });
}

export function labelTemplates(signal?: AbortSignal): Promise<LabelTemplate[]> {
	return request('GET', '/labels/templates', { signal });
}

export function saveLabelTemplate(body: LabelTemplateEdit): Promise<LabelTemplate> {
	return request('POST', '/labels/templates', { body });
}

export function deleteLabelTemplate(input: VersionedId): Promise<void> {
	return request('DELETE', '/labels/templates/' + input.id, { query: { version: input.version } });
}

export function labelRolls(signal?: AbortSignal): Promise<LabelRoll[]> {
	return request('GET', '/labels/rolls', { signal });
}

export function saveLabelRoll(body: LabelRollEdit): Promise<LabelRoll> {
	return request('POST', '/labels/rolls', { body });
}

export function deleteLabelRoll(input: VersionedId): Promise<void> {
	return request('DELETE', '/labels/rolls/' + input.id, { query: { version: input.version } });
}

export function uploadLabelImage(photo: Blob, signal?: AbortSignal) {
	return upload<LabelImage>('/labels/images', photo, undefined, 'POST', undefined, signal);
}

export function measureLabelPhoto(
	printer: VersionedId,
	rotate: number,
	photo: Blob,
	signal?: AbortSignal
) {
	return upload<Measurement>(
		'/labels/measure',
		photo,
		{ id: printer.id, version: printer.version, rotate },
		'POST',
		undefined,
		signal
	);
}

export function labelImageBytes(id: string, signal?: AbortSignal) {
	return requestBlob('/labels/images/' + encodeURIComponent(id), { signal });
}

export function discardLabelImage(id: string): Promise<void> {
	return request('DELETE', '/labels/images/' + encodeURIComponent(id));
}

export function previewLabel(body: LabelRequest, signal?: AbortSignal): Promise<LabelPreview> {
	return request('POST', '/labels/preview', { body, signal });
}

export function labelPreviewPage(body: LabelPage, signal?: AbortSignal): Promise<LabelPreview> {
	return request('POST', '/labels/preview/page', { body, signal });
}

/** Одно нажатие — один ключ. После потери ответа получаем квитанцию той же операции. */
export async function submitLabel(input: LabelSubmission): Promise<LabelJob> {
	const sameSession = sessionGuard();
	const body = { ...input };
	async function send() {
		const result = await request<LabelJob>('POST', '/labels/jobs', { body });
		if (
			!Number.isSafeInteger(result?.id) ||
			result.id < 1 ||
			!result.status ||
			!Number.isSafeInteger(result.count) ||
			result.count < 1
		)
			throw new Error('Нет подтверждения от сервера. Сверьте историю печати');
		return result;
	}
	try {
		return await send();
	} catch (error) {
		if (!uncertainWrite(error) || !sameSession()) throw error;
		return send();
	}
}

export function labelHistory(signal?: AbortSignal): Promise<LabelJob[]> {
	return request('GET', '/labels/history', { signal });
}

export function clearLabelHistory(): Promise<void> {
	return request('DELETE', '/labels/history');
}

export function repeatLabel(body: LabelId): Promise<LabelRequest> {
	return request('POST', '/labels/jobs/repeat', { body });
}

export function cancelLabelJob(body: LabelCancel): Promise<LabelJob> {
	return request('POST', '/labels/jobs/cancel', { body });
}

export function resumeLabelJob(body: LabelResume): Promise<LabelJob> {
	return request('POST', '/labels/jobs/resume', { body });
}

export function labelQueue(body: LabelId, signal?: AbortSignal): Promise<LabelJob[]> {
	return request('POST', '/labels/queue', { body, signal });
}

export function labelPrinters(signal?: AbortSignal): Promise<LabelPrinter[]> {
	return request('GET', '/labels/printers', { signal });
}

export function saveLabelPrinter(body: LabelPrinterEdit): Promise<LabelPrinter> {
	// Старый сервер принимает только известные поля и не умеет печатать через драйвер.
	const { system, ...legacy } = body;
	return request('POST', '/labels/printers', { body: system ? body : legacy });
}

export function deleteLabelPrinter(input: VersionedId): Promise<void> {
	return request('DELETE', '/labels/printers/' + input.id, { query: { version: input.version } });
}

export function labelPairTicket(body: VersionedId): Promise<string> {
	return request('POST', '/labels/pair', { body });
}

export function revokeLabelExecutor(body: VersionedId): Promise<LabelPrinter> {
	return request('POST', '/labels/revoke', { body });
}

export function labelChallenge(body: LabelChallenge): Promise<string> {
	return request('POST', '/labels/challenge', { body });
}

export function localLabelPrinter(body: LabelLocal): Promise<LabelPrinter> {
	return request('POST', '/labels/local', { body });
}

export function confirmLabelInspection(body: LabelLocal): Promise<LabelPrinter> {
	return request('POST', '/labels/inspect', { body });
}

export function labelServiceTicket(body: LabelServiceRequest): Promise<string> {
	return request('POST', '/labels/service', { body });
}
