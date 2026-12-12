// Подписанный выпуск для GitHub. Закрытый ключ нужен только штатному tauri bundle.
import { execFileSync } from 'node:child_process';
import { createHash, createPublicKey, verify } from 'node:crypto';
import { appendFileSync, createReadStream, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repository = 'Scryptor/MyWork2';
const mib = 1024 * 1024;
const semver = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*))?$/;

function check(ok, message) {
	if (!ok) throw new Error(message);
}

function decode(value) {
	const bytes = Buffer.from(value ?? '', 'base64');
	check(bytes.length && bytes.toString('base64') === value, 'Некорректный base64 в ключе или подписи');
	return bytes;
}

function readPublicKey(value) {
	const [title, encoded] = decode(value).toString().split(/\r?\n/);
	const key = decode(encoded);
	check(title.startsWith('untrusted comment: ') && key.length === 42 &&
		key.toString('ascii', 0, 2) === 'Ed', 'Ожидался открытый ключ Tauri');
	return key;
}

export function releaseConfig({ repository: repo, ref, sha, tagSha, version, tag, publicKey }) {
	check(repo === repository && ref === 'refs/heads/main', 'Подпись разрешена только из main основного репозитория');
	const match = semver.exec(version);
	check(match && !match[4]?.split('.').some(s => /^0\d+$/.test(s)) && tag === 'v' + version,
		'Ожидался тег v<версия Tauri> без метаданных сборки');
	check(/^[a-f0-9]{40}$/.test(sha) && sha === tagSha, 'Тег и коммит сборки не совпадают');
	readPublicKey(publicKey);
	return { bundle: { createUpdaterArtifacts: true }, plugins: { updater: { pubkey: publicKey } } };
}

// Tauri использует формат Minisign. Проверяем и пакет (Ed25519 по BLAKE2b-512),
// и подписанный комментарий, привязывающий пакет к версии из latest.json.
async function checkedSignature(file, version, key) {
	const name = basename(file);
	check(statSync(file + '.sig').size <= 8192, 'Слишком большая подпись ' + name);
	const encoded = readFileSync(file + '.sig', 'utf8');
	const [title, data, comment, global] = decode(encoded).toString().trimEnd().split(/\r?\n/);
	const packet = decode(data);
	check(title.startsWith('untrusted comment: ') && packet.length === 74 &&
		packet.toString('ascii', 0, 2) === 'ED' && packet.subarray(2, 10).equals(key.subarray(2, 10)),
		'Подпись другим ключом или неверный формат ' + name);
	const prefix = 'trusted comment: ';
	const message = comment.slice(prefix.length);
	const fields = message.split('\t');
	check(comment.startsWith(prefix) && fields.includes('file:' + name) &&
		fields.filter(field => field.startsWith('version:')).join() === 'version:' + version,
		'Подпись не соответствует имени или версии ' + name);
	const publicKey = createPublicKey({
		format: 'jwk', key: { kty: 'OKP', crv: 'Ed25519', x: key.subarray(10).toString('base64url') }
	});
	const signature = packet.subarray(10);
	check(verify(null, Buffer.concat([signature, Buffer.from(message)]), publicKey, decode(global)),
		'Подменён комментарий к подписи ' + name);
	const hash = createHash('blake2b512');
	for await (const chunk of createReadStream(file)) hash.update(chunk);
	check(verify(null, hash.digest(), publicKey, signature), 'Подпись не подходит к пакету ' + name);
	return encoded;
}

async function packages(root, version, publicKey) {
	const key = readPublicKey(publicKey);
	const files = [];
	const platforms = {};
	for (const [platform, formats] of [
		['windows-x64', [['-setup.exe', ['windows-x86_64']]]],
		['macos-universal', [['.app.tar.gz', ['darwin-x86_64', 'darwin-aarch64']], ['.dmg']]],
		['linux-x64', [['.AppImage', ['linux-x86_64']], ['.deb']]]
	]) {
		const dir = join(root, 'mywork-' + platform);
		const entries = readdirSync(dir, { recursive: true, withFileTypes: true });
		check(entries.every(e => e.isFile() || e.isDirectory()), 'Посторонняя ссылка в ' + platform);
		const found = entries.filter(e => e.isFile()).map(e => join(e.parentPath, e.name));
		const selected = [];
		for (const [extension, targets] of formats) {
			const matching = found.filter(path => path.endsWith(extension));
			check(matching.length === 1, 'Нужен ровно один файл ' + extension);
			const [path] = matching;
			const name = basename(path);
			check(/^[A-Za-z0-9][A-Za-z0-9_.-]*$/.test(name) && !name.includes('..'), 'Небезопасное имя файла');
			const size = statSync(path).size;
			check(size > 0 && size <= 512 * mib, 'Недопустимый размер файла ' + name);
			selected.push(path);
			if (targets || found.includes(path + '.sig')) {
				const signature = await checkedSignature(path, version, key);
				selected.push(path + '.sig');
				const url = 'https://github.com/' + repository + '/releases/download/v' + version + '/' + name;
				for (const target of targets ?? []) platforms[target] = { url, size, signature };
			}
		}
		check(found.length === selected.length, 'Лишние файлы в ' + platform);
		files.push(...selected);
	}
	return { platforms, files };
}

function draftNotes(draft, version) {
	const { id, body } = draft;
	check(Number.isSafeInteger(id) && id > 0 && draft.draft === true && draft.tag_name === 'v' + version &&
		draft.prerelease === version.includes('-'), 'Неверный черновик или отметка предрелиза');
	check(draft.assets.length === 0, 'В черновике уже есть файлы. Автоматическая замена запрещена');
	check(typeof body === 'string' && /[А-Яа-яЁё]/u.test(body) && Buffer.byteLength(body) <= 256 * 1024,
		'Добавьте в черновик описание на русском размером до 256 КиБ');
	check(body.isWellFormed() && !body.startsWith('\ufeff') && !body.includes('\0'),
		'Ожидается текст UTF-8 без BOM и нулевых символов');
	return body;
}

const sha256 = value => createHash('sha256').update(value).digest('hex');

export function saveNotes(draft, version, path) {
	const notes = draftNotes(draft, version);
	writeFileSync(path, notes, { flag: 'wx' });
	return sha256(notes);
}

export function checkNotesFile(path, notesHash) {
	check(sha256(readFileSync(path)) === notesHash, 'Содержимое файла заметок изменилось перед сборкой');
}

export async function prepareDraft({ root, version, publicKey, notesHash, readDraft, upload }) {
	const draft = await readDraft();
	const { id } = draft;
	const body = draftNotes(draft, version);
	check(sha256(body) === notesHash, 'Текст заметок не совпадает с версией внутри приложения');
	const { platforms, files } = await packages(root, version, publicKey);
	const json = JSON.stringify({ version, notes: body, pub_date: new Date().toISOString(), platforms }, null, 2);
	check(Buffer.byteLength(json) <= mib, 'Манифест больше 1 МиБ');
	const manifest = join(root, 'latest.json');
	writeFileSync(manifest, json, { flag: 'wx' });
	const sent = new Map();
	for (const path of [...files, manifest]) {
		const current = await readDraft();
		check(current.id === id && current.draft === true && current.body === body &&
			current.tag_name === draft.tag_name && current.prerelease === draft.prerelease &&
			current.assets.length === sent.size && current.assets.every(a => sent.get(a.name) === a.size),
			'Черновик изменился во время подготовки');
		await upload(id, path);
		sent.set(basename(path), statSync(path).size);
	}
}

async function github(url, options = {}) {
	const response = await fetch(url, {
		redirect: 'error', ...options,
		headers: { Authorization: 'Bearer ' + process.env.GH_TOKEN, ...options.headers }
	});
	check(response.ok, 'Ошибка GitHub ' + response.status);
	return response.json();
}

async function main() {
	const env = process.env;
	const tag = env.RELEASE_TAG;
	const { version } = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'));
	check(tag === 'v' + version, 'Тег не соответствует версии Tauri');
	const tagSha = execFileSync('git', ['rev-parse', '--verify', 'refs/tags/' + tag + '^{commit}'], { encoding: 'utf8' }).trim();
	const publicKey = env.MW_UPDATER_PUBLIC_KEY;
	const config = releaseConfig({ repository: env.GITHUB_REPOSITORY, ref: env.GITHUB_REF, sha: env.GITHUB_SHA,
		tagSha, version, tag, publicKey });
	if (process.argv[2] === 'config') {
		checkNotesFile(env.MW_RELEASE_NOTES_FILE, env.RELEASE_NOTES_SHA256);
		writeFileSync(join(env.RUNNER_TEMP, 'updater.json'), JSON.stringify(config), { flag: 'wx' });
		return;
	}
	check(['notes', 'draft'].includes(process.argv[2]) && env.GH_TOKEN, 'Ожидался режим подготовки черновика');
	const base = 'https://api.github.com/repos/' + repository + '/releases';
	if (process.argv[2] === 'notes') {
		for (let page = 1; ; page++) {
			const releases = await github(base + '?per_page=100&page=' + page);
			const draft = releases.find(r => r.tag_name === tag && r.draft);
			if (draft) {
				const hash = saveNotes(draft, version, join(env.RUNNER_TEMP, 'release-notes.md'));
				// В выходных параметрах задания только число и hex, весь Markdown идёт файлом.
				appendFileSync(env.GITHUB_OUTPUT, 'id=' + draft.id + '\nsha256=' + hash + '\n');
				return;
			}
			check(releases.length === 100, 'Создайте черновик GitHub Release для ' + tag);
		}
	}
	const id = Number(env.RELEASE_DRAFT_ID);
	check(Number.isSafeInteger(id) && id > 0, 'Неизвестен номер черновика');
	await prepareDraft({
		version, publicKey, notesHash: env.RELEASE_NOTES_SHA256, root: join(env.RUNNER_TEMP, 'packages'),
		readDraft: () => github(base + '/' + id),
		upload: async (release, file) => {
			const name = basename(file);
			const size = statSync(file).size;
			const url = 'https://uploads.github.com/repos/' + repository + '/releases/' + release + '/assets?name=' + name;
			const asset = await github(url, {
				method: 'POST', headers: { 'Content-Type': 'application/octet-stream', 'Content-Length': String(size) },
				body: createReadStream(file), duplex: 'half'
			});
			check(asset.name === name && asset.size === size && asset.state === 'uploaded', 'Не подтверждена загрузка ' + name);
			console.log('В черновик загружен ' + name);
		}
	});
}

if (fileURLToPath(import.meta.url) === process.argv[1]) await main();
