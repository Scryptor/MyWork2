#!/bin/sh
# Проверяем остановку и возврат сервера только с подставными командами.
set -eu
cd "$(dirname "$0")"/..
temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT
export TRACE="$temp/trace" PATH="$temp:$PATH"
cat > "$temp/command" <<'STUB'
#!/bin/sh
printf '%s\n' "$(basename "$0") $*" >> "$TRACE"
case "$*" in
  *"ps --status running"*) [ "$FAIL" = idle ] || echo server ;;
  "is-active "*) [ "$FAIL" != idle ] ;;
  *"pg-backup "*)
    if [ "$FAIL" = hup ]; then kill -HUP "$PPID"; fi
    [ "$FAIL" != backup ] ;;
  *"start "*) [ "$FAIL" != start ] ;;
esac
STUB
chmod +x "$temp/command"
for name in docker systemctl runuser; do ln -s "$temp/command" "$temp/$name"; done
for mode in systemd compose; do
    : > "$TRACE"
    MW_COMPOSE_FILE=/etc/mywork/compose.yaml FAIL=none sh ./backup.sh "$mode" --include-workfiles
    sed -n 3p "$TRACE" | grep -q ' pg-backup .* --include-workfiles$'
    for fail in none backup idle start hup; do
        runner=sh
        if [ "$fail" = hup ]; then
            if ! command -v dash >/dev/null 2>&1; then
                echo "Нет dash, пропущена проверка HUP для $mode" >&2
                continue
            fi
            runner=dash
        fi
        : > "$TRACE"
        if MW_COMPOSE_FILE=/etc/mywork/compose.yaml FAIL=$fail "$runner" ./backup.sh "$mode" >"$temp/log" 2>&1; then
            test "$fail" = none
        else
            test "$fail" != none
        fi
        if [ "$fail" = idle ]; then
            test "$(wc -l < "$TRACE")" -eq 1
        else
            # Ровно по одной остановке, копии и попытке запуска, в этом порядке.
            sed -n 2p "$TRACE" | grep -q ' stop '
            sed -n 3p "$TRACE" | grep -q ' pg-backup '
            if grep -q 'include-workfiles' "$TRACE"; then exit 1; fi
            sed -n 4p "$TRACE" | grep -q ' start '
            test "$(wc -l < "$TRACE")" -eq 4
        fi
    done
done
