#!/bin/bash
# Сверяем локально установщик и архив обновления до передачи файлов в черновик.
set -euo pipefail
work="$(cd "$1" && pwd -P)"
version="$2"
number="$3"
export TMPDIR="$work/tmp"
check=$(mktemp -d "$work/check.XXXXXXXX")
mkdir "$check"/{volume,update,server}
dmg="$work/mac/02-MyWork_${version}_universal.dmg"
hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$check/volume" </dev/null
trap 'hdiutil detach "$check/volume"' EXIT
ditto "$check/volume/MyWork.app" "$check/MyWork.app"
hdiutil detach "$check/volume"
trap - EXIT
python3 -I - "$work/mac/90-MyWork.app.tar.gz" <<'PY'
from pathlib import PurePosixPath
import sys, tarfile
with tarfile.open(sys.argv[1]) as archive:
    for member in archive:
        path = PurePosixPath(member.name)
        if (not (member.isfile() or member.isdir()) or path.parts[0] != "MyWork.app"
                or ".." in path.parts or member.uid or member.gid
                or member.uname != "root" or member.gname != "wheel"
                or any("xattr" in key for key in member.pax_headers)):
            raise SystemExit("В обновление попали лишние пути или атрибуты файлов")
PY
tar -xzf "$work/mac/90-MyWork.app.tar.gz" -C "$check/update"
tar -xzf "$work/mac/12-MyWork-Server_${version}_macos_arm64.tar.gz" -C "$check/server"
diff -qr "$check/MyWork.app/Contents" "$check/update/MyWork.app/Contents"
for app in "$check/MyWork.app" "$check/update/MyWork.app"; do
    test -x "$app/Contents/MacOS/mw-desktop"
    codesign --verify --deep --strict --verbose=2 "$app"
    plist="$app/Contents/Info.plist"
    [[ "$(plutil -extract CFBundleIdentifier raw -o - "$plist")" = io.github.scryptor.mywork3 ]]
    [[ "$(plutil -extract CFBundleShortVersionString raw -o - "$plist")" = "${version%%-*}" ]]
    [[ "$(plutil -extract CFBundleVersion raw -o - "$plist")" = "$number" ]]
    test -n "$(plutil -extract NSCameraUsageDescription raw -o - "$plist")"
    test -s "$app/Contents/Resources/ui/index.html"
    grep -Fq "MyWork $version" "$app/Contents/Resources/ui/licenses/README.txt"
done
exe="$check/MyWork.app/Contents/MacOS/mw-desktop"
python3 -I -c 'import subprocess,sys; assert sorted(subprocess.check_output(["lipo","-archs",sys.argv[1]],text=True).split())==["arm64","x86_64"]' "$exe"
for arch in arm64 x86_64; do
    lipo "$exe" -thin "$arch" -output "$check/$arch"
    codesign -d --arch "$arch" --entitlements - --xml "$check/MyWork.app" > "$check/camera.plist"
    python3 -I - "$check" "$arch" "$work" "$version" <<'PY'
from pathlib import Path
import json, plistlib, sys
check, arch, work, version = sys.argv[1:]
work = Path(work)
assert plistlib.loads((Path(check)/"camera.plist").read_bytes())["com.apple.security.device.camera"] is True
exe = (Path(check)/arch).read_bytes()
key = json.loads((work/"updater.json").read_bytes())["plugins"]["updater"]["pubkey"]
assert key and key.encode() in exe
notes = (work/"source/docs/releases"/(version+".md")).read_bytes().strip()
assert notes and notes in exe
PY
done
codesign --verify --strict "$check/server/mw-server"
[[ "$(lipo -archs "$check/server/mw-server")" = arm64 ]]
[[ "$("$check/server/mw-server" --version)" = "mw-server $version" ]]
test -s "$check/server/ui/index.html"
grep -Fq "MyWork $version" "$check/server/ui/licenses/README.txt"
(cd "$work/mac" && shasum -a 256 ./*) > "$work/mac.sha256"
printf 'Проверены обе архитектуры, содержимое и сервер. Для проверки запуска используйте отдельный профиль и копию %s\n' "$check/MyWork.app"
