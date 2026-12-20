#!/bin/sh
# Только синтетическая мастерская во временном контейнере и временной папке.
set -eu
cd "$(dirname "$0")"/../..
server=${MW_TEST_SERVER:-target/debug/mw-server}
test -x "$server"
command -v pg_dump >/dev/null
command -v pg_restore >/dev/null
work=$(mktemp -d)
container=
cleanup() {
    if [ -n "$container" ]; then docker stop "$container" >/dev/null; fi
    rm -rf "$work"
}
trap cleanup EXIT
umask 077
export POSTGRES_PASSWORD="$(openssl rand -hex 32)"
container=$(docker run --rm -d -e POSTGRES_PASSWORD -p 127.0.0.1::5432 postgres:17)
port=$(docker port "$container" 5432/tcp | cut -d: -f2)
for i in $(seq 1 60); do
    if docker exec "$container" pg_isready -q -h 127.0.0.1 -U postgres; then break; fi
    sleep 1
done
# Минимальные права пользователя приложения и отдельная база для возврата.
openssl rand -hex 32 > "$work/app_password"
docker exec "$container" mkdir -p /run/secrets
docker cp "$work/app_password" "$container:/run/secrets/app_password"
docker exec "$container" chown postgres /run/secrets/app_password
docker exec -i -u postgres "$container" sh -eu < deploy/create-db.sh
docker exec -u postgres "$container" createdb -O mywork restored
base="postgres://mywork:$(cat "$work/app_password")@127.0.0.1:$port"
export MW_DATABASE_URL="$base/mywork" MW_DATA_DIR="$work/original"
openssl rand -hex 24 | "$server" create-admin --login local_admin >/dev/null
mkdir -p "$MW_DATA_DIR/attachments/drafts" "$work/backups" "$work/empty"
printf 'file' > "$MW_DATA_DIR/attachments/synthetic"
printf 'draft' > "$MW_DATA_DIR/attachments/drafts/temporary"
mkdir -p "$MW_DATA_DIR/attachments/workfiles/7/10" "$work/full"
printf 'firmware' > "$MW_DATA_DIR/attachments/workfiles/7/10/dump.bin"
# Ошибка запуска pg_dump не публикует неполную копию.
if PATH="$work/empty" "$server" pg-backup "$work/backups" >"$work/error" 2>&1; then exit 1; fi
grep -q pg_dump "$work/error"
test -z "$(ls -A "$work/backups")"
"$server" pg-backup "$work/backups"
copy=$(echo "$work"/backups/pg-*)
test -f "$copy/mywork-postgres.json"
test ! -e "$copy/attachments/drafts"
test ! -e "$copy/attachments/workfiles"
"$server" pg-backup "$work/full" --include-workfiles
cmp "$work"/full/pg-*/attachments/workfiles/7/10/dump.bin "$MW_DATA_DIR/attachments/workfiles/7/10/dump.bin"
# Ни существующая папка, ни действующая база не принимаются в качестве цели.
if "$server" pg-restore "$copy" 2>/dev/null; then exit 1; fi
export MW_DATA_DIR="$work/restored"
if "$server" pg-restore "$copy" 2>/dev/null; then exit 1; fi
export MW_DATABASE_URL="$base/restored"
printf 'damaged' > "$copy/attachments/synthetic"
if "$server" pg-restore "$copy" 2>/dev/null; then exit 1; fi
test ! -e "$MW_DATA_DIR/attachments"
printf 'file' > "$copy/attachments/synthetic"
"$server" pg-restore "$copy"
cmp "$MW_DATA_DIR/attachments/synthetic" "$work/original/attachments/synthetic"
# В восстановленной базе уже есть исходный пользователь.
if openssl rand -hex 24 | "$server" create-admin --login local_admin >/dev/null 2>&1; then exit 1; fi
openssl rand -hex 24 | "$server" create-admin --login another_admin >/dev/null

# Если оригинал потерян, дамп и оставшиеся вложения всё равно можно восстановить.
docker exec -u postgres "$container" createdb -O mywork partial_restore
docker exec -i -u postgres "$container" psql -X -v ON_ERROR_STOP=1 -d mywork <<'SQL'
INSERT INTO attachments(id,kind,name,content_type,size,path,created_at)
VALUES (4512,'file','lost.bin','application/octet-stream',4,'attachments/synthetic-lost',CURRENT_TIMESTAMP);
SQL
export MW_DATABASE_URL="$base/mywork" MW_DATA_DIR="$work/original"
mkdir "$work/partial"
if "$server" pg-backup "$work/partial" >"$work/out" 2>"$work/error"; then exit 1; fi
partial=$(echo "$work"/partial/pg-*)
test -s "$partial/mywork.dump"
test ! -e "$partial/.mywork-source"
grep -q '4512' "$work/error"
grep -q 'missing-attachments.txt' "$work/error"
grep -Fq "$partial" "$work/out"
test "$(cat "$partial/missing-attachments.txt")" = 4512
grep -Eq '"missing_attachments": *1' "$partial/mywork-postgres.json"
cmp "$partial/attachments/synthetic" "$work/original/attachments/synthetic"
export MW_DATABASE_URL="$base/partial_restore" MW_DATA_DIR="$work/partial_restored"
"$server" pg-restore "$partial" 2>"$work/error"
grep -q 'не хватает файлов вложений: 1' "$work/error"
cmp "$MW_DATA_DIR/attachments/synthetic" "$work/original/attachments/synthetic"
test "$(docker exec -u postgres "$container" psql -XAt -d partial_restore -c 'SELECT id FROM attachments WHERE id = 4512')" = 4512
