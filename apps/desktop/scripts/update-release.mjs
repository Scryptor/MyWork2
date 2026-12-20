// Подписанный выпуск для GitHub. Закрытый ключ получают только отдельные задания подписи.
import { execFileSync } from 'node:child_process';
import { createHash, createPublicKey, verify } from 'node:crypto';
import {
	appendFileSync, constants, copyFileSync, createReadStream, existsSync, lstatSync, mkdirSync, readFileSync,
	readdirSync, statSync, writeFileSync
} from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const repository = 'Scryptor/MyWork2';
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
	return { bundle: { createUpdaterArtifacts: false }, plugins: { updater: { pubkey: publicKey } } };
}

export async function fileHash(path, algorithm) {
	const hash = createHash(algorithm);
	for await (const chunk of createReadStream(path)) hash.update(chunk);
	return hash.digest();
}

// Tauri использует формат Minisign. Проверяем и пакет (Ed25519 по BLAKE2b-512),
// и подписанный комментарий, привязывающий пакет к версии из latest.json.
async function checkedSignature(file, version, key) {
	const name = basename(file);
	const stat = lstatSync(file + '.sig');
	check(stat.isFile() && stat.size <= 8192, 'Недопустимый файл подписи ' + name);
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
	check(verify(null, await fileHash(file, 'blake2b512'), publicKey, signature), 'Подпись не подходит к пакету ' + name);
	return encoded;
}

// Номера файлов и их русские названия одинаковы у стабильных выпусков и предрелизов.
export function formats(version) {
	check(semver.test(version), 'Неверный формат версии');
	const base = 'MyWork_' + version + '_';
	return {
		'windows-x64': [{
			folder: 'nsis', name: base + 'x64-setup.exe', targets: ['windows-x86_64'],
			number: '01', label: 'Скачать MyWork для Windows x64 (.exe)',
			signature: '91', signatureLabel: 'Цифровая подпись установщика Windows (.exe.sig)'
		}],
		'macos-universal': [{
			folder: 'dmg', name: base + 'universal.dmg',
			number: '02', label: 'Скачать MyWork для Mac с Intel или Apple Silicon (.dmg)'
		}, {
			folder: 'macos', name: 'MyWork.app.tar.gz', targets: ['darwin-x86_64', 'darwin-aarch64'],
			number: '90', label: 'Пакет встроенного обновления Mac (.app.tar.gz)',
			signature: '92', signatureLabel: 'Цифровая подпись обновления Mac (.app.tar.gz.sig)'
		}],
		'linux-x64': [{
			folder: 'deb', name: base + 'amd64.deb',
			number: '03', label: 'Скачать MyWork для Ubuntu и Debian x64 (.deb)',
			signature: '93', signatureLabel: 'Цифровая подпись пакета Ubuntu и Debian (.deb.sig)'
		}, {
			folder: 'appimage', name: base + 'amd64.AppImage', targets: ['linux-x86_64'],
			number: '04', label: 'Скачать MyWork для Linux x64 без установки (.AppImage)',
			signature: '94', signatureLabel: 'Цифровая подпись приложения Linux (.AppImage.sig)'
		}]
	};
}

function packageSize(path) {
	const stat = lstatSync(path);
	check(stat.isFile() && stat.size > 0 && stat.size <= 512 * mib, 'Недопустимый файл ' + basename(path));
	return stat.size;
}

// Для подписи передаём пронумерованные копии. Опись уходит отдельно от файлов.
export async function stagePackages({ bundle, output, platform, version }) {
	const items = formats(version)[platform];
	check(Array.isArray(items), 'Неизвестная платформа');
	const sums = {};
	mkdirSync(output);
	for (const item of items) {
		const source = join(bundle, item.folder, item.name);
		const name = item.number + '-' + item.name;
		const path = join(output, name);
		packageSize(source);
		const original = await fileHash(source, 'sha256');
		copyFileSync(source, path, constants.COPYFILE_EXCL);
		check(original.equals(await fileHash(path, 'sha256')), 'При копировании изменился файл ' + item.name);
		sums[name] = original.toString('hex');
	}
	return sums;
}

export async function signPackages({ folder, platform, version, publicKey, sums, env = process.env }) {
	const items = formats(version)[platform];
	check(Array.isArray(items), 'Неизвестная платформа');
	const key = readPublicKey(publicKey);
	const tauri = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
	const names = items.map(item => item.number + '-' + item.name);
	const files = readdirSync(folder);
	check(sums && typeof sums === 'object' && !Array.isArray(sums) &&
		Object.keys(sums).length === names.length && files.length === names.length &&
		names.every(name => files.includes(name) && Object.hasOwn(sums, name)), 'Изменился состав пакетов');
	async function verifyPackage(name) {
		const path = join(folder, name);
		packageSize(path);
		check((await fileHash(path, 'sha256')).toString('hex') === sums[name], 'Изменился пакет ' + name);
	}
	// Сверяем всю опись до первой подписи, включая файлы без подписи.
	for (const name of names) await verifyPackage(name);
	for (const item of items) {
		if (!item.signature) continue;
		const name = item.number + '-' + item.name;
		const path = join(folder, name);
		execFileSync(process.execPath, [tauri, 'signer', 'sign', '--app-version', version, path], {
			env, stdio: 'ignore'
		});
		await verifyPackage(name);
		await checkedSignature(path, version, key);
	}
}

async function packages(root, version, publicKey) {
	const key = readPublicKey(publicKey);
	const files = [];
	const platforms = {};
	for (const [platform, items] of Object.entries(formats(version))) {
		const dir = join(root, 'mywork-' + platform);
		const entries = readdirSync(dir, { withFileTypes: true });
		check(entries.every(e => e.isFile()), 'Посторонняя ссылка или папка в ' + platform);
		const found = new Set(entries.map(e => e.name));
		for (const item of items) {
			const name = item.number + '-' + item.name;
			check(found.delete(name), 'Не найден пакет для версии ' + version + ' с именем ' + name);
			const path = join(dir, name);
			const size = packageSize(path);
			files.push({ path, name, label: item.number + ' · ' + item.label });
			if (!item.signature) continue;
			check(found.delete(name + '.sig'), 'Нет подписи ' + name);
			const signature = await checkedSignature(path, version, key);
			files.push({
				path: path + '.sig', name: item.signature + '-' + item.name + '.sig',
				label: item.signature + ' · ' + item.signatureLabel
			});
			const url = 'https://github.com/' + repository + '/releases/download/v' + version + '/' + name;
			for (const target of item.targets ?? []) platforms[target] = { url, size, signature };
		}
		check(found.size === 0, 'Лишние файлы в ' + platform);
	}
	files.sort((a, b) => a.name.localeCompare(b.name));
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

// Linux получает готовый архив как данные. Сверяем его с описью доверенного Mac до и после подписи.
export async function signMacArchive({ path, sha256, version, publicKey, env = process.env }) {
	check(basename(path) === '90-MyWork.app.tar.gz' && semver.test(version), 'Неверное имя архива или версия Mac');
	check(!existsSync(path + '.sig'), 'Архив Mac уже подписан');
	const key = readPublicKey(publicKey);
	packageSize(path);
	const matches = async () => (await fileHash(path, 'sha256')).toString('hex') === sha256;
	check(await matches(), 'Архив обновления Mac изменился');
	const tauri = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
	execFileSync(process.execPath, [tauri, 'signer', 'sign', '--app-version', version, path], { env, stdio: 'ignore' });
	const signature = await checkedSignature(path, version, key);
	check(await matches(), 'Архив обновления Mac изменился во время подписи');
	return signature;
}

// Проверенный образ и подпись связываются с той же версией, что и настольная программа.
// Сам закрытый ключ не поступает в задание сборки Docker.
async function describeVps(image, version, postgres) {
	const name = 'MyWork-Server_' + version + '_docker_amd64.tar.gz';
	check(semver.test(version) && basename(image) === name, 'Неверное имя образа VPS');
	check(/^postgres:17-bookworm@sha256:[a-f0-9]{64}$/.test(postgres), 'Не закреплён образ PostgreSQL');
	const size = packageSize(image);
	return {
		format: 1, api: 1, platform: 'linux/amd64', tag: 'v' + version, name: '13-' + name, size,
		sha256: (await fileHash(image, 'sha256')).toString('hex'), postgres
	};
}

export async function signVps({ image, version, postgres, publicKey, env = process.env }) {
	const payload = JSON.stringify(await describeVps(image, version, postgres));
	const path = join(dirname(image), 'mywork-vps.json');
	writeFileSync(path, payload, { flag: 'wx' });
	const tauri = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url));
	execFileSync(process.execPath, [tauri, 'signer', 'sign', '--app-version', version, path],
		{ env, stdio: 'ignore' });
	const signature = await checkedSignature(path, version, readPublicKey(publicKey));
	return { payload, signature };
}

export async function verifyVps({ image, version, publicKey, signed }) {
	const data = JSON.parse(signed.payload);
	const expected = await describeVps(image, version, data.postgres);
	check(signed.payload === JSON.stringify(expected), 'Описание не соответствует образу VPS');
	check(typeof signed.signature === 'string' && signed.signature.length <= 8192, 'Нет подписи VPS');
	const path = join(dirname(image), 'mywork-vps.json');
	check(readFileSync(path, 'utf8') === signed.payload, 'Описание VPS изменилось');
	check(await checkedSignature(path, version, readPublicKey(publicKey)) === signed.signature,
		'Подпись комплекта VPS не совпадает');
	return expected;
}

export async function manifestFiles({ root, version, publicKey, body, vps, pubDate }) {
	check(new Date(pubDate).toISOString() === pubDate, 'Неверное время выпуска');
	const { platforms, files } = await packages(root, version, publicKey);
	if (vps) {
		const data = await verifyVps({ ...vps, version, publicKey });
		files.push({ path: vps.image, name: data.name, label: '13 · Образ сервера для Docker на Linux x64 (.tar.gz)' });
		files.sort((a, b) => a.name.localeCompare(b.name));
	}
	const json = JSON.stringify({ version, notes: body, pub_date: pubDate, platforms, vps: vps?.signed }, null, 2);
	check(Buffer.byteLength(json) <= mib, 'Манифест больше 1 МиБ');
	const manifest = join(root, 'latest.json');
	writeFileSync(manifest, json, { flag: 'wx' });
	files.push({ path: manifest, name: 'latest.json', label: 'Служебный файл обновлений MyWork (latest.json)' });
	return files;
}

export async function prepareDraft({ root, version, publicKey, notesHash, readDraft, upload, vps }) {
	const draft = await readDraft();
	const { id } = draft;
	const body = draftNotes(draft, version);
	check(sha256(body) === notesHash, 'Текст заметок не совпадает с версией внутри приложения');
	const files = await manifestFiles({ root, version, publicKey, body, vps, pubDate: new Date().toISOString() });
	const sent = new Map();
	for (const { path, name, label } of files) {
		const current = await readDraft();
		check(current.id === id && current.draft === true && current.body === body &&
			current.tag_name === draft.tag_name && current.prerelease === draft.prerelease &&
			current.assets.length === sent.size && current.assets.every(a =>
				sent.get(a.name)?.size === a.size && sent.get(a.name)?.label === a.label),
			'Черновик изменился во время подготовки');
		await upload(id, path, { name, label });
		sent.set(name, { size: statSync(path).size, label });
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
	const image = join(env.RUNNER_TEMP, 'packages/mywork-vps', 'MyWork-Server_' + version + '_docker_amd64.tar.gz');
	if (process.argv[2] === 'vps') {
		const signed = await signVps({ image, version, publicKey, postgres: env.POSTGRES_IMAGE });
		writeFileSync(join(dirname(image), 'signed.json'), JSON.stringify(signed), { flag: 'wx' });
		return;
	}
	if (process.argv[2] === 'config') {
		checkNotesFile(env.MW_RELEASE_NOTES_FILE, env.RELEASE_NOTES_SHA256);
		writeFileSync(join(env.RUNNER_TEMP, 'updater.json'), JSON.stringify(config), { flag: 'wx' });
		return;
	}
	if (process.argv[2] === 'stage') {
		const sums = await stagePackages({
			bundle: join(env.GITHUB_WORKSPACE, 'apps/desktop/src-tauri/target', env.RELEASE_TARGET, 'release/bundle'),
			output: join(env.RUNNER_TEMP, 'mywork-' + env.RELEASE_PLATFORM),
			platform: env.RELEASE_PLATFORM, version
		});
		appendFileSync(env.GITHUB_OUTPUT, env.RELEASE_PLATFORM + '=' + JSON.stringify(sums) + '\n');
		return;
	}
	if (process.argv[2] === 'sign') {
		await signPackages({
			folder: join(env.RUNNER_TEMP, 'mywork-' + env.RELEASE_PLATFORM),
			platform: env.RELEASE_PLATFORM, version, publicKey, sums: JSON.parse(env.PACKAGE_SUMS)
		});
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
		vps: { image, signed: JSON.parse(readFileSync(join(dirname(image), 'signed.json'), 'utf8')) },
		readDraft: () => github(base + '/' + id),
		upload: async (release, file, { name, label }) => {
			const size = statSync(file).size;
			const url = new URL('https://uploads.github.com/repos/' + repository + '/releases/' + release + '/assets');
			url.searchParams.set('name', name);
			url.searchParams.set('label', label);
			const asset = await github(url, {
				method: 'POST', headers: { 'Content-Type': 'application/octet-stream', 'Content-Length': String(size) },
				body: createReadStream(file), duplex: 'half'
			});
			check(asset.name === name && asset.label === label && asset.size === size && asset.state === 'uploaded',
				'Не подтверждена загрузка ' + name);
			console.log('В черновик загружен ' + name);
		}
	});
}

if (fileURLToPath(import.meta.url) === process.argv[1]) await main();
