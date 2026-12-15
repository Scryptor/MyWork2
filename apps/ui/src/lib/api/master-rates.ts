import type { MasterRateChange } from '$api/MasterRateChange';
import type { MasterRateHistory } from '$api/MasterRateHistory';
import type { MasterRatesQuery } from '$api/MasterRatesQuery';
import { request } from './client.js';

function query(masterId?: number): MasterRatesQuery | undefined {
	return masterId === undefined ? undefined : { master_user_id: masterId };
}

export const getMasterRates = (masterId?: number, signal?: AbortSignal) =>
	request<MasterRateHistory>('GET', '/master-rates', { query: query(masterId), signal });

export const changeMasterRate = (masterId: number | undefined, body: MasterRateChange) =>
	request<MasterRateHistory>('PUT', '/master-rates', { query: query(masterId), body });
