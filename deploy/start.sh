#!/bin/sh
set -eu
umask 077
if [ -f /run/secrets/app_password ]; then
    password=$(cat /run/secrets/app_password)
    case "$password" in
        ''|*[!0-9a-fA-F]*) echo "Ожидается непустой пароль в шестнадцатеричном формате" >&2; exit 1 ;;
    esac
    export MW_DATABASE_URL="postgres://mywork:$password@db:5432/mywork"
fi
: "${MW_DATABASE_URL:?Укажите адрес PostgreSQL}"
exec /usr/local/bin/mw-server "$@"
