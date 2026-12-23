import type { DiagnosticListQuery } from '$api/DiagnosticListQuery';
import type { DiagnosticPage } from '$api/DiagnosticPage';
import type { DiagnosticOrderQuery } from '$api/DiagnosticOrderQuery';
import type { DiagnosticDecision } from '$api/DiagnosticDecision';
import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
import type { DiagnosticView } from '$api/DiagnosticView';
import type { DiagnosticTarget } from '$api/DiagnosticTarget';
import type { DiagnosticSeries } from '$api/DiagnosticSeries';
import type { DiagnosticSeriesQuery } from '$api/DiagnosticSeriesQuery';
import type { DiagnosticComparison } from '$api/DiagnosticComparison';
import type { DiagnosticCompareQuery } from '$api/DiagnosticCompareQuery';
import { request, requestFile, upload } from './client.js';

const root = '/diagnostics';
const target = (orderId: number | null): DiagnosticOrderQuery =>
	orderId === null ? {} : { order_id: orderId };

export const listDiagnostics = (query: DiagnosticListQuery = {}, signal?: AbortSignal) =>
	request<DiagnosticPage>('GET', root, { query, signal });

export const importDiagnostic = (file: File, orderId: number | null, signal?: AbortSignal) =>
	upload<DiagnosticReceipt>(root + '/import', file, target(orderId), 'POST', undefined, signal);

export const diagnosticView = (id: number, signal?: AbortSignal) =>
	request<DiagnosticView>('GET', `${root}/${id}`, { signal });

export const diagnosticTarget = (id: number, orderId: number | null, signal?: AbortSignal) =>
	request<DiagnosticTarget>('GET', `${root}/${id}/target`, { query: target(orderId), signal });

export const diagnosticSeries = (id: number, channel: number, signal?: AbortSignal) =>
	request<DiagnosticSeries>('GET', `${root}/${id}/series`, {
		query: { channel } satisfies DiagnosticSeriesQuery,
		signal
	});

export const compareDiagnostics = (
	before: number,
	after: number,
	orderId: number,
	signal?: AbortSignal
) =>
	request<DiagnosticComparison>('GET', `${root}/${before}/compare`, {
		query: { order_id: orderId, after } satisfies DiagnosticCompareQuery,
		signal
	});

export const diagnosticOriginal = (id: number, signal?: AbortSignal) =>
	requestFile(`${root}/${id}/original`, { signal });

export const decideDiagnostic = (id: number, body: DiagnosticDecision) =>
	request<DiagnosticReceipt>('POST', `${root}/${id}/decision`, { body });
