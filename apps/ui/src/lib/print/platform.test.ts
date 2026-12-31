import { mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, describe, expect, it } from 'vitest';
import { resetSession } from '#lib/app/session-reset.js';
import { snapshot, resetSupport } from '#lib/support/journal.js';
import { leaveDesktop } from '#lib/platform/fake-desktop.js';
import {
	canPrintDirectly,
	listPrinters,
	printFormat,
	printerDpi,
	printPages,
	printPdf,
	type PrinterInfo
} from './platform.js';

// Команды настольной программы принимают выбранное имя принтера и аргументы в camelCase.

afterEach(leaveDesktop);

/** The desktop program with these printers: records every command and its arguments. */
function desktop(printers: PrinterInfo[], fail?: { command: string; error: string }) {
	const calls: [string, unknown][] = [];
	mockIPC((cmd, args) => {
		calls.push([cmd, args]);
		if (fail && cmd === fail.command) throw fail.error;
		if (cmd === 'list_printers') return printers;
		if (cmd === 'print_format') return 'pdf';
		if (cmd === 'printer_dpi') return 600;
		return null;
	});
	return calls;
}

const PRINTERS: PrinterInfo[] = [
	{ name: 'Акты HP', is_default: false },
	{ name: 'Наклейки Xprinter', is_default: true }
];

it('в диагностику попадает только количество системных очередей', async () => {
	resetSupport();
	desktop(PRINTERS);
	expect(await listPrinters()).toEqual(PRINTERS);
	const report = JSON.stringify(snapshot());
	expect(report).toContain('Принтеров · 2');
	for (const printer of PRINTERS) expect(report).not.toContain(printer.name);
	resetSupport();
});

describe('in a browser', () => {
	it('there is no direct printing, and a command says why instead of failing on the bridge', async () => {
		expect(canPrintDirectly()).toBe(false);
		await expect(listPrinters()).rejects.toThrow(
			'Печать на принтер — только в программе для компьютера'
		);
		await expect(
			printPdf({ printer: 'Акты HP', pdfBase64: 'JVBERg==', copies: 1, mediaMm: null })
		).rejects.toThrow('Печать на принтер — только в программе для компьютера');
	});
});

describe('in the desktop program', () => {
	it('смена сеанса при загрузке моста останавливает PDF и растр до IPC', async () => {
		const calls = desktop(PRINTERS);
		const pdf = printPdf({ printer: 'Акты HP', pdfBase64: 'JVBERg==', copies: 1, mediaMm: null });
		const png = printPages({
			printer: 'Акты HP',
			pagesBase64: ['iVBORw0KGgo='],
			dpi: 300,
			widthMm: 297,
			heightMm: 210,
			label: false,
			copies: 1
		});
		resetSession();
		await Promise.allSettled([pdf, png]);
		expect(calls).toEqual([]);
	});

	it('lists the printers and the format the system prints', async () => {
		const calls = desktop(PRINTERS);
		expect(canPrintDirectly()).toBe(true);
		expect(await listPrinters()).toEqual(PRINTERS);
		expect(await printFormat()).toBe('pdf');
		expect(calls.map(([cmd]) => cmd)).toEqual(['list_printers', 'print_format']);
	});

	it('prints a PDF on the chosen printer with the camelCase arguments of the command', async () => {
		const calls = desktop(PRINTERS);
		await printPdf({ printer: 'Акты HP', pdfBase64: 'JVBERg==', copies: 2, mediaMm: [58, 40] });
		expect(calls).toEqual([
			['print_pdf', { printer: 'Акты HP', pdfBase64: 'JVBERg==', copies: 2, mediaMm: [58, 40] }]
		]);
	});

	it('передаёт цветность в задание, не меняя принтер', async () => {
		const calls = desktop(PRINTERS);
		const pdf = {
			printer: 'Акты HP',
			pdfBase64: 'JVBERg==',
			copies: 1,
			mediaMm: null,
			color: 'color'
		} as const;
		const png = {
			printer: 'Акты HP',
			pagesBase64: ['iVBORw0KGgo='],
			dpi: 300,
			widthMm: 210,
			heightMm: 297,
			label: false,
			copies: 1,
			color: 'monochrome' as const
		};
		await printPdf(pdf);
		await printPages(png);
		expect(calls).toEqual([
			['print_pdf', pdf],
			['print_pages', png]
		]);
	});

	it('запрашивает разрешение только выбранного принтера', async () => {
		const calls = desktop(PRINTERS);
		expect(await printerDpi('Акты HP')).toBe(600);
		expect(calls).toEqual([['printer_dpi', { printer: 'Акты HP' }]]);
	});

	it('prints pages with their resolution and sheet size', async () => {
		const calls = desktop(PRINTERS);
		await printPages({
			printer: 'Наклейки Xprinter',
			pagesBase64: ['iVBORw0KGgo='],
			dpi: 203,
			widthMm: 58,
			heightMm: 40,
			label: true,
			copies: 1
		});
		expect(calls).toEqual([
			[
				'print_pages',
				{
					printer: 'Наклейки Xprinter',
					pagesBase64: ['iVBORw0KGgo='],
					dpi: 203,
					widthMm: 58,
					heightMm: 40,
					label: true,
					copies: 1
				}
			]
		]);
	});

	it('the error of the program (a Russian string) becomes an Error with that text', async () => {
		desktop(PRINTERS, { command: 'print_pdf', error: 'Принтер «Акты HP» не найден' });
		const failure = printPdf({
			printer: 'Акты HP',
			pdfBase64: 'JVBERg==',
			copies: 1,
			mediaMm: null
		});
		await expect(failure).rejects.toBeInstanceOf(Error);
		await expect(failure).rejects.toThrow('Принтер «Акты HP» не найден');
	});
});
