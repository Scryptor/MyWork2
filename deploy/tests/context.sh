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
for path in Cargo.lock crates/mw-server/src/main.rs crates/mw-legacy/examples/make_fixture.rs apps/ui/src/app.html deploy/start.sh; do
    grep -Fxq "$path" "$tmp/files" || { echo "Не попал в сборку файл $path" >&2; exit 1; }
done
if grep -E '(^|/)(target|node_modules|legacy|\.git|\.env|\.superpowers|\.svelte-kit|\.DS_Store|build|desktop|test-results)(/|$)|\.(db|sqlite|pem|key)$' "$tmp/files"; then
    echo "В контекст сборки попали лишние файлы" >&2
    exit 1
fi
wc -l < "$tmp/files"
