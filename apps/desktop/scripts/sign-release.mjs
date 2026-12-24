// Сначала проверяем входные данные без ключа. В следующем шаге нет токена GitHub.
// Ни архив обновления, ни образ Docker в этих шагах не распаковываются и не запускаются.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { artifacts, context, downloadAsset, getDraft, id, unpack, verifyNotes } from './release-github.mjs';
import { check, fingerprint, hash } from './release-inputs.mjs';
import { fileHash, releaseConfig, repository, signDiagnostics, signMacArchive, signVps } from './update-release.mjs';

const archive = '90-MyWork.app.tar.gz';
const imageName = version => 'MyWork-Server_' + version + '_docker_amd64.tar.gz';
const digest = async path => (await fileHash(path, 'sha256')).toString('hex');

export function checkEnvironment(env, mode) {
	check(env.GITHUB_REPOSITORY === repository && env.GITHUB_REF === 'refs/heads/main' &&
		env.GITHUB_EVENT_NAME === 'workflow_dispatch' && env.RUNNER_OS === 'Linux' &&
		/^[0-9a-f]{40}$/.test(env.GITHUB_SHA) && /^[0-9a-f]{64}$/.test(env.MAC_FINGERPRINT),
		'Ожидается ручной запуск из main в основном репозитории на Linux с описью файлов');
	id(env.GITHUB_RUN_ID);
	id(env.BUILD_RUN_ID);
	id(env.DRAFT_ID);
	if (mode === 'verify') {
		check(env.GH_TOKEN && !env.TAURI_SIGNING_PRIVATE_KEY && !env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
			'Для получения файлов нужен только токен GitHub');
	} else {
		check(mode === 'sign' && !env.GH_TOKEN && !env.GITHUB_TOKEN &&
			env.TAURI_SIGNING_PRIVATE_KEY && env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
			'Подпись выполняется в отдельном шаге с ключом без токена GitHub');
	}
}

function verifyBinding(input, draft, env) {
	check(input.tag === env.RELEASE_TAG && input.build === id(env.BUILD_RUN_ID) &&
		draft.id === id(env.DRAFT_ID) && input.publicKey === env.MW_UPDATER_PUBLIC_KEY &&
		fingerprint(input, draft) === env.MAC_FINGERPRINT, 'Опись выпуска не совпадает с проверенной на Mac');
	return draft.assets.find(asset => asset.name === archive);
}

async function prepare(folder, env) {
	const { run, ...input } = context({ tag: env.RELEASE_TAG, build: id(env.BUILD_RUN_ID),
		publicKey: env.MW_UPDATER_PUBLIC_KEY, head: env.GITHUB_SHA });
	const draft = getDraft(input, id(env.DRAFT_ID));
	const asset = verifyBinding(input, draft, env);
	const entries = artifacts(run);
	mkdirSync(folder, { mode: 0o700 });
	await verifyNotes({ ...input, run }, entries, folder);
	await downloadAsset(asset, join(folder, archive));
	const docker = join(folder, 'docker');
	const name = imageName(input.version);
	await unpack(run, entries, 'mywork-server-docker-amd64', [name, 'postgres-image.txt'], folder, docker);
	const postgres = readFileSync(join(docker, 'postgres-image.txt'), 'utf8').trim();
	const imageHash = await digest(join(docker, name));
	verifyBinding(input, getDraft(input, draft.id), env);
	writeFileSync(join(folder, 'verified.json'), JSON.stringify({ input, draft, imageHash, postgres }), { flag: 'wx' });
}

export async function signVerified(folder, { input, draft, imageHash, postgres }, env) {
	checkEnvironment(env, 'sign');
	const asset = verifyBinding(input, draft, env);
	const { tag, version, publicKey, sha, build } = input;
	releaseConfig({ repository: env.GITHUB_REPOSITORY, ref: env.GITHUB_REF, sha, tagSha: sha, version, tag, publicKey });
	const image = join(folder, 'docker', imageName(version));
	check(await digest(image) === imageHash, 'Образ VPS изменился после проверки');
	const path = join(folder, archive);
	const mac = await signMacArchive({ path, version, publicKey, sha256: asset.digest.slice(7), env });
	const diagnostics = await signDiagnostics({ folder, tag, publicKey, env });
	const vps = await signVps({ image, version, postgres, publicKey, env });
	check(JSON.parse(vps.payload).sha256 === imageHash, 'Изменился подписываемый образ VPS');
	return { tag, sha, build, draft: draft.id, run: id(env.GITHUB_RUN_ID), fingerprint: env.MAC_FINGERPRINT,
		pubDate: new Date().toISOString(), mac, vps, diagnostics };
}

if (fileURLToPath(import.meta.url) === process.argv[1]) {
	const mode = process.argv[2];
	const env = process.env;
	checkEnvironment(env, mode);
	const folder = join(env.RUNNER_TEMP, 'mywork-sign');
	if (mode === 'verify') {
		await prepare(folder, env);
	} else {
		const receipt = JSON.parse(readFileSync(join(folder, 'verified.json'), 'utf8'));
		const signed = await signVerified(folder, receipt, env);
		writeFileSync(join(folder, 'signatures.json'), JSON.stringify(signed), { flag: 'wx' });
		console.log('Подписи пакета обновления, диагностики и описания VPS проверены для ' + signed.tag);
	}
}
