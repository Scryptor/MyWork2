"""Чтение собственных журналов через уже проверенный SSH, без запуска установщика."""
import json
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import time


def open_log(folder, trace):
    if not re.fullmatch("[0-9a-f]{32}", trace):
        raise ValueError("Неверный номер журнала")
    info = folder.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.geteuid() or info.st_mode & 0o077:
        raise PermissionError("Неверная папка журнала")
    fd = os.open(folder / (trace + ".jsonl"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    file = os.fdopen(fd, "rb")
    info = os.fstat(fd)
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != os.geteuid() or info.st_nlink != 1
            or info.st_mode & 0o077 or info.st_mtime < time.time() - 7 * 86400):
        file.close()
        raise PermissionError("Журнал недоступен или срок хранения истёк")
    return file


def background(folder, install):
    if not re.fullmatch("[0-9a-f]{32}", install):
        raise ValueError("Неверный номер установки")
    result = {}
    if not folder.exists():
        return result
    for path in folder.glob("*.jsonl"):
        try:
            if not stat.S_ISREG(path.lstat().st_mode):
                continue
            with open_log(folder, path.stem) as file:
                head = json.loads(file.readline(4096))
            if (head.get("trace") == path.stem and head.get("install") == install
                    and head.get("action") in ("scheduled", "rollback", "boot")):
                result[path.stem] = [head["action"], head["at_ms"]]
        except (FileNotFoundError, ValueError, KeyError, AttributeError, PermissionError):
            continue
    return result


def copy(folder, trace, offset, out):
    with open_log(folder, trace) as file:
        if not 0 <= offset <= os.fstat(file.fileno()).st_size:
            raise ValueError("Журнал изменён")
        file.seek(offset)
        shutil.copyfileobj(file, out)


if __name__ == "__main__":
    directory = Path("/var/log/mywork-vps")
    if sys.argv[1] == "list":
        print(json.dumps(background(directory, sys.argv[2])))
    else:
        try:
            copy(directory, sys.argv[2], int(sys.argv[3]), sys.stdout.buffer)
        except FileNotFoundError:
            sys.exit(44)
