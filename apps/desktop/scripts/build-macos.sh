#!/bin/bash
# Запуск на Mac из корня репозитория. Сборка идёт в новом каталоге из снимка тега.
set -euo pipefail
umask 022
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD TAURI_SIGNING_PRIVATE_KEY_PATH
[[ "$#" = 3 && "$(uname -sm)" = "Darwin arm64" ]] || {
    echo 'Нужен Mac с Apple Silicon. Укажите тег, номер сборки GitHub и новый каталог.' >&2
    exit 1
}
tag="$1"
version="${tag#v}"
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-[A-Za-z0-9.-]+)?$ && "$2" =~ ^[1-9][0-9]*$ ]]
scripts="$(cd "$(dirname "$0")" && pwd -P)"
cd "$(git rev-parse --show-toplevel)"
commit=$(git rev-parse --verify "refs/tags/$tag^{commit}")
mkdir -m 700 "$3"
work="$(cd "$3" && pwd -P)"
mkdir "$work"/{source,tmp,mac,server-package}
export TMPDIR="$work/tmp" CARGO_TARGET_DIR="$work/target" CARGO_INCREMENTAL=0
# В пакет должны попасть только отслеживаемые исходники нужного коммита.
git archive "$commit" -- . ':(exclude)legacy' | tar -xf - -C "$work/source"
cd "$work/source"
[[ "$(node -p "require('./apps/desktop/src-tauri/tauri.conf.json').version")" = "$version" ]]
[[ "$(node -p "require('./apps/ui/package.json').version")" = "$version" ]]
rustc -vV | grep -Fx 'host: aarch64-apple-darwin'
rustup target add aarch64-apple-darwin x86_64-apple-darwin
if [[ -z "${MW_UPDATER_PUBLIC_KEY:-}" ]]; then
    MW_UPDATER_PUBLIC_KEY=$(gh variable get TAURI_SIGNING_PUBLIC_KEY -R Scryptor/MyWork2)
fi
unset GH_TOKEN GITHUB_TOKEN
export MW_UPDATER_PUBLIC_KEY
export MW_RELEASE_NOTES_FILE="$PWD/docs/releases/$version.md"
test -s "$MW_RELEASE_NOTES_FILE"
node - "$2" "$work/updater.json" <<'JS'
const { writeFileSync } = require('node:fs');
const pubkey = process.env.MW_UPDATER_PUBLIC_KEY;
if (!Buffer.from(pubkey, 'base64').toString().startsWith('untrusted comment: ')) throw Error('Нет открытого ключа обновлений');
writeFileSync(process.argv[3], JSON.stringify({
    plugins: { updater: { pubkey } },
    bundle: { createUpdaterArtifacts: false, macOS: { bundleVersion: process.argv[2] } }
}), { flag: 'wx' });
JS
if [[ "$version" = *-* ]]; then
    plutil -replace CFBundleShortVersionString -string "${version%%-*}" apps/desktop/src-tauri/Info.plist
fi
# Временный каталог не зависит от дерева разработчика. Приватные ключи для сборки не требуются.
(cd apps/ui && npm ci --prefer-offline)
(cd apps/desktop && npm ci --prefer-offline && APPLE_SIGNING_IDENTITY=- npm run tauri build -- \
    --ci --target universal-apple-darwin --bundles app,dmg --config "$work/updater.json" -- --locked)
bundle="$CARGO_TARGET_DIR/universal-apple-darwin/release/bundle"
cp "$bundle/dmg/MyWork_${version}_universal.dmg" "$work/mac/02-MyWork_${version}_universal.dmg"
COPYFILE_DISABLE=1 /usr/bin/tar --no-xattrs --no-acls --no-fflags --uid 0 --gid 0 --uname root --gname wheel \
    -czf "$work/mac/90-MyWork.app.tar.gz" -C "$bundle/macos" MyWork.app
cargo build --locked --release -p mw-server --bin mw-server
PLATFORM=macos_arm64 VERSION="$version" RUNNER_TEMP="$work/server-package" python3 "$scripts/package-server.py"
name="MyWork-Server_${version}_macos_arm64.tar.gz"
cp "$work/server-package/$name" "$work/mac/12-$name"
printf '%s\n' "$commit" > "$work/commit"
bash "$scripts/verify-macos.sh" "$work" "$version" "$2"
