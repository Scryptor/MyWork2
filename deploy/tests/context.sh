#!/bin/sh
# Проверяем реальный контекст Docker без сборки Rust, сети и публикации образов.
set -eu
cd "$(dirname "$0")"/../..
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
docker buildx build --network=none --output "type=tar,dest=$tmp/context.tar" -f - . <<'DOCKER'
FROM scratch
COPY . /
DOCKER
tar -tf "$tmp/context.tar" > "$tmp/files"
awk '
    /^COPY crates\/mw-qr\/src\/icons\/\*\.png \/src\/crates\/mw-qr\/src\/icons\/$/ { icons = 1 }
    /^RUN npm run build$/ { ready = icons }
    END { exit !ready }
' deploy/Dockerfile || { echo "Значки QR нужны до сборки интерфейса" >&2; exit 1; }
for icon in vk telegram max whatsapp yandex_maps 2gis; do
    grep -Fxq "crates/mw-qr/src/icons/$icon.png" "$tmp/files" || { echo "Нет значка QR $icon" >&2; exit 1; }
done
for path in Cargo.lock crates/mw-server/src/main.rs crates/mw-legacy/examples/make_fixture.rs apps/ui/src/app.html deploy/start.sh \
    crates/mw-thermal/assets/forms.json crates/mw-thermal/assets/tables.json crates/mw-thermal/assets/icons/paths.json \
    crates/mw-thermal/assets/fonts/golos-Regular.ttf crates/mw-thermal/assets/fonts/fonts.json crates/mw-thermal/assets/icons/tabler-icons.ttf \
    apps/pc-diagnostics/Cargo.toml apps/pc-diagnostics/src/lib.rs apps/pc-diagnostics/src/report/archive.rs \
    apps/pc-diagnostics/data/keyboard.csv apps/pc-diagnostics/packaging/probe-win-x64.txt; do
    grep -Fxq "$path" "$tmp/files" || { echo "Не попал в сборку файл $path" >&2; exit 1; }
done
grep -Fxq 'COPY apps/pc-diagnostics apps/pc-diagnostics' deploy/Dockerfile
if grep -E '^apps/pc-diagnostics/(probe/|docs/|tests/fixtures/)|\.(mwdiag|exe|dll|zip)$' "$tmp/files"; then
    echo "В контекст попали материалы автономной диагностики вне зависимостей сервера" >&2
    exit 1
fi
if grep -E '(^|/)(target|node_modules|legacy|\.git|\.env|\.superpowers|\.svelte-kit|\.DS_Store|build|desktop|test-results)(/|$)|\.(db|sqlite|pem|key)$' "$tmp/files"; then
    echo "В контекст сборки попали лишние файлы" >&2
    exit 1
fi
wc -l < "$tmp/files"
