import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import ReleaseNotes from './ReleaseNotes.svelte';
import { releasePage } from '#lib/platform/updates.js';

it('показывает главное и предупреждение сразу, подробности открывает без сети', async () => {
	const notes = [
		'# MyWork 0.1.2',
		'- **Папки заказов.** Храните схемы в заказе.',
		'- Расчёт и платежи собраны вместе.',
		'> **Важно.** Папки не входят в обычную копию.',
		'## Работа с папками',
		'Перетащите файл в окно.',
		'## Как обновиться',
		'Запустите установщик.'
	].join('\r\n');
	const view = render(ReleaseNotes, { notes, compact: true });
	expect(screen.getByText('Папки заказов.')).toBeVisible();
	expect(screen.getByRole('status')).toHaveTextContent('Важно. Папки не входят в обычную копию.');
	expect(screen.getAllByRole('listitem')).toHaveLength(2);
	expect(screen.queryByText('Перетащите файл в окно.')).toBeNull();
	await userEvent.click(screen.getByText('Все изменения'));
	expect(screen.getByText('Перетащите файл в окно.')).toBeVisible();
	expect(view.container).not.toHaveTextContent(/MyWork 0\.1\.2|Как обновиться|установщик/);
	await userEvent.click(screen.getByText('Все изменения'));
	expect(screen.queryByText('Перетащите файл в окно.')).toBeNull();
});

it('отделяет изменения от старой страницы с загрузками, таблицами и разделами для серверов', () => {
	const notes = [
		'## Скачать MyWork 0.1.2',
		'Выберите один файл для своего компьютера.',
		'| Windows | [Скачать](https://example.test/a.exe) |',
		'<details>',
		'<summary>Для администраторов</summary>',
		'Сервер для Linux',
		'</details>',
		'---',
		'## Что нового в MyWork 0.1.2',
		'Схемы можно хранить в заказе.',
		'## Папки заказов',
		'Создавайте подпапки.'
	].join('\n');
	const view = render(ReleaseNotes, { notes });
	expect(screen.getByText('Схемы можно хранить в заказе.')).toBeVisible();
	expect(screen.getByRole('heading', { name: 'Папки заказов' })).toBeVisible();
	expect(view.container).not.toHaveTextContent(
		/Скачать|Выберите|Windows|Сервер|details|---|Что нового/
	);
});

it('не выводит таблицу вместо отсутствующих заметок', () => {
	const view = render(ReleaseNotes, {
		notes: '## Скачать MyWork 0.1.0\n| Windows | Mac |\n| --- | --- |',
		compact: true
	});
	expect(view.container).toHaveTextContent('Список изменений доступен на странице выпуска.');
	expect(view.container).not.toHaveTextContent(/Windows|Все изменения/);
});

it('заголовок подробностей не удаляет само описание и предупреждение перед ним', async () => {
	const notes = '# MyWork 0.1.3\n- Печать\n> Сверьте формат.\n## Что нового\nТеперь есть А5.';
	render(ReleaseNotes, { notes, compact: true });
	expect(screen.getByText('Печать')).toBeVisible();
	expect(screen.getByText('Сверьте формат.')).toBeVisible();
	await userEvent.click(screen.getByText('Все изменения'));
	expect(screen.getByText('Теперь есть А5.')).toBeVisible();
});

it('длинное вступление можно дочитать по запросу, даже если в выпуске один абзац', async () => {
	const notes = 'Откройте карточку заказа. '.repeat(40) + 'Завершите выдачу.';
	const view = render(ReleaseNotes, { notes, compact: true });
	expect(view.container).toHaveTextContent('Откройте карточку заказа.');
	expect(view.container).not.toHaveTextContent('Завершите выдачу.');
	await userEvent.click(screen.getByText('Все изменения'));
	expect(view.container).toHaveTextContent(notes);
});

it('не выводит разметку загрузок из неполной страницы GitHub', () => {
	const notes =
		'Печать работает быстрее.\n<details>\n<summary>Файлы</summary>\n| Windows | ОС |\n</details>\n---';
	const view = render(ReleaseNotes, { notes });
	expect(view.container).toHaveTextContent('Печать работает быстрее.');
	expect(view.container).not.toHaveTextContent(/Windows|details|summary|---/);
});

it('сворачивает длинный список без потери пунктов и не прячет важное сообщение', async () => {
	const notes =
		Array.from({ length: 12 }, (_, i) => '- Пункт ' + (i + 1)).join('\n') + '\n> Сохраните копию.';
	render(ReleaseNotes, { notes, compact: true });
	expect(screen.getAllByRole('listitem')).toHaveLength(4);
	expect(screen.getByText('Сохраните копию.')).toBeVisible();
	await userEvent.click(screen.getByText('Все изменения'));
	expect(screen.getAllByRole('listitem')).toHaveLength(12);
});

it('показывает заголовки, список, выделение и код, не запускает HTML и ссылки из заметок', () => {
	const notes =
		'## Печать\n\n- **Сумма** в акте\n- Поле `total`\n<script>alert(1)</script>\n[Внешняя](javascript:window.close())\n![Картинка](https://example.test/a.png)';
	const view = render(ReleaseNotes, { notes });
	expect(screen.getByRole('heading', { name: 'Печать' })).toBeVisible();
	expect(screen.getAllByRole('listitem')).toHaveLength(2);
	expect(screen.getByText('Сумма').tagName).toBe('STRONG');
	expect(screen.getByText('total').tagName).toBe('CODE');
	expect(view.container.querySelector('script,img,a')).toBeNull();
});

it('открывает только страницу выпуска проекта', () => {
	const root = 'https://github.com/Scryptor/MyWork2/releases';
	expect(releasePage(root + '/tag/v0.1.0-rc.2')).toBe(root + '/tag/v0.1.0-rc.2');
	for (const bad of [
		'javascript:window.close()',
		'https://example.test/',
		root + '/tag/../other'
	]) {
		expect(releasePage(bad)).toBe(root);
	}
});
