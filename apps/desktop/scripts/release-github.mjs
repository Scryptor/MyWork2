// Общий вход на доверенном Mac и в задании Linux. Для скачивания закрытый ключ не нужен.
import { execFileSync } from 'node:child_process';
import { closeSync, existsSync, lstatSync, openSync, readFileSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { fileHash, releaseConfig, repository } from './update-release.mjs';
import { check, verifyBuild, verifyChanges, verifyDraft, verifyTools } from './release-inputs.mjs';

const base = 'repos/' + repository + '/';
const command = (name, ...args) => execFileSync(name, args, { encoding: 'utf8', maxBuffer: 32 * 1024 ** 2 });
const git = (...args) => command('git', ...args);
const api = path => JSON.parse(command('gh', 'api', '--hostname', 'github.com', base + path));
const positive = n => Number.isSafeInteger(n) && n > 0;
const commit = s => /^[a-f0-9]{40}$/.test(s);
const validDigest = s => /^sha256:[a-f0-9]{64}$/.test(s);

export function id(value) {
	check(/^[1-9][0-9]*$/.test(value) && positive(Number(value)), 'Укажите положительный целый номер');
	return Number(value);
}

function changedPaths(sha, head, read) {
	check(commit(sha) && commit(head), 'Неизвестен коммит инструментов выпуска');
	read('merge-base', '--is-ancestor', sha, head);
	return read('diff', '--name-only', '-z', '--no-renames', sha, head, '--').split('\0').filter(Boolean);
}

export function verifyHead(sha, head, read = git) {
	verifyChanges(changedPaths(sha, head, read));
}

export function sameTools(built, head, read = git) {
	const message = 'Инструменты сборки изменились. Соберите комплект Mac заново';
	let paths;
	try {
		paths = changedPaths(built, head, read);
	} catch (cause) {
		throw new Error(message, { cause });
	}
	// После исправления самой проверки её можно повторить на тех же файлах.
	check(!paths.includes('apps/desktop/scripts/build-macos.sh') &&
		!paths.includes('apps/desktop/scripts/diagnostics-kit.mjs') &&
		!paths.includes('apps/desktop/scripts/package-server.py'), message);
}

function trustedHead() {
	const main = api('git/ref/heads/main').object.sha;
	const head = git('rev-parse', 'HEAD').trim();
	const status = git('status', '--porcelain', '--untracked-files=all', '--', ':(top)apps/desktop/scripts');
	verifyTools({ head, main, status });
	return head;
}

export function signingRun(run, number) {
	check(run.repository?.full_name === repository && run.head_repository?.full_name === repository &&
		run.id === number && run.head_branch === 'main' && commit(run.head_sha) &&
		run.event === 'workflow_dispatch' && run.path === '.github/workflows/sign-release.yml' &&
		run.status === 'completed' && run.conclusion === 'success', 'Не подтверждён запуск подписи из main');
}

export function getSigningRun(input, number) {
	const run = api('actions/runs/' + id(number));
	signingRun(run, number);
	verifyHead(input.sha, run.head_sha);
	return run;
}

export function context({ tag, build, publicKey, head }) {
	check(/^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$/.test(tag), 'Ожидается тег выпуска');
	const sha = git('rev-parse', '--verify', 'refs/tags/' + tag + '^{commit}').trim();
	const current = git('rev-parse', 'HEAD').trim();
	check(current === head, 'Версия инструментов не соответствует коммиту main');
	verifyHead(sha, current);
	let ref = api('git/ref/tags/' + tag).object;
	if (ref.type === 'tag') ref = api('git/tags/' + ref.sha).object;
	check(ref.type === 'commit' && ref.sha === sha, 'Локальный тег отличается от GitHub');
	const { version } = JSON.parse(git('show', sha + ':apps/desktop/src-tauri/tauri.conf.json'));
	const run = api('actions/runs/' + id(build));
	const { jobs, total_count } = api('actions/runs/' + build + '/jobs?per_page=100');
	check(jobs.length === total_count && positive(run.run_number), 'Неполный список заданий сборки');
	const input = { tag, version, publicKey, sha, build, run,
		notes: git('show', sha + ':docs/releases/' + version + '.md') };
	verifyBuild(input, run, jobs);
	releaseConfig({ repository: run.repository.full_name, ref: 'refs/heads/' + run.head_branch, sha: run.head_sha,
		tagSha: sha, version, tag, publicKey });
	return input;
}

// Для локальной сборки достаточно номера уже созданного выпуска. Никаких запусков на GitHub.
export function findMacRun(sha, chosen, read = api) {
	check(commit(sha), 'Неверный коммит тега');
	const number = chosen === undefined ? null : id(chosen);
	const list = number ? { workflow_runs: [read('actions/runs/' + number)], total_count: 1 } :
		read('actions/workflows/desktop-release.yml/runs?branch=main&event=workflow_dispatch&head_sha=' + sha + '&per_page=100');
	check(list.total_count === list.workflow_runs.length, 'Укажите ID исходного запуска вторым аргументом');
	const drafts = list.workflow_runs.filter(run => {
		if (!run || run.head_sha !== sha || run.head_branch !== 'main' || run.event !== 'workflow_dispatch' ||
			run.repository?.full_name !== repository || run.head_repository?.full_name !== repository ||
			run.path !== '.github/workflows/desktop-release.yml' || !positive(run.id) || !positive(run.run_number) ||
			(number && run.id !== number) || (run.conclusion !== null && run.conclusion !== 'success')) return false;
		const { jobs } = read('actions/runs/' + run.id + '/jobs?per_page=100');
		return jobs.some(job => job.name === 'Получить заметки для подписанных сборок' &&
			(job.conclusion === null || job.conclusion === 'success'));
	});
	check(drafts.length, 'Нет подходящего запуска draft для тега. Если он уже отправлен, дождитесь появления задания заметок.');
	check(drafts.length === 1, 'Найдено несколько сборок. Укажите ID запуска вторым аргументом — ' +
		drafts.map(run => run.id).join(', '));
	return drafts[0];
}

export function macBuildInput(tag, chosen) {
	check(/^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$/.test(tag), 'Укажите тег v<версия>');
	const sha = git('rev-parse', '--verify', 'refs/tags/' + tag + '^{commit}').trim();
	const tools = trustedHead();
	verifyHead(sha, tools);
	const run = findMacRun(sha, chosen);
	const { version } = JSON.parse(git('show', sha + ':apps/desktop/src-tauri/tauri.conf.json'));
	const publicKey = command('gh', 'variable', 'get', 'TAURI_SIGNING_PUBLIC_KEY', '-R', repository).trim();
	releaseConfig({ repository, ref: 'refs/heads/main', sha: run.head_sha, tagSha: sha, version, tag, publicKey });
	return { tag, version, sha, tools, build: run.id, run, publicKey, notes: git('show', sha + ':docs/releases/' + version + '.md') };
}

export function localContext(tag, build) {
	const head = trustedHead();
	const publicKey = command('gh', 'variable', 'get', 'TAURI_SIGNING_PUBLIC_KEY', '-R', repository).trim();
	return { ...context({ tag, build, head, publicKey }), tools: head };
}

export function getDraft(input, number) {
	const draft = api('releases/' + id(number));
	check(draft.id === number, 'Номер черновика изменился');
	verifyDraft(input, draft);
	return draft;
}

export function findDraft(input) {
	for (let page = 1; ; page++) {
		const releases = api('releases?per_page=100&page=' + page);
		const matches = releases.filter(r => r.tag_name === input.tag);
		if (matches.length) {
			check(matches.length === 1, 'Найдено несколько выпусков с одним тегом');
			verifyDraft(input, matches[0]);
			return matches[0];
		}
		check(releases.length === 100, 'Нет черновика выпуска ' + input.tag);
	}
}

export function uploadArgs(number, { path, name, label }) {
	const url = new URL('https://uploads.github.com/' + base + 'releases/' + id(number) + '/assets');
	url.searchParams.set('name', name);
	url.searchParams.set('label', label);
	return ['api', '--hostname', 'github.com', '--method', 'POST', '-H', 'Content-Type: application/octet-stream',
		'--input', path, url.href];
}

export function upload(number, file) {
	const created = JSON.parse(command('gh', ...uploadArgs(number, file)));
	check(created.name === file.name && created.state === 'uploaded' && created.label === file.label &&
		created.size === file.size && created.digest === file.digest, 'Не подтверждена загрузка ' + file.name);
	console.log('Загружен ' + file.name);
}

export function artifact(run, entries, name) {
	const found = entries.filter(a => a.name === name);
	check(found.length === 1, 'Ожидается ровно один артефакт ' + name);
	const [a] = found;
	check(a.expired === false && a.workflow_run?.id === run.id && a.workflow_run.head_sha === run.head_sha &&
		positive(a.id) && positive(a.size_in_bytes) && a.size_in_bytes <= 1024 ** 3 && validDigest(a.digest),
		'Не подтверждено происхождение артефакта ' + name);
	return a;
}

export function artifacts(run) {
	const list = api('actions/runs/' + id(run.id) + '/artifacts?per_page=100');
	check(list.total_count === list.artifacts.length, 'Неполный список артефактов');
	return list.artifacts;
}

// Архивы GitHub содержат только плоский набор файлов. Имена определяет код выпуска.
// Проверка идёт до распаковки. Не восстанавливаем пути, ссылки и права на исполнение из ZIP.
export function extract(zip, target, expected) {
	execFileSync('python3', ['-c', String.raw`
import re, shutil, stat, sys, zipfile
from pathlib import Path
src, target, *names = sys.argv[1:]
with zipfile.ZipFile(src) as z:
    if sorted(z.namelist()) != sorted(names) or len(set(names)) != len(names):
        raise SystemExit("Неожиданный состав ZIP")
    for item in z.infolist():
        if (not re.fullmatch(r"[a-zA-Z0-9_][a-zA-Z0-9._-]*", item.filename)
                or not 0 < item.file_size <= 512 * 1024**2
                or stat.S_IFMT(item.external_attr >> 16) not in (0, stat.S_IFREG)):
            raise SystemExit("Неверное имя, размер или тип файла")
    Path(target).mkdir()
    for name in names:
        with z.open(name) as source, (Path(target) / name).open("xb") as dest:
            shutil.copyfileobj(source, dest)
`, zip, target, ...expected], { stdio: 'pipe' });
}

export function downloadArgs(endpoint) {
	const headers = endpoint.startsWith('releases/assets/') ? ['-H', 'Accept: application/octet-stream'] : [];
	return ['api', '--hostname', 'github.com', ...headers, base + endpoint];
}

async function download(endpoint, path, size, digest) {
	const valid = async file => lstatSync(file).isFile() && lstatSync(file).size === size &&
		'sha256:' + (await fileHash(file, 'sha256')).toString('hex') === digest;
	if (existsSync(path)) {
		check(await valid(path), 'Локальная копия отличается от GitHub — ' + path);
		return;
	}
	const tmp = path + '.part-' + process.pid;
	const fd = openSync(tmp, 'wx', 0o600);
	try {
		execFileSync('gh', downloadArgs(endpoint),
			{ stdio: ['ignore', fd, 'inherit'] });
	} finally {
		closeSync(fd);
	}
	check(await valid(tmp), 'Неверный размер или SHA-256 файла ' + path);
	renameSync(tmp, path);
}

export async function downloadAsset(asset, path) {
	await download('releases/assets/' + id(asset.id), path, asset.size, asset.digest);
}

export async function unpack(run, entries, name, files, cache, target) {
	const a = artifact(run, entries, name);
	const zip = join(cache, name + '-' + a.id + '.zip');
	await download('actions/artifacts/' + a.id + '/zip', zip, a.size_in_bytes, a.digest);
	extract(zip, target, files);
}

export async function verifyNotes(input, entries, folder) {
	const prefix = 'release-notes-' + input.build + '-';
	const notes = entries.filter(a => a.name.startsWith(prefix));
	check(notes.length > 0, 'Нет исходного текста заметок сборки');
	for (const { name } of notes) {
		check(/^[1-9]\d*$/.test(name.slice(prefix.length)), 'Неверный номер попытки');
		const target = join(folder, name);
		await unpack(input.run, entries, name, ['release-notes.md'], folder, target);
		check(readFileSync(join(target, 'release-notes.md'), 'utf8') === input.notes,
			'Заметки исходной сборки отличаются от тега');
	}
}
