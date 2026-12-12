#!/bin/sh
# Только при создании пустого тома PostgreSQL. У процесса MyWork своя роль без прав администратора.
set -eu
password=$(cat /run/secrets/app_password)
case "$password" in
    ''|*[!0-9a-fA-F]*) echo "Ожидается непустой пароль в шестнадцатеричном формате" >&2; exit 1 ;;
esac
export MYWORK_PASSWORD="$password"
psql -X --username postgres --dbname postgres --set ON_ERROR_STOP=1 <<'SQL'
\getenv app_password MYWORK_PASSWORD
CREATE ROLE mywork LOGIN PASSWORD :'app_password';
CREATE DATABASE mywork OWNER mywork;
SQL
