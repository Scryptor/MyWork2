#!/bin/sh
# Проверка сборки, запуска и восстановления в двух одноразовых проектах.
# Нужен Compose с поддержкой !override и curl.
set -eu
cd "$(dirname "$0")"/../..
work=$(mktemp -d)
project="mw-test-$(openssl rand -hex 8)"
export MW_CONFIG_DIR="$work"
source_project() {
    docker compose -p "$project" -f deploy/compose.yaml -f "$work/test.yaml" "$@"
}
target_project() {
    docker compose -p "$project-restored" -f deploy/compose.yaml -f "$work/test.yaml" "$@"
}
cleanup() {
    source_project down --volumes >/dev/null 2>&1 || true
    target_project down --volumes >/dev/null 2>&1 || true
    docker volume rm "$project-backup" >/dev/null 2>&1 || true
    docker image rm "$project:local" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
cat > "$work/test.yaml" <<YAML
services:
  server:
    image: $project:local
    ports: !override ["127.0.0.1::8080"]
YAML
openssl rand -hex 32 > "$work/app_password"
openssl rand -hex 32 > "$work/db_password"
chmod 0444 "$work/app_password" "$work/db_password"
source_project build server
source_project up -d --wait db
openssl rand -hex 24 | source_project run --no-deps --rm -T server create-admin --login local_admin
source_project up -d --no-build server
url=$(source_project port server 8080)
curl --retry 10 --retry-connrefused --retry-delay 1 -fsS "http://$url/api/v1/server-info" >/dev/null
curl -fsS "http://$url/" | grep -q '<!doctype html>'
source_project stop server
docker volume create "$project-backup" >/dev/null
source_project run --no-deps --rm -T --user 0:0 --cap-add CHOWN --entrypoint chown -v "$project-backup:/backup" server 10001 /backup
source_project run --no-deps --rm -T -v "$project-backup:/backup" server pg-backup /backup
target_project up -d --wait db
copy=$(source_project run --no-deps --rm -T --entrypoint /bin/sh -v "$project-backup:/backup:ro" server -c 'basename /backup/pg-*')
target_project run --no-deps --rm -T -v "$project-backup:/backup:ro" server pg-restore "/backup/$copy"
target_project up -d --no-build server
url=$(target_project port server 8080)
curl --retry 10 --retry-connrefused --retry-delay 1 -fsS "http://$url/api/v1/server-info" >/dev/null
