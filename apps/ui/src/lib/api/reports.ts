import type { ReceiptsReport } from '$api/ReceiptsReport';
import type { ReceiptsReportQuery } from '$api/ReceiptsReportQuery';
import type { DebtReport } from '$api/DebtReport';
import type { HandoffDetailsQuery } from '$api/HandoffDetailsQuery';
import type { HandoffPage } from '$api/HandoffPage';
import type { HandoffReport } from '$api/HandoffReport';
import type { HandoffReportQuery } from '$api/HandoffReportQuery';
import type { MovesReport } from '$api/MovesReport';
import type { MovesReportQuery } from '$api/MovesReportQuery';
import type { FinanceHistory } from '$api/FinanceHistory';
import type { FinanceChange } from '$api/FinanceChange';
import type { OrderReportDetails } from '$api/OrderReportDetails';
import type { OrderReport } from '$api/OrderReport';
import type { OrderReportQuery } from '$api/OrderReportQuery';
import type { StockReport } from '$api/StockReport';
import type { StockReportFilter } from '$api/StockReportFilter';
import { downloadBlob } from '#lib/platform/download.js';
import { request, requestFile } from './client.js';

/** The name of the file when the server gave none. */
const UNNAMED_REPORT = 'report.xlsx';

/** The report of the issued orders; `signal` calls a request off when the view has changed. */
export const orderReport = (query: OrderReportQuery, signal?: AbortSignal) =>
	request<OrderReport>('GET', '/reports/orders', { query, signal });

export const previewOrderFinance = (
	query: OrderReportQuery,
	body: FinanceChange,
	signal?: AbortSignal
) => request<OrderReport>('POST', '/reports/orders/finance/preview', { query, body, signal });

export const saveOrderFinance = (body: FinanceChange) =>
	request<FinanceHistory>('PUT', '/reports/orders/finance', { body });

export const handoffReport = (query: HandoffReportQuery, signal?: AbortSignal) =>
	request<HandoffReport>('GET', '/reports/handoffs', { query, signal });

export const handoffDetails = (query: HandoffDetailsQuery, signal?: AbortSignal) =>
	request<HandoffPage>('GET', '/reports/handoffs/details', { query, signal });

/** The same report as a file of Excel, given to the user under the name the server chose. */
export async function downloadOrderReport(query: OrderReportQuery): Promise<void> {
	const file = await requestFile('/reports/orders/xlsx', { query });
	downloadBlob(file.filename ?? UNNAMED_REPORT, file.blob);
}

/** The transfers of orders between the points; `signal` calls a request off when the view has changed. */
export const movesReport = (query: MovesReportQuery, signal?: AbortSignal) =>
	request<MovesReport>('GET', '/reports/moves', { query, signal });

/** Заказы выбранного столбика с суммами по правилам отчёта. */
export const orderReportDetails = (query: OrderReportQuery, signal?: AbortSignal) =>
	request<OrderReportDetails>('GET', '/reports/orders/details', { query, signal });

/** Долги по выданным заказам за все периоды и отдельные строки для сверки. */
export const debtReport = (signal?: AbortSignal) =>
	request<DebtReport>('GET', '/reports/debts', { signal });

/** Поступления за период группируются по фактическому дню оплаты. */
export const receiptsReport = (query: ReceiptsReportQuery, signal?: AbortSignal) =>
	request<ReceiptsReport>('GET', '/reports/receipts', { query, signal });

export const stockReport = (query: StockReportFilter, signal?: AbortSignal) =>
	request<StockReport>('GET', '/reports/stock', { query, signal });
