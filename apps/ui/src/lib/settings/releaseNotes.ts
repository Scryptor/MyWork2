type Line = {
	type: 'heading' | 'paragraph' | 'bullet' | 'warning';
	text: string;
};

export type Block = Line | { type: 'list'; items: string[] };

function blocks(lines: Line[]): Block[] {
	const result: Block[] = [];
	for (const line of lines) {
		if (line.type !== 'bullet') {
			result.push(line);
			continue;
		}
		const last = result.at(-1);
		if (last?.type === 'list') last.items.push(line.text);
		else result.push({ type: 'list', items: [line.text] });
	}
	return result;
}

function changes(notes: string): Line[] {
	const lines = notes
		.split('\n')
		.map((line) => line.trim())
		.filter(Boolean);
	// В старой квитанции или кэше может остаться вся страница GitHub, включая установщики.
	const page = /^#{1,6}\s+Скачать MyWork/i.test(lines[0] ?? '');
	const start = page
		? lines.findIndex((line) => /^#{1,6}\s+Что нового(?: в MyWork.*)?$/i.test(line))
		: 0;
	if (start < 0) return [];

	const result: Line[] = [];
	let downloads = false;
	for (const line of lines.slice(start)) {
		if (/^<details[\s>]/i.test(line)) downloads = true;
		if (downloads) {
			if (/<\/details>/i.test(line)) downloads = false;
			continue;
		}
		if (/^(?:<\/?(?:details|summary)>|\|)/i.test(line)) continue;
		const heading = /^#{1,6}\s+(.+)$/.exec(line)?.[1];
		if (heading) {
			if (/^MyWork\s+v?\d/i.test(heading)) continue;
			if (!result.length && /^Что нового(?: в MyWork.*)?$/i.test(heading)) continue;
			if (/^Как (?:обновиться|перейти с |получать следующие версии)/i.test(heading)) break;
			result.push({ type: 'heading', text: heading });
		} else if (/^[-*+]\s+/.test(line)) {
			result.push({ type: 'bullet', text: line.slice(1).trim() });
		} else if (/^>\s+/.test(line)) {
			result.push({ type: 'warning', text: line.slice(1).trim() });
		} else if (line !== '---') {
			result.push({ type: 'paragraph', text: line });
		}
	}
	return result;
}

/** До первого раздела автор даёт короткую выжимку. Старые заметки начинались с абзаца. */
export function releaseNotes(notes: string, compact: boolean) {
	const lines = changes(notes);
	if (!compact) return { main: blocks(lines), more: [], preview: null };
	const main: Line[] = [];
	const more: Line[] = [];
	let details = false;
	let count = 0;
	for (const line of lines) {
		if (line.type === 'warning') {
			main.push(line);
			continue;
		}
		if ((line.type === 'heading' && main.length > 0) || count >= 4) details = true;
		if (details) more.push(line);
		else {
			main.push(line);
			if (line.type !== 'heading') count++;
			if (line.type === 'paragraph') details = true;
		}
	}
	// У старых выпусков вводный абзац или один пункт списка иногда занимал всё окно.
	const preview = main.map((line) => {
		if (line.type === 'warning' || line.text.length <= 240) return line;
		const lead = line.text
			.slice(0, 240)
			.replace(/\s+\S*$/, '')
			.replaceAll('**', '')
			.replaceAll('`', '');
		return { ...line, text: lead + '…' };
	});
	const shortened = preview.some((line, i) => line !== main[i]);
	return { main: blocks(main), more: blocks(more), preview: shortened ? blocks(preview) : null };
}
