// @vitest-environment node
import { describe, expect, it, vi } from 'vitest';
import type { Template } from '$api/Template';
import type { TemplateFile } from '$api/TemplateFile';
import { newBlock } from './defaults.js';
import { ApiError } from '#lib/api/client.js';
import { readTemplateFile } from './file.js';

// A `.mwtemplate` file the user picked: what is not JSON or has the wrong format is «не файл шаблона»,
// a newer version is its own mistake, a model the document does not take lists the server's texts.

const template = { kind: 'warranty_intake_act' } as Template;
const invalid = (...fields: [string, string][]) =>
	new ApiError(422, 'validation', 'Ошибка', {
		code: 'validation',
		message: 'Ошибка',
		fields: fields.map(([field, message]) => ({ field, code: 'invalid', message })),
		current_version: null,
		permission: null,
		retry_after_secs: null,
		diagnostics: []
	});

describe('readTemplateFile', () => {
	it('sends the parsed file and gives the template back', async () => {
		const send = vi.fn(async () => template);
		const r = await readTemplateFile('warranty_intake_act', '{"format":"mwtemplate"}', send);
		expect(r).toEqual({ ok: true, template });
		expect(send).toHaveBeenCalledWith('warranty_intake_act', { format: 'mwtemplate' });
	});

	it('keeps v7 print options and blocks without print when importing into another act', async () => {
		const file = {
			format: 'mwtemplate',
			format_version: 7,
			template: {
				kind: 'intake_act',
				layout: 'two_across',
				page: { size: 'a4', landscape: true, margins_mm: { top: 6, right: 6, bottom: 0, left: 6 } },
				font_size_pt: 8,
				blocks: [
					{
						...newBlock('text'),
						print: {
							band: false,
							keep_next: true,
							before_mm: 0.5,
							terms: { group: 'intake', part: 'heading' }
						}
					},
					newBlock('fields')
				]
			}
		} satisfies TemplateFile;
		const result = await readTemplateFile(
			'warranty_intake_act',
			JSON.stringify(file),
			async (kind, parsed) => ({
				...(parsed as TemplateFile).template,
				kind
			})
		);
		expect(result).toEqual({
			ok: true,
			template: { ...file.template, kind: 'warranty_intake_act' }
		});
	});

	it('text that is not JSON is not a template file, and nothing is sent', async () => {
		const send = vi.fn(async () => template);
		expect(await readTemplateFile('warranty_intake_act', 'not json', send)).toEqual({
			ok: false,
			problem: 'not_template'
		});
		expect(send).not.toHaveBeenCalled();
	});

	it('the field `format` is not a template file', async () => {
		const r = await readTemplateFile('warranty_intake_act', '{}', async () => {
			throw invalid(['format', 'x']);
		});
		expect(r).toEqual({ ok: false, problem: 'not_template' });
	});

	it('the field `format_version` is a newer program', async () => {
		const r = await readTemplateFile('warranty_intake_act', '{"format_version":8}', async () => {
			throw invalid(['format_version', 'x']);
		});
		expect(r).toEqual({ ok: false, problem: 'newer' });
	});

	it('other fields are listed with the server texts', async () => {
		const r = await readTemplateFile('warranty_intake_act', '{}', async () => {
			throw invalid(['blocks[0].mm', 'Отступ слишком большой'], ['file', 'Файл повреждён']);
		});
		expect(r).toEqual({
			ok: false,
			problem: 'misfit',
			messages: ['Отступ слишком большой', 'Файл повреждён']
		});
	});

	it('lists where the mistake is: the block or the page', async () => {
		const file = {
			format: 'mwtemplate',
			template: {
				blocks: [
					{ copies: 'both', body: { type: 'spacer', mm: 3 } },
					{
						copies: 'both',
						body: { type: 'text', text: 'Гарантия', size_pt: null, bold: false, align: 'left' }
					}
				]
			}
		};
		const r = await readTemplateFile('warranty_intake_act', JSON.stringify(file), async () => {
			throw invalid(
				['blocks.1.size_pt', 'Значение вне допустимого диапазона'],
				['page.margins_mm', 'Поля велики'],
				['blocks.9.text', 'Нет такого']
			);
		});
		expect(r).toEqual({
			ok: false,
			problem: 'misfit',
			messages: [
				'Текст · Гарантия: Значение вне допустимого диапазона',
				'Страница: Поля велики',
				'Нет такого'
			]
		});
	});

	it('a file that is not shaped like a template still lists the plain texts', async () => {
		const r = await readTemplateFile('warranty_intake_act', '[1]', async () => {
			throw invalid(['blocks.0.text', 'Слишком длинный текст']);
		});
		expect(r).toEqual({ ok: false, problem: 'misfit', messages: ['Слишком длинный текст'] });
	});

	it('another failure is not a problem of the file: it is thrown', async () => {
		const down = new ApiError(0, 'network', 'нет связи', null);
		await expect(
			readTemplateFile('warranty_intake_act', '{}', async () => {
				throw down;
			})
		).rejects.toBe(down);
	});
});

it.each([1_048_575, 1_048_576, 1_048_577])(
	'проверяет исходный размер в UTF-8 до разбора JSON — %i байт',
	async (size) => {
		const json = '{"текст":"Гарантия"}';
		const text = json + ' '.repeat(size - Buffer.byteLength(json));
		const send = vi.fn(async () => template);
		const result = await readTemplateFile('issue_act', text, send);
		if (size > 1_048_576) {
			expect(result).toEqual({ ok: false, problem: 'too_large' });
			expect(send).not.toHaveBeenCalled();
		} else {
			expect(result).toEqual({ ok: true, template });
			expect(send).toHaveBeenCalledOnce();
		}
	}
);
