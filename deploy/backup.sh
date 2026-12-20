#!/bin/sh
# На время снимка останавливаем только MyWork, PostgreSQL продолжает работать.
set -eu
umask 077

compose() { docker compose -f "${MW_COMPOSE_FILE:?Укажите полный путь к compose.yaml}" "$@"; }

if [ "$#" -gt 2 ] || { [ "$#" -eq 2 ] && [ "$2" != --include-workfiles ]; }; then
    echo "После способа запуска допустим только ключ --include-workfiles" >&2
    exit 1
fi

case "${1:-}" in
    systemd)
        systemctl is-active --quiet mywork.service
        stop_server() { systemctl stop mywork.service; }
        start_server() { systemctl start mywork.service; }
        backup() { runuser -u mywork -- /usr/local/bin/mw-server pg-backup /var/backups/mywork "$@"; }
        ;;
    compose)
        running=$(compose ps --status running --services server)
        test "$running" = server || { echo "Сервер MyWork не запущен" >&2; exit 1; }
        stop_server() { compose stop server; }
        start_server() { compose start server; }
        backup() {
            compose run --rm --no-deps -T -v /var/backups/mywork:/backup server pg-backup /backup "$@"
        }
        ;;
    *) echo "Укажите способ запуска сервера, systemd или compose" >&2; exit 1 ;;
esac
shift

restart() {
    status=$?
    trap - EXIT HUP INT TERM
    start_server || { echo "Не удалось запустить сервер после копирования" >&2; exit 1; }
    exit "$status"
}
trap restart EXIT
trap 'exit 1' HUP INT TERM
stop_server
backup "$@"
