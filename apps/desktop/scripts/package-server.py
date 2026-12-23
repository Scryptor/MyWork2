"""Серверные архивы Linux, Windows и локальная сборка для Mac."""
import os
import re
import shutil
import subprocess
import tarfile
from pathlib import Path

platform, version = os.environ["PLATFORM"], os.environ["VERSION"]
if platform not in {"windows_x64", "linux_x64", "macos_arm64"}:
    raise SystemExit("Неизвестная платформа сервера")
if not re.fullmatch(r"[0-9]+[.][0-9]+[.][0-9]+(?:-[a-zA-Z0-9.-]+)?", version):
    raise SystemExit("Неверная версия сервера")
windows = platform == "windows_x64"
binary = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release" / ("mw-server.exe" if windows else "mw-server")
if subprocess.check_output([binary, "--version"], text=True).strip() != "mw-server " + version:
    raise SystemExit("Версия исполняемого файла не соответствует тегу")
ui = Path("apps/ui/build")
for name in ("index.html", "licenses/README.txt"):
    if not (ui / name).stat().st_size:
        raise SystemExit("Пустой файл " + name)
if any(f.is_symlink() or f.name.startswith(".env") or f.suffix in {".db", ".sqlite", ".key", ".pem"} for f in ui.rglob("*")):
    raise SystemExit("В интерфейсе обнаружена ссылка или посторонние данные")

tmp = Path(os.environ["RUNNER_TEMP"])
stage = tmp / "server"
stage.mkdir()
shutil.copy2(binary, stage)
shutil.copy2("LICENSE", stage)
shutil.copytree(ui, stage / "ui")
guide = Path("docs/server-deploy.md").read_text(encoding="utf-8")
def section(heading):
    return guide.split("## " + heading + "\n", 1)[1].split("\n## ", 1)[0].strip()

if windows:
    for file in ("MyWork.xml", "backup.ps1"):
        shutil.copy2(Path("deploy/windows") / file, stage)
    install = section("Windows").replace("../deploy/windows/", "")
    install = install.replace(", как для Linux", " с именем `mywork`")
elif platform == "linux_x64":
    (stage / "deploy").mkdir()
    for file in ("mywork.service", "mywork-backup.service", "mywork-backup.timer", "backup.sh"):
        shutil.copy2(Path("deploy") / file, stage / "deploy")
    install = "```sh\nsudo useradd " + section("Linux с systemd").split("sudo useradd ", 1)[1]
    install = install.replace("target/release/mw-server", "./mw-server").replace("apps/ui/build/", "ui/")
    install = install.replace("../deploy/", "deploy/")
else:
    install = """Запускайте сервер из распакованной папки под отдельной учётной записью.
Создайте роль `mywork` и базу `mywork` с этой ролью в качестве владельца.
Сохраните пароль в `~/.pgpass` с правами `0600`. Для новой пустой базы создайте администратора один раз.

```sh
export MW_UI_DIR="$PWD/ui"
export MW_DATA_DIR="$HOME/Library/Application Support/MyWorkServer"
export MW_DATABASE_URL="postgres://mywork@127.0.0.1:5432/mywork"
./mw-server create-admin --login admin
./mw-server --listen 127.0.0.1:8080 --trusted-proxy 127.0.0.1 serve
```"""

docs = f"https://github.com/Scryptor/MyWork2/blob/v{version}/docs"
connection = re.sub(r" В Docker [^\n]+", "", section("Подключение рабочих мест"))
connection = connection.replace("(server-status.md)", f"({docs}/server-status.md)")
readme = f"""# Сервер MyWork {version}

Распакуйте архив целиком. Команды выполняйте из его корня. Установите PostgreSQL 17 с клиентскими
утилитами. В примерах используются база и роль `mywork` без прав администратора PostgreSQL.
Формат строки файла паролей — `127.0.0.1:5432:mywork:mywork:ПАРОЛЬ`.

Для существующей мастерской сначала сделайте резервную копию базы и вложений.
При переходе на выделенный сервер до первого запуска выполните [перенос SQLite]({docs}/server-transfer.md)
или [импорт MyWork 2]({docs}/server-import.md). Администратора создавайте только при отсутствии пользователей.

## Установка

{install}

## Подключение рабочих мест

{connection}

[Настройка сервера, копирование и восстановление]({docs}/server-deploy.md)
· [Авторские права](LICENSE) · [Сторонние компоненты](ui/licenses/README.txt)
"""
(stage / "README.md").write_text(readme, encoding="utf-8")
archive = tmp / f"MyWork-Server_{version}_{platform}"
if windows:
    shutil.make_archive(str(archive), "zip", stage)
else:
    def public_member(member):
        member.uid = member.gid = 0
        member.uname = member.gname = ""
        member.mode = 0o755 if member.isdir() or member.mode & 0o111 else 0o644
        return member

    with tarfile.open(str(archive) + ".tar.gz", "w:gz") as package:
        package.add(stage, arcname=".", filter=public_member)
