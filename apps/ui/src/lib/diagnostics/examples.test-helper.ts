import type { DiagnosticChannel } from '$api/DiagnosticChannel';
import type { DiagnosticComparison } from '$api/DiagnosticComparison';
import type { DiagnosticReceipt } from '$api/DiagnosticReceipt';
import type { DiagnosticSeries } from '$api/DiagnosticSeries';
import type { DiagnosticView } from '$api/DiagnosticView';

export const stamp = '2026-10-24T11:24:11';
export function receipt(id = 3, orderId: number | null = null): DiagnosticReceipt {
	return {
		id,
		report_id: 'report-' + id,
		version: 1,
		revision: 1,
		sha256: 'ab'.repeat(32),
		size: 12345,
		state: orderId ? 'accepted' : 'pending',
		source: 'lan',
		target: { kind: 'number', id: 1050 },
		order_id: orderId,
		received_at: stamp,
		decided_at: orderId ? stamp : null,
		decided_by: orderId ? 'Мастер' : null,
		note: null,
		summary: {
			stage: id === 3 ? 'after' : 'before',
			captured_at: stamp,
			progress: 'completed',
			app_version: '0.2.0',
			order: { kind: 'number', id: 1050 },
			model: 'Orion N15',
			serial: null,
			demo: true,
			full: false,
			protected: false,
			attempts: 2,
			channels: 1
		}
	};
}

export function channel(max = 74, index = 0): DiagnosticChannel {
	return {
		index,
		device: '№2 · CPU',
		metric: 'cpu_temp',
		label: 'Температура процессора',
		unit: '°C',
		source: 'Датчик CPU',
		start_ms: 200,
		duration_ms: 3000,
		valid: 2,
		gaps: 1,
		min: 40.25,
		mean: (max + 40.25) / 2,
		max
	};
}
export function series(max = 74, index = 0): DiagnosticSeries {
	return {
		channel: channel(max, index),
		phases: [
			{ label: 'Покой', start_ms: 0, end_ms: 1000, completed: true },
			{ label: 'Нагрузка', start_ms: 1000, end_ms: 3000, completed: false }
		],
		points: [
			{ ms: 0, value: 40.25 },
			{ ms: 1000, value: null },
			{ ms: 2000, value: max }
		]
	};
}
export function report(id = 3, orderId: number | null = null): DiagnosticView {
	const check = {
		title: 'Клавиатура',
		device_number: null,
		location: null,
		attempt: 1,
		at_ms: 250,
		method: 'Мастер',
		status: 'Не работает',
		tone: 'problem' as const,
		latest: false,
		confirmed: true,
		details: [{ label: 'Не сработали', value: 'Enter, F13', tone: 'problem' as const }],
		note: 'С правой стороны'
	};
	return {
		receipt: receipt(id, orderId),
		note: 'Проверить после чистки',
		started_at: stamp,
		elapsed_ms: 5000,
		highlights: [{ label: 'Проблемная клавиша', value: 'Enter', tone: 'problem' }],
		groups: [],
		devices: [
			{
				number: 1,
				name: 'Адаптер Bluetooth',
				status: 'Нет драйвера',
				has_driver: false,
				problem_code: 28,
				tone: 'problem',
				details: [{ label: 'Код проблемы', value: '28', tone: 'problem' }]
			}
		],
		properties: [
			{
				device_number: 1,
				label: 'Идентификатор',
				value: 'TEST-DEVICE',
				source: 'Windows',
				missing: false
			}
		],
		checks: [
			check,
			{
				...check,
				attempt: 2,
				at_ms: 1000,
				status: 'Пропущено',
				tone: 'muted',
				latest: true,
				confirmed: false,
				details: [],
				note: ''
			}
		],
		run: 'Тест не запускался',
		profile: [],
		history: [],
		events: [],
		channels: [channel()]
	};
}

export function comparison(id = 1): DiagnosticComparison {
	return {
		before: receipt(id, 1050),
		after: receipt(),
		issues: [],
		needs_confirmation: false,
		conditions: [
			{
				title: 'Питание',
				before: 'Сеть',
				after: 'Батарея',
				note: 'Изменилось питание',
				tone: 'warning'
			}
		],
		checks: [
			{
				title: 'USB-A слева',
				before: 'Нет связи',
				after: 'Проверка пропущена',
				note: 'Нет нового результата',
				tone: 'muted'
			}
		],
		devices: [],
		smart: [],
		metrics: [
			{ before: channel(96), after: channel(74), delta: -22, reason: null },
			{
				before: { ...channel(82, 1), device: '№3 · GPU', label: 'Температура видеокарты' },
				after: null,
				delta: null,
				reason: 'Нет показаний второго датчика'
			}
		]
	};
}
