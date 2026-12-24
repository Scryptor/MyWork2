// Состав черновика задают локальные проверенные файлы и исходные артефакты GitHub.
import { constants, copyFileSync, lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { check, fingerprint, macFiles, serverFiles, verifyDraft } from './release-inputs.mjs';
import { checkedBytes, kit as defaultKit } from './diagnostics-kit.mjs';
import { fileHash, manifestFiles, verifyDiagnostics } from './update-release.mjs';

const read = path => readFileSync(path, 'utf8');
const copy = (src, dest) => copyFileSync(src, dest, constants.COPYFILE_EXCL);
const save = (path, data) => writeFileSync(path, data, { flag: 'wx' });

async function describe(path, { name, label }) {
	const stat = lstatSync(path);
	check(stat.isFile() && stat.size > 0 && stat.size <= 512 * 1024 ** 2, 'Проверьте размер и тип файла ' + name);
	return { path, name, label, size: stat.size, digest: 'sha256:' + (await fileHash(path, 'sha256')).toString('hex') };
}

export async function localMac({ sha, version, run, publicKey, notes }, work) {
	const config = JSON.parse(read(join(work, 'updater.json')));
	check(read(join(work, 'commit')).trim() === sha && config.plugins.updater.pubkey === publicKey &&
		config.bundle.macOS.bundleVersion === String(run.run_number) &&
		read(join(work, 'source/docs/releases', version + '.md')) === notes,
		'Не совпадает коммит, номер сборки, ключ или текст заметок Mac');
	const dir = join(work, 'mac');
	const expected = macFiles(version);
	check(readdirSync(dir).length === expected.length, 'В каталоге Mac должно быть ровно три файла');
	const files = await Promise.all(expected.map(item => describe(join(dir, item.name), item)));
	const sums = files.map(f => f.digest.slice(7) + '  ./' + f.name + '\n').join('');
	check(read(join(work, 'mac.sha256')) === sums, 'Локальные пакеты изменились после проверки');
	return files;
}

export function verifySignatures(input, draft, signed, number) {
	const names = macFiles(input.version).map(f => f.name);
	const assets = draft.assets.filter(a => names.includes(a.name));
	check(signed.tag === input.tag && signed.sha === input.sha && signed.build === input.build &&
		signed.draft === draft.id && signed.run === number &&
		signed.fingerprint === fingerprint(input, { ...draft, assets }) &&
		new Date(signed.pubDate).toISOString() === signed.pubDate,
		'Подписи относятся к другой сборке или в черновике поменялись исходные файлы');
}

function checkAssets(input, id, draft, files) {
	verifyDraft(input, draft);
	check(draft.id === id, 'Изменился номер черновика');
	const map = new Map();
	const ids = new Set();
	for (const asset of draft.assets) {
		const file = files.find(f => f.name === asset.name);
		check(file && !map.has(file.name) && Number.isSafeInteger(asset.id) && asset.id > 0 && !ids.has(asset.id) &&
			asset.state === 'uploaded' && asset.label === file.label && asset.size === file.size &&
			asset.digest === file.digest, 'Неизвестный или изменённый файл в черновике — ' + asset.name);
		map.set(file.name, asset.id);
		ids.add(asset.id);
	}
	return map;
}

// Ни один файл не удаляем и не перезаписываем. При обрыве повтор с теми же данными
// продолжит работу с первого отсутствующего файла, включая последний список сумм.
export async function syncDraft(input, id, files, readDraft, upload) {
	let draft = await readDraft();
	let known = checkAssets(input, id, draft, files);
	for (const file of files) {
		if (known.has(file.name)) continue;
		await upload(file);
		draft = await readDraft();
		const actual = checkAssets(input, id, draft, files);
		check(actual.size === known.size + 1 && actual.has(file.name) &&
			[...known].every(([name, assetId]) => actual.get(name) === assetId),
			'Черновик изменился во время загрузки ' + file.name);
		known = actual;
	}
	check(known.size === files.length, 'Неполный комплект файлов');
	return draft;
}

async function diagnosticFiles(root, input, signed, kit) {
	const folder = join(root, 'diagnostics');
	mkdirSync(folder);
	await verifyDiagnostics({ folder, tag: input.tag, publicKey: input.publicKey, signed, kit });
	const file = (name, label, data) => {
		const path = join(folder, name);
		save(path, data);
		return { name, label, path };
	};
	const { zip, guide } = kit;
	return [
		file(zip.name, 'Скачать MyWork Diagnostics ' + kit.version + ' для Windows x64, пробная версия (.zip)',
			checkedBytes(zip, kit.read(zip))),
		file(guide.name, 'Памятка мастера по диагностике ПК (.pdf)', checkedBytes(guide, kit.read(guide))),
		file('diagnostics.json', 'Подписанная опись обновления MyWork Diagnostics',
			JSON.stringify({ payload: signed.payload, signature: signed.signature }))
	];
}

export async function assemble(input, mac, signed, root, kit = defaultKit) {
	const { version, publicKey, notes } = input;
	const [dmg, server, archive] = mac;
	const macDir = join(root, 'mywork-macos-universal');
	mkdirSync(macDir);
	for (const item of [dmg, archive]) copy(item.path, join(macDir, item.name));
	save(join(macDir, archive.name + '.sig'), signed.mac);

	const docker = join(root, 'mywork-vps');
	const image = join(docker, 'MyWork-Server_' + version + '_docker_amd64.tar.gz');
	const { vps } = signed;
	check(JSON.parse(vps.payload).postgres === read(join(docker, 'postgres-image.txt')).trim(),
		'Подписан другой образ PostgreSQL');
	save(join(docker, 'mywork-vps.json'), vps.payload);
	save(join(docker, 'mywork-vps.json.sig'), vps.signature);
	save(join(docker, 'signed.json'), JSON.stringify(vps));

	const sources = await manifestFiles({ root, version, publicKey, body: notes,
		vps: { image, signed: vps }, pubDate: signed.pubDate });
	const [windows, linux] = serverFiles(version);
	sources.push({ ...windows, path: join(root, 'mywork-server-windows_x64', windows.name.slice(3)) },
		{ ...linux, path: join(root, 'mywork-server-linux_x64', linux.name.slice(3)) }, server);
	sources.push(...await diagnosticFiles(root, input, signed.diagnostics, kit));
	sources.sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

	const dir = join(root, 'files');
	mkdirSync(dir);
	const files = [];
	for (const source of sources) {
		const path = join(dir, source.name);
		copy(source.path, path);
		const file = await describe(path, source);
		const original = mac.find(item => item.name === file.name);
		if (original) check(file.digest === original.digest, 'Локальный пакет изменился — ' + file.name);
		files.push(file);
	}
	check(files.length === 17, 'Не хватает файлов для расчёта контрольных сумм');
	const name = '99-SHA256SUMS.txt';
	const sums = join(dir, name);
	save(sums, files.map(f => f.digest.slice(7) + '  ' + f.name + '\n').join(''));
	files.push(await describe(sums, { name, label: '99 · Контрольные суммы SHA-256 для проверки файлов' }));
	return files;
}
