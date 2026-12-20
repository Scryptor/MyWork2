// Проверки общие для доверенного Mac и защищённого задания подписи Linux.
import { createHash } from 'node:crypto';
import { formats, repository } from './update-release.mjs';

export const hash = value => createHash('sha256').update(value).digest('hex');
export function check(ok, message) {
	if (!ok) throw new Error(message);
}

export function serverFiles(version) {
	return [
		['10', 'windows_x64.zip', 'Windows x64 (.zip)'],
		['11', 'linux_x64.tar.gz', 'Linux x64 (.tar.gz)'],
		['12', 'macos_arm64.tar.gz', 'Mac с Apple Silicon (.tar.gz)']
	].map(([n, suffix, system]) => ({
		name: n + '-MyWork-Server_' + version + '_' + suffix,
		label: n + ' · Выделенный сервер для ' + system
	}));
}

export function macFiles(version) {
	const [dmg, update] = formats(version)['macos-universal'].map(item => ({
		name: item.number + '-' + item.name, label: item.number + ' · ' + item.label
	}));
	return [dmg, serverFiles(version)[2], update];
}

const expected = [
	'Получить заметки для подписанных сборок', 'windows-x64', 'linux-x64',
	'server-packages / Сверить тег и версии сервера и интерфейса',
	'server-packages / Образ сервера · Linux amd64', 'server-packages / Сервер · linux_x64',
	'server-packages / Сервер · windows_x64'
];

export function verifyBuild({ sha, build }, run, jobs) {
	check(run.repository?.full_name === repository && run.head_repository?.full_name === repository &&
		run.id === build && run.head_sha === sha && run.head_branch === 'main' && run.event === 'workflow_dispatch' &&
		run.status === 'completed' && run.path === '.github/workflows/desktop-release.yml',
		'Ожидается завершённая сборка основного репозитория из main на коммите тега');
	const indexed = new Map(jobs.map(job => [job.name, job]));
	check(indexed.size === jobs.length && jobs.every(job => job.head_sha === sha && job.run_id === build),
		'Дубликат или задание из другой сборки');
	const successful = name => {
		const job = indexed.get(name);
		check(job?.conclusion === 'success' && job.steps?.some(step => step.conclusion === 'success'),
			'Нет успешного задания «' + name + '»');
	};
	expected.forEach(successful);
	for (const name of ['windows-x64', 'linux-x64']) {
		check(indexed.get(name).steps.some(s => s.conclusion === 'success' && s.name.includes('подписать')),
			'Пропущена подпись пакета ' + name);
	}
	check(run.conclusion === 'success', 'В исходном запуске есть ошибки или непроверенные задания');
	jobs.forEach(job => successful(job.name));
}

export function verifyTools({ head, main, status }) {
	check(head === main, 'Для выпуска нужны инструменты из актуальной main');
	check(status === '', 'В инструментах выпуска есть локальные правки');
}

export function verifyChanges(paths) {
	for (const path of paths) {
		check(path === 'AGENTS.md' || path === 'docs/update-release.md' ||
			/^docs\/superpowers\/(plans|specs)\/[\w.-]+\.md$/.test(path) ||
			/^\.github\/workflows\/(ci|desktop-release|server-release|sign-release)\.yml$/.test(path) ||
			/^apps\/desktop\/scripts\/((versions|update-release|mac-release|release-inputs|release-files|release-workflows|sign-release|release-github)(\.test)?\.mjs|(build|verify)-macos\.sh|package-server\.py)$/.test(path),
			'После тега изменился файл вне инструментов выпуска — ' + path);
	}
}

export function verifyDraft({ version, notes }, draft) {
	check(Number.isSafeInteger(draft.id) && draft.id > 0 && draft.draft === true &&
		draft.prerelease === version.includes('-') && draft.tag_name === 'v' + version &&
		draft.body === notes && Array.isArray(draft.assets), 'Проверьте черновик, тег, канал и заметки для программы');
}

export function fingerprint(input, draft) {
	verifyDraft(input, draft);
	const { version, sha, build, publicKey, notes } = input;
	const expected = macFiles(version);
	check(draft.assets.length === expected.length, 'В черновике должны быть ровно три пакета Mac');
	const files = expected.map(({ name, label }) => {
		const asset = draft.assets.find(a => a.name === name);
		check(asset && asset.label === label && asset.state === 'uploaded' &&
			Number.isSafeInteger(asset.id) && asset.id > 0 &&
			Number.isSafeInteger(asset.size) && asset.size > 0 && asset.size <= 512 * 1024 ** 2 &&
			/^sha256:[a-f0-9]{64}$/.test(asset.digest), 'Проверьте файл ' + name);
		return [name, asset.id, asset.size, asset.digest];
	});
	return hash(JSON.stringify({
		repository, version, sha, build, draft: draft.id, key: hash(publicKey), notes: hash(notes), files
	}));
}
