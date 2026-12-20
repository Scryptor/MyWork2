# Мастер MyWork для Ubuntu 24.04. Вход — проверенный каталог SFTP, выход — один JSON.
import codecs
import selectors
import shlex
import traceback
import contextlib
from datetime import datetime
import errno
import fcntl
from functools import cached_property
import hashlib
import http.client
import ipaddress
import json
import os
from pathlib import Path
import platform
import re
import secrets
import shutil
import socket
import ssl
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

ROOT = Path("/var/lib/mywork-vps")
UNITS = Path("/etc/systemd/system")
DOCKER_KEY = Path("/etc/apt/keyrings/mywork-docker.asc")
DOCKER_SOURCE = Path("/etc/apt/sources.list.d/mywork-docker.sources")
SCRIPTS = ("vps.py", "https.py", "compose.yaml", "proxy.compose.yaml", "proxy.conf", "create-db.sh")
HTTPS_ACTIONS = ("diagnose", "publish", "allow_https", "cancel_https", "confirm_https")
ACTIONS = HTTPS_ACTIONS + ("prepare", "reset", "install", "activate", "backup", "check", "start", "start_private", "restart",
           "upgrade", "verify_backup", "export_ca", "export_backup", "cleanup",
           "export_local", "cancel_export", "confirm_export")
FIELDS = ("orders", "clients", "attachments", "rows", "files", "bytes")
API_PORTS = (8080, *range(18080, 18090))
TLS_PORTS = (8443, *range(18443, 18453))
APPROVAL = ("http_port", "https_port", "docker", "engine_version", "compose_version")
GIB = 1024**3
PATH = "/usr/sbin:/usr/bin:/sbin:/bin"


def inspect_fields(group, names):
    return '"%s":{' % group + ",".join(
        '"%s":{{json .%s.%s}}' % (name, group, name) for name in names.split()) + "}"


# Запрашиваем у Docker поля для проверки владения, запуска и прокси.
# Это применяется и при осмотре ещё не подтверждённого контейнера.
CONTAINER_DETAILS = "{" + ",".join((
    '"Image":{{json .Image}}', '"Mounts":{{json .Mounts}}',
    inspect_fields("Config", "Labels Image User Entrypoint Cmd"),
    inspect_fields("State", "Running Status"),
    inspect_fields("NetworkSettings", "Ports"),
    inspect_fields("HostConfig", "PortBindings RestartPolicy NetworkMode PublishAllPorts ReadonlyRootfs "
                   "Privileged CapAdd CapDrop SecurityOpt"),
)) + "}"


class Failure(Exception):
    # Фиксированный код для интерфейса. Технические сведения идут отдельно.

    def __init__(self, code, cause=None):
        super().__init__(code)
        self.cause = cause


class DockerUnavailable(Failure):
    """Отказ до обращения к сокету Docker."""


def issue(stage, code, resource, expected=None, actual=None):
    return dict(stage=stage, code=code, resource=resource, source="server", checked_at=int(time.time()),
                expected=str(expected) if expected is not None else None,
                actual=str(actual) if actual is not None else None)


def require(condition, error):
    if not condition:
        raise Failure(error)


# Файл процесса systemd не зависит от живучести SSH. Для осмотра до
# подтверждения установки направляем те же события сразу на рабочее место.
JOURNALS = Path("/var/log/mywork-vps")
steps = []
sink = None


def forward(line):
    sys.stderr.buffer.write(b"\x1eMW " + line)
    sys.stderr.buffer.flush()


def discard(line):
    pass


def record(message, failed=False, started=None, **fields):
    global sink
    ms = int((time.monotonic() - started) * 1000) if started is not None else None
    event = dict(message=message, failed=failed, ms=ms, at_ms=int(time.time() * 1000), **fields)
    if sink is None:
        steps.append(event)
        return
    if sink is discard:
        return
    # Даже при сбое диска вывод команды не должен попасть в ограниченный
    # управляющий ответ. Пока жив SSH, передаём и строку, на которой упала запись.
    line = json.dumps(event, ensure_ascii=False).encode("utf-8", "backslashreplace") + b"\n"
    while sink is not discard:
        try:
            sink(line)
            return
        except OSError as exc:
            lost = sink is forward
            sink = None
            if lost:
                record(f"Не удалось передать журнал по SSH · {exc}", True)
                sink = discard
            else:
                record(f"Не удалось записать журнал VPS · {exc}", True, journal_failure="partial")
                sink = forward


@contextlib.contextmanager
def journal(trace, action, install):
    global sink
    previous = sink
    file = None
    sink = None
    try:
        if trace is None:
            sink = forward
        else:
            try:
                if not valid_id(trace):
                    raise OSError("Неверный номер журнала")
                JOURNALS.mkdir(mode=0o700, exist_ok=True)
                meta = JOURNALS.lstat()
                if (not stat.S_ISDIR(meta.st_mode) or meta.st_uid != os.geteuid()
                        or meta.st_mode & 0o077):
                    raise OSError("Неверная папка журнала")
                cutoff = time.time() - 7 * 86400
                for old in JOURNALS.glob("*.jsonl"):
                    if valid_id(old.stem):
                        with contextlib.suppress(FileNotFoundError):
                            info = old.lstat()
                            if stat.S_ISREG(info.st_mode) and info.st_mtime < cutoff:
                                old.unlink()
                fd = os.open(JOURNALS / (trace + ".jsonl"),
                             os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
                file = os.fdopen(fd, "wb")

                def append(line):
                    file.write(line)
                    file.flush()
                sink = append
            except OSError as exc:
                record(f"Не удалось открыть журнал VPS · {exc}", True, journal_failure="stream")
                sink = forward
        record(f"Начало · {action}", action=action, install=install, trace=trace)
        try:
            yield
        except Exception:
            record(traceback.format_exc(), True)
            raise
        finally:
            record(f"Запись завершена · {action}", done=True)
    finally:
        sink = previous
        if file:
            try:
                file.close()
            except OSError as exc:
                record(f"Не удалось закрыть журнал VPS · {exc}", True)


def stream_command(args, stdin, cwd, env, timeout):
    # Читаем оба потока одновременно. Двоичные результаты команды нужны и вызывающему коду.
    output = bytearray()
    # stdin не попадает в журнал. Пишем его параллельно с чтением обоих
    # каналов, чтобы заполнение одного из них не остановило команду.
    with subprocess.Popen(args, cwd=cwd, env=env,
                          stdin=subprocess.PIPE if stdin else subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as child, \
            selectors.DefaultSelector() as selector:
        streams = {child.stdout: "stdout", child.stderr: "stderr"}
        decoders = {pipe: codecs.getincrementaldecoder("utf-8")("backslashreplace") for pipe in streams}
        for pipe in streams:
            selector.register(pipe, selectors.EVENT_READ)
        if stdin:
            pending = memoryview(stdin)
            selector.register(child.stdin, selectors.EVENT_WRITE)
        deadline = time.monotonic() + timeout
        try:
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise subprocess.TimeoutExpired(args, timeout)
                for key, _ in selector.select(remaining):
                    pipe = key.fileobj
                    if pipe == child.stdin:
                        try:
                            pending = pending[os.write(pipe.fileno(), pending[:512]):]
                        except BrokenPipeError:
                            pending = None
                        if not pending:
                            selector.unregister(pipe)
                            pipe.close()
                        continue
                    data = os.read(pipe.fileno(), 65536)
                    if pipe == child.stdout:
                        output.extend(data)
                    text = decoders[pipe].decode(data, final=not data)
                    if text:
                        record(text, stream=streams[pipe])
                    if not data:
                        selector.unregister(pipe)
            code = child.wait(timeout=max(0, deadline - time.monotonic()))
        except BaseException:
            child.kill()
            for pipe in streams:
                tail = decoders[pipe].decode(b"", final=True)
                if tail:
                    record(tail, stream=streams[pipe])
            raise
    if code:
        raise subprocess.CalledProcessError(code, args, output=bytes(output))
    return bytes(output)


def access_denied(command):
    # Код 1 сам по себе ничего не говорит о правах. Не распознаём тексты stderr.
    if command == "docker":
        path = "/var/run/docker.sock"
        try:
            return stat.S_ISSOCK(os.stat(path).st_mode) and not os.access(path, os.W_OK)
        except PermissionError:
            return True
        except OSError:
            return False
    if command == "ufw":
        # Для чтения правил netfilter нужен CAP_NET_ADMIN даже у root в контейнере.
        with contextlib.suppress(OSError):
            caps = re.search(r"^CapEff:\s*([0-9a-fA-F]+)$", Path("/proc/self/status").read_text(), re.M)
            return caps is not None and not (int(caps[1], 16) & (1 << 12))
    return False


def run(*args, error="internal", stdin=None, timeout=300, env=None, cwd="/"):
    started = time.monotonic()
    if args[0] == "docker":
        Operation.require_docker()
        args = ("docker", "--host=unix:///var/run/docker.sock", *args[1:])
    label = shlex.join(map(str, args))
    streaming = sink is not None
    record(f"Запуск · {label} · каталог {cwd} · тайм-аут {timeout} с")

    def report(reason, output):
        text = f"{label} · {reason}"
        if not streaming:
            for channel in ("stdout", "stderr"):
                data = getattr(output, channel, None)
                if data:
                    text += f"\n{channel} · " + data.decode(errors="backslashreplace")
        return text

    environment = {"PATH": PATH, "HOME": "/root", "LC_ALL": "C.UTF-8",
                   "DEBIAN_FRONTEND": "noninteractive", **(env or {})}
    try:
        if streaming:
            stdout = stream_command(args, stdin, cwd, environment, timeout)
            result = None
        else:
            result = subprocess.run(
                args, stdin=subprocess.DEVNULL if stdin is None else None, input=stdin,
                stdout=subprocess.PIPE, stderr=None if args[0] == "systemd-run" else subprocess.PIPE, cwd=cwd,
                env=environment, timeout=timeout, check=True,
            )
            stdout = result.stdout
        record(report("код выхода 0", result), started=started, success=True)
        return stdout
    except (OSError, subprocess.SubprocessError) as exc:
        if isinstance(exc, subprocess.CalledProcessError):
            if (args[:2] == ("systemctl", "show") and exc.returncode == 4
                    and b"LoadState=not-found" in (exc.stdout or b"").splitlines()):
                record(report("код выхода 4 · служба отсутствует", exc), started=started, success=True)
                return exc.stdout
            reason = f"код выхода {exc.returncode}"
        elif isinstance(exc, subprocess.TimeoutExpired):
            reason = f"тайм-аут {timeout} с"
        else:
            reason = f"{type(exc).__name__} · {exc}"
        record(report(reason, exc) + "\n" + traceback.format_exc(), True, started)
        denied = isinstance(exc, PermissionError) or (
            isinstance(exc, subprocess.CalledProcessError) and access_denied(args[0]))
        raise Failure("permission" if denied else error) from None


def write(path, data, mode=0o600):
    # Сначала содержимое и права, затем атомарная замена и фиксация каталога.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        tmp = Path(out.name)
        try:
            out.write(data)
            out.flush()
            os.fchmod(out.fileno(), mode)
            os.fsync(out.fileno())
            tmp.replace(path)
        finally:
            tmp.unlink(missing_ok=True)
    fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def read(path, error="request", limit=65536):
    try:
        with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as f:
            info = os.fstat(f.fileno())
            require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, error)
            data = f.read(limit + 1)
            require(len(data) <= limit, error)
            return data
    except OSError as exc:
        if path.name != "mywork-health.json":
            record(f"Чтение файла · {exc}", True)
        raise Failure(error) from None


def parse(data, error):
    try:
        obj = json.loads(data)
        require(isinstance(obj, dict), error)
        return obj
    except (ValueError, RecursionError):
        raise Failure(error) from None


@contextlib.contextmanager
def locked(root, readonly=False):
    path = root.parent / ".mywork-vps.lock"
    if readonly and not path.exists():
        yield
        return
    flags = os.O_RDONLY if readonly else os.O_WRONLY | os.O_CREAT
    fd = os.open(path, flags | os.O_NOFOLLOW, 0o600)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise Failure("busy") from None
        yield
    finally:
        os.close(fd)


def port_free(port, *, required=False):
    try:
        with socket.socket() as sock:
            # Как при повторном bind nginx, закрытые соединения в TIME_WAIT
            # не мешают замене службы. Живой слушатель занимает порт по-прежнему.
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            sock.bind(("0.0.0.0", port))
        return True
    except OSError as exc:
        record(f"bind 0.0.0.0:{port} · {exc}", required)
        return False


def choose_port(ports, occupied=()):
    return next((port for port in ports if port not in occupied and port_free(port)), None)


def space(path):
    return shutil.disk_usage(path).free


def valid_id(value):
    return isinstance(value, str) and re.fullmatch(r"[a-f0-9]{32}", value)


def valid_backup_id(value):
    return isinstance(value, str) and re.fullmatch(
        r"[0-9a-f]{32}|[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}", value
    )


def configuration(request):
    for key in ("mode", "version", "sha256", "postgres", "timezone"):
        require(isinstance(request.get(key), str), "request")
    require(request["mode"] in ("new", "transfer"), "request")
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]+)?", request["version"]), "package")
    require(re.fullmatch(r"[0-9a-f]{64}", request["sha256"]), "package")
    require(re.fullmatch(r"postgres:17-bookworm@sha256:[0-9a-f]{64}", request["postgres"]), "package")
    try:
        ZoneInfo(request["timezone"])
    except (ValueError, ZoneInfoNotFoundError):
        raise Failure("request") from None
    if request["mode"] == "new":
        login = request.get("login")
        require(isinstance(login, str) and login.strip() and login.isprintable(), "request")
    return {key: request.get(key) for key in ("mode", "version", "sha256", "postgres", "timezone", "login")}


def transfer_report(output):
    # При повторе docker logs может вернуть также строки журнала из stderr.
    reports = []
    for line in output.splitlines():
        if line.strip().startswith(b"{"):
            item = parse(line, "uncertain")
            if set(item) == set(FIELDS):
                reports.append(item)
    require(len(reports) == 1, "uncertain")
    report = reports[0]
    require(all(type(v) is int and v >= 0 for v in report.values()), "uncertain")
    return report


def copy_transfer(source, dest, owner=10001):
    # Копируем только снимок и вложения. Не следуем ссылкам даже при смене файла.
    require(not source.is_symlink() and source.is_dir(), "transfer")
    names = {path.name for path in source.iterdir()}
    required = {"mywork.db", "mywork-transfer.json"}
    require(required <= names <= required | {"attachments"}, "transfer")
    remaining = space(dest.parent) // 3
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        base = Path(tmp) / "transfer"
        for folder, dirs, files, parent in os.fwalk(source, follow_symlinks=False):
            target = base / Path(folder).relative_to(source)
            target.mkdir(mode=0o700)
            os.chown(target, owner, -1)
            if target == base:
                require(set(files) == required and set(dirs) <= {"attachments"}, "transfer")
            for name in dirs:
                require(stat.S_ISDIR(os.stat(name, dir_fd=parent, follow_symlinks=False).st_mode), "transfer")
            for name in files:
                info = os.stat(name, dir_fd=parent, follow_symlinks=False)
                require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, "transfer")
                remaining -= info.st_size
                require(remaining >= 0, "disk")
                fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=parent)
                with os.fdopen(fd, "rb") as src, (target / name).open("xb") as out:
                    require(os.path.samestat(info, os.fstat(fd)), "transfer")
                    shutil.copyfileobj(src, out, length=1024**2)
                    require(out.tell() == info.st_size, "transfer")
                os.chown(target / name, owner, -1)
        require(not os.path.lexists(dest), "conflict")
        base.rename(dest)


def state_bytes(state):
    saved = dict(state)
    if saved.get("format") == 2:
        # Читатель 0.2.2 проверяет допустимость state до любой записи.
        saved["phase"] = saved.pop("state")
    return json.dumps(saved).encode()


def https_summary(state):
    public = state["public"]
    proxy = state.get("proxy", "legacy" if public else "none")
    legacy = proxy == "legacy"
    return dict(proxy=proxy, status=state.get("https_status", "confirmed" if public else "off"),
                local="unchecked", rule="unknown", revision=None,
                publication_id=state.get("publication_id"), ip=state.get("ip"),
                bind="0.0.0.0" if legacy else state.get("bind"),
                source="0.0.0.0/0" if legacy else state.get("source"),
                https_port=state["tls_port"] if public else None, ca_sha256=state.get("ca"),
                deadline=state.get("deadline"), rollback=state.get("rollback", "none"),
                rollback_issue=state.get("rollback_issue"), issue=state.get("https_issue"),
                archive_issue=state.get("archive_issue"), backup_ready=False)


class Operation:
    def __init__(self, root, inbox):
        self.root = root
        self.inbox = inbox
        self.state = {}
        self.reply = {}
        self.pending = None
        self.listeners = {}
        self.read_state()

    @cached_property
    def https(self):
        # -I не добавляет каталог скрипта в sys.path. При осмотре через python -c
        # второй файл не нужен, при запуске службы оба файла проверены по суммам.
        if "Publication" not in globals():
            path = Path(__file__).absolute().with_name("https.py")
            exec(compile(read(path, "package", 1024**2), str(path), "exec"), globals())
        return Publication(self)

    @property
    def manager(self):
        if self.state.get("management"):
            return self.root / ("management-" + self.state["management"])
        return self.release

    @property
    def backup_script(self):
        # При переходе с 0.2.2 у старой пары ещё нет нового скрипта. После
        # обновления задание запускает поставку актуальной пары, а у прокси
        # остаётся отдельный проверенный комплект со своим Compose.
        if self.state.get("upgrade_id") and "https.py" in self.state.get("files_sha256", {}):
            return self.release
        return self.manager

    def read_state(self):
        if self.root.is_symlink():
            self.fail("ownership", "symlink", str(self.root))
        if not self.root.exists():
            self.state = dict(state="empty", step="inspect", install_id="", operation_id=None, public=False,
                              error=None, report=None, last_backup=None)
            return
        info = self.root.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid()
                and info.st_mode & 0o077 == 0, "conflict")
        saved = parse(read(self.root / "status.json", "conflict"), "conflict")
        if "format" in saved:
            require(saved["format"] == 2 and "state" not in saved and "phase" in saved, "conflict")
            saved["state"] = saved.pop("phase")
        require(saved.get("state") in ("staging", "active", "exporting", "archived") and valid_id(saved.get("install_id"))
                and "config" in saved, "conflict")
        require(saved.get("api_port") in API_PORTS and saved.get("tls_port") in TLS_PORTS, "conflict")
        require(configuration(saved["config"]) == saved["config"], "conflict")
        install = saved["install_id"]
        if "slot" in saved:
            require(valid_id(saved.get("upgrade_id")) and saved["slot"] == "pair-" + saved["upgrade_id"]
                    and saved.get("project") == "mywork-test-" + saved["upgrade_id"], "conflict")
        elif "approval" in saved:
            require(saved.get("project") == "mywork-" + install, "conflict")
        else:
            require(saved.get("project", "mywork-vps") == "mywork-vps", "conflict")
        if "management" in saved:
            require(re.fullmatch(r"[a-f0-9]{64}", saved["management"]), "conflict")
        self.state = saved
        self.check_paths()

    def check_paths(self):
        for path in (self.root / "releases", self.release, self.root / "secrets", self.root / "backups",
                     self.data, self.data / "postgres", self.data / "files", self.guard, self.root / "transfer",
                     self.root / "secrets/db_password", self.root / "secrets/app_password"):
            if path.is_symlink():
                self.fail("ownership", "symlink", str(path))
        if self.state.get("management"):
            if self.manager.is_symlink() or self.management_digest(self.manager) != self.state["management"]:
                self.fail("ownership", "modified", str(self.manager))
        for name in SCRIPTS:
            path = self.release / name
            if path.is_symlink():
                self.fail("ownership", "symlink", str(path))
            if "files_sha256" in self.state:
                digest = hashlib.sha256(read(path, "conflict", 1024**2)).hexdigest()
                if digest != self.state["files_sha256"].get(name):
                    self.fail("ownership", "modified", str(path))

    @staticmethod
    def management_digest(folder):
        digests = {name: hashlib.sha256(read(folder / name, "package", 1024**2)).hexdigest() for name in SCRIPTS}
        return hashlib.sha256(json.dumps(digests, sort_keys=True).encode()).hexdigest()

    def save(self, **fields):
        updated = {**self.state, **fields}
        write(self.root / "status.json", state_bytes(updated))
        self.state = updated

    def status(self, error=None):
        busy = False
        try:
            with locked(self.root, readonly=True):
                pass
        except Failure:
            busy = True
        fields = ("install_id", "operation_id", "state", "step", "public", "error", "report",
                  "last_backup", "backup_history", "last_verified_backup", "api_port", "tls_port")
        result = {k: self.state[k] for k in fields if k in self.state}
        if self.state["state"] != "empty":
            with contextlib.suppress(Failure):
                health = parse(read(self.data / "files/mywork-health.json", "verify", 4096), "verify")
                if health.get("state") in ("Checking", "Ready", "Partial", "Unavailable", "Unsafe"):
                    result["health_state"] = health["state"]
        result["https"] = https_summary(self.state)
        result.update(self.reply)
        error = error or result.get("error")
        if result["state"] == "empty":
            inspection = result.get("inspection")
            http = inspection["http_port"] if inspection else choose_port(API_PORTS)
            https = inspection["https_port"] if inspection else choose_port(TLS_PORTS)
            # Старый клиент ожидает числа. Только inspection определяет возможность запуска.
            result.update(api_port=http or API_PORTS[0], tls_port=https or TLS_PORTS[0])
        if error and "issue" not in result:
            result["issue"] = issue(result["step"], error, result["state"])
        result.update(ok=not error, error=error, busy=busy, free_bytes=space(self.root.parent),
                      port_free=result["tls_port"] not in self.listeners and port_free(result["tls_port"]), version=self.state.get("config", {}).get("version"))
        result["https"] = dict(result["https"], now=int(time.time()))
        return result

    @property
    def config(self):
        return self.state["config"]

    @property
    def release(self):
        return self.root / "releases" / self.config["version"]

    def fail(self, stage, code, resource, error="conflict", expected=None, actual=None):
        cause = issue(stage, code, resource, expected, actual)
        self.reply.setdefault("issue", cause)
        raise Failure(error, cause)

    def check_space(self, path, required):
        available = space(path)
        if available < required:
            self.fail("disk", "insufficient", str(path), "disk", required, available)

    def check_units(self, fresh):
        units = ["mywork-vps-backup.service", "mywork-vps-backup.timer"]
        if fresh:
            units.extend(("mywork.service", "mywork-vps-proxy.service"))
        for unit in units:
            path = UNITS / unit
            info = self.unit_status(unit)
            if info.get("DropInPaths") or path.is_symlink() or os.path.lexists(UNITS / (unit + ".d")):
                self.fail("ownership", "override", unit)
            if not os.path.lexists(path):
                if info.get("LoadState") != "not-found" or info.get("FragmentPath"):
                    self.fail("ownership", "foreign", unit)
                continue
            if fresh or info.get("FragmentPath") != str(path):
                self.fail("ownership", "foreign", unit)
            expected = self.backup_units()[unit]
            allowed = [expected]
            if self.state.get("management_pending"):
                allowed.append(expected.replace(str(self.manager).encode(), str(self.release).encode()))
            previous = self.state.get("previous")
            if previous and self.state["step"] == "verify":
                old_release = self.root / "releases" / previous["version"]
                allowed.append(expected.replace(str(self.release).encode(), str(old_release).encode()))
                allowed.append(expected.replace(str(self.release).encode(), str(self.manager).encode()))
            if read(path, "conflict") not in allowed:
                self.fail("ownership", "modified", unit)

    def network_facts(self, report):
        if not shutil.which("ufw", path=PATH):
            report["ufw"] = "missing"
        else:
            try:
                status = run("ufw", "status", error="firewall", timeout=10).splitlines()
                if status:
                    report["ufw"] = {b"Status: active": "active", b"Status: inactive": "inactive"}.get(
                        status[0], "unknown")
            except Failure as exc:
                if str(exc) == "permission":
                    report["ufw"] = "denied"
        try:
            links = json.loads(run("ip", "-j", "-4", "addr", "show", "up", "scope", "global",
                                   error="network", timeout=10))
            for link in links:
                if re.fullmatch(r"docker\d+|br-[0-9a-f]{12}|veth.*", link["ifname"]):
                    continue
                for addr in link["addr_info"]:
                    if addr["family"] == "inet" and addr["scope"] == "global":
                        iface = ipaddress.IPv4Interface((addr["local"], addr["prefixlen"]))
                        if not (iface.ip.is_loopback or iface.ip.is_multicast or iface.ip.is_unspecified):
                            report["addresses"].append(dict(address=str(iface.ip), network=str(iface.network)))
            require(len(report["addresses"]) <= 64, "network")
            report["addresses_known"] = True
        except (Failure, ValueError, TypeError, KeyError):
            report["addresses"] = []
        try:
            listeners = run("ss", "-lntpH", error="network", timeout=10)
        except Failure as exc:
            report["services_status"] = "denied" if str(exc) == "permission" else "unknown"
            return
        report["services_status"] = "checked"
        for line in listeners.decode(errors="replace").splitlines():
            fields = line.split()
            if len(fields) < 5:
                continue
            number = fields[3].rpartition(":")[2]
            if number.isdigit() and int(number) in (80, 443, *API_PORTS, *TLS_PORTS):
                owner = re.search(r'users:\(\("(caddy|nginx|apache2|traefik|docker-proxy|haproxy)"', line)
                self.listeners[int(number)] = owner[1] if owner else None

    def repository_files(self, complete=False):
        setup = self.state.get("docker_setup", {})
        if setup:
            require(setup.get("install_id") == self.state["install_id"]
                    and self.state["state"] == "staging" and self.state["approval"]["docker"] == "missing",
                    "identity")
        for path, key in ((DOCKER_KEY, "key"), (DOCKER_SOURCE, "source")):
            if path.parent.is_symlink() or path.is_symlink():
                self.fail("docker", "foreign", str(path))
            if os.path.lexists(path):
                if not setup or hashlib.sha256(read(path, "conflict")).hexdigest() != setup[key]:
                    self.fail("docker", "foreign", str(path))
            elif complete:
                self.fail("docker", "missing", str(path))

    @staticmethod
    def require_docker(pending=False):
        unit = "docker.service"
        code = actual = "unknown"
        try:
            info = Operation.unit_status(unit)
        except (Failure, UnicodeError) as exc:
            if str(exc) == "permission":
                code = actual = "denied"
        else:
            state = info.get("ActiveState")
            if info.get("LoadState") == "loaded":
                if state == "active" or pending and state in ("inactive", "failed"):
                    return info
                if state in ("inactive", "failed", "deactivating"):
                    code, actual = "stopped", state
            elif info.get("LoadState") == "not-found":
                actual = "not-found"
        raise DockerUnavailable("permission" if code == "denied" else "docker",
                                issue("docker", code, unit, "active", actual))

    def package_fingerprint(self):
        self.repository_files(complete=True)
        packages = run("dpkg-query", "-W", "-f=${Package} ${Version}\\n", "docker-ce", "docker-ce-cli",
                       "containerd.io", "docker-compose-plugin", error="docker")
        require(packages.strip(), "docker")
        return hashlib.sha256(packages).hexdigest()

    def pending_service(self):
        if self.package_fingerprint() != self.state["docker_setup"]["packages"]:
            self.fail("docker", "changed", "docker-ce")
        info = self.require_docker(pending=True)
        if (info.get("FragmentPath") not in ("/usr/lib/systemd/system/docker.service",
                                             "/lib/systemd/system/docker.service")
                or info.get("DropInPaths")):
            self.fail("docker", "foreign", "docker.service")
        return info.get("ActiveState") == "active"

    def inspect_packages(self, report):
        packages = run("dpkg-query", "-W", "-f=${db:Status-Status} ${Package}\n", error="docker")
        require(packages.strip(), "docker")
        conflicts = {"docker.io", "docker-doc", "docker-compose", "docker-compose-v2", "podman",
                     "podman-docker", "containerd", "runc", "docker-ce", "docker-ce-cli", "containerd.io",
                     "docker-compose-plugin", "moby-engine"}
        for row in packages.decode().splitlines():
            status, package = row.split()
            if package in conflicts and status not in ("not-installed", "config-files"):
                report["docker"] = "conflict"
                self.fail("docker", "package_conflict", package)
        self.repository_files()
        for path in ("/var/run/docker.sock", "/etc/docker/daemon.json", "/var/lib/docker", "/var/snap/docker"):
            if os.path.lexists(path):
                report["docker"] = "conflict"
                self.fail("docker", "foreign", str(path))
        for unit in ("docker.service", "docker.socket", "containerd.service"):
            info = self.unit_status(unit)
            if (info.get("LoadState") != "not-found" or info.get("FragmentPath") or info.get("DropInPaths")
                    or os.path.lexists(UNITS / unit) or os.path.lexists(UNITS / (unit + ".d"))):
                report["docker"] = "conflict"
                self.fail("docker", "foreign", unit)
        report["docker"] = "missing"

    def docker_version(self, report):
        version = run("docker", "version", "--format", "{{.Server.Version}}", error="docker", timeout=20)
        version = version.strip().decode()
        require(re.fullmatch(r"\d+\.\d+\.\d+[\w.+~-]{0,64}", version), "docker")
        report["engine_version"] = version
        if int(version.split(".")[0]) < 28:
            report["docker"] = "incompatible"
            self.fail("docker", "incompatible", "engine", "docker", "28+", version)
        compose = run("docker", "compose", "version", "--short", error="docker", timeout=20)
        compose = compose.strip().decode().removeprefix("v")
        require(re.fullmatch(r"\d+\.\d+\.\d+[\w.+~-]{0,64}", compose), "docker")
        report["compose_version"] = compose
        if int(compose.split(".")[0]) < 2:
            report["docker"] = "incompatible"
            self.fail("docker", "incompatible", "compose", "docker", "2+", compose)
        report["docker"] = "compatible"

    def containers(self):
        # Не просим Docker возвращать команды, окружение и чужие метки.
        fields = '{"ID":{{json .ID}},"Names":{{json .Names}},"State":{{json .State}},"Ports":{{json .Ports}}}'
        data = run("docker", "ps", "-a", "--no-trunc", "--format", fields, error="docker")
        result = {}
        for line in data.splitlines():
            item = parse(line, "docker")
            require(all(isinstance(item.get(k), str) for k in ("ID", "Names", "State", "Ports")), "docker")
            result[item["Names"]] = item
            if item["State"] == "running":
                for start, end in re.findall(r":(\d+)(?:-(\d+))?->[\d-]+/tcp", item["Ports"]):
                    for port in (80, 443, *API_PORTS, *TLS_PORTS):
                        if int(start) <= port <= int(end or start):
                            self.listeners.setdefault(port, None)
        return result

    def check_tag(self, config):
        tag = "mywork-server:" + config["version"]
        current = run("docker", "image", "ls", "--no-trunc", "-q", tag, error="docker").strip()
        if current and current.decode() != self.state.get("loaded", {}).get(tag):
            self.fail("ownership", "foreign", tag)
        return tag, current.decode()

    def check_project(self, project, job, containers, fresh):
        label = "label=com.docker.compose.project=" + project
        matches = run("docker", "ps", "-aq", "--no-trunc", "--filter", label, error="docker").decode().split()
        roles = {project + "-db-1": "db", project + "-server-1": "server", job: "server"}
        for name, item in containers.items():
            ident = item["ID"]
            if ident in matches or name in roles:
                if fresh or name not in roles or ident not in matches:
                    self.fail("ownership", "foreign", project)
                matches.remove(ident)
                self.check_container(ident, roles[name], name == job)
        if matches:
            self.fail("ownership", "foreign", project)
        if run("docker", "volume", "ls", "-q", "--filter", label, error="docker").strip():
            self.fail("ownership", "foreign", project + " (volume)")
        network = project + "_default"
        networks = run("docker", "network", "ls", "--format", "{{.Name}}", error="docker").decode().split()
        owned = run("docker", "network", "ls", "--format", "{{.Name}}", "--filter", label,
                    error="docker").decode().split()
        if owned or network in networks:
            if fresh or owned != [network] or networks.count(network) != 1:
                self.fail("ownership", "foreign", network)
            raw = run("docker", "network", "inspect", "--format", "{{json .Labels}}", network, error="docker")
            labels = parse(raw, "conflict")
            if (labels.get("com.docker.compose.network") != "default"
                    or self.state.get("approval") and labels.get("io.mywork.installation") != self.state["install_id"]):
                self.fail("ownership", "foreign", network)

    def inspect_docker_resources(self, report):
        fresh = self.state["state"] == "empty"
        containers = self.containers()
        report["running"] = sum(c["State"] == "running" for c in containers.values())
        report["stopped"] = len(containers) - report["running"]
        if fresh or self.state["state"] == "staging":
            store = run("docker", "info", "--format", "{{.DockerRootDir}}", error="docker").strip().decode()
            require(Path(store).is_absolute(), "docker")
            self.check_space(Path(store), 3 * GIB)
        if self.pending:
            install, operation, config = self.pending
            self.check_project("mywork-" + install, "mywork-setup-" + (operation or install), containers, True)
            self.check_tag(config)
        elif not fresh:
            self.check_project(self.project, self.job(), containers, not self.state.get("image"))

    def preflight(self):
        fresh = self.state["state"] == "empty"
        proxy = self.state.get("proxy", "legacy" if self.state["public"] else "none")
        report = dict(version=1, checked_at=int(time.time()), docker="unknown", engine_version=None,
                      compose_version=None, running=0, stopped=0, services=[], services_status="unknown", addresses=[],
                      addresses_known=False, http_port=None, https_port=None, proxy=proxy, ufw="unknown")
        self.reply["inspection"] = report
        release = platform.freedesktop_os_release()
        require(release.get("ID") == "ubuntu" and release.get("VERSION_ID") == "24.04"
                and platform.machine() == "x86_64" and Path("/run/systemd/system").is_dir(), "unsupported")
        require(os.geteuid() == 0, "permission")
        self.network_facts(report)
        if fresh:
            for path in ("/var/lib/mywork", "/etc/mywork", "/opt/mywork"):
                if os.path.lexists(path):
                    self.fail("ownership", "foreign", path)
            require(not run("dpkg", "--audit", error="unsupported").strip(), "busy")
        self.check_units(fresh)
        if fresh or self.state["state"] == "staging":
            self.check_space(self.root.parent, 3 * GIB)
        try:
            enabling = self.state.get("docker_setup", {}).get("packages")
            if enabling and not self.pending_service():
                report["docker_setup"] = "enable"
            elif shutil.which("docker", path=PATH):
                self.docker_version(report)
                self.inspect_docker_resources(report)
            else:
                self.inspect_packages(report)
                if not fresh and (self.state.get("image") or self.state.get("approval", {}).get("docker") != "missing"):
                    self.fail("docker", "missing", "engine", "docker")
        except DockerUnavailable:
            raise
        except Failure as exc:
            if str(exc) == "permission":
                report["docker"] = "denied"
            self.fail("docker", report["docker"] if report["docker"] != "compatible" else "unknown",
                      "docker", str(exc))
        report["services"] = [dict(port=p, name=n) for p, n in sorted(self.listeners.items())]
        report["http_port"] = (self.state.get("api_port") if self.state["state"] in ("active", "exporting")
                               else choose_port(API_PORTS, self.listeners))
        report["https_port"] = self.state["tls_port"] if self.state["public"] else choose_port(TLS_PORTS, self.listeners)
        if report["http_port"] is None:
            self.fail("port", "unavailable", "http", "port")

    def confirm_install(self, approval, activating=False):
        report = self.reply["inspection"]
        if not isinstance(approval, dict) or set(approval) != set(APPROVAL):
            self.fail("approval", "missing", "installation", "identity")
        for field in APPROVAL:
            if field == "https_port" and approval[field] is None:
                report[field] = None
                continue
            if self.state["state"] == "staging":
                if field in ("http_port", "https_port"):
                    # При повторе свободный порт с меньшим номером не меняет согласованный выбор.
                    selected = approval[field]
                    if (selected in (API_PORTS if field == "http_port" else TLS_PORTS)
                            and selected not in self.listeners and port_free(selected, required=True)):
                        report[field] = selected
                        continue
                    if (activating and field == "https_port" and selected in TLS_PORTS
                            and self.config["mode"] == "transfer" and self.state["step"] == "verify"):
                        continue
                    self.fail("port", "occupied", field.removesuffix("_port"), "port", selected, report[field])
                if self.state.get("docker_setup", {}).get("packages") and approval["docker"] == "missing":
                    # Уже проверили собственные пакеты и службу, осталось завершить её включение.
                    continue
            if type(approval[field]) == type(report[field]) and approval[field] == report[field]:
                continue
            if field in ("http_port", "https_port") and approval[field] is not None:
                port = approval[field]
                if type(port) is int and port in (API_PORTS if field == "http_port" else TLS_PORTS):
                    if port in self.listeners or not port_free(port, required=True):
                        self.fail("port", "occupied", field.removesuffix("_port"), "port", port, report[field])
            self.fail("approval", "changed", field, "identity", report[field])

    def docker(self):
        missing = not shutil.which("docker", path=PATH)
        approval = self.state.get("installed_docker", self.state.get("approval", {}))
        setup = self.state.get("docker_setup", {})
        if missing and not setup.get("packages"):
            require(approval.get("docker") == "missing" and not self.state.get("image"), "identity")
            self.inspect_packages({})
            key = DOCKER_KEY
            require(not key.parent.is_symlink() and not DOCKER_SOURCE.parent.is_symlink(), "conflict")
            key.parent.mkdir(mode=0o755, exist_ok=True)
            source = (
                "Types: deb\nURIs: https://download.docker.com/linux/ubuntu\nSuites: noble\n"
                f"Components: stable\nArchitectures: amd64\nSigned-By: {key}\n"
            ).encode()
            if not key.exists():
                run("apt-get", "update", error="docker", timeout=600)
                run("apt-get", "install", "-y", "--no-remove", "--no-upgrade", "--no-install-recommends",
                    "ca-certificates", "curl", error="docker", timeout=600)
                data = run("curl", "--max-time", "60", "-fsS", "https://download.docker.com/linux/ubuntu/gpg",
                           error="docker")
                require(data.startswith(b"-----BEGIN PGP PUBLIC KEY BLOCK-----"), "docker")
                expected = dict(install_id=self.state["install_id"], key=hashlib.sha256(data).hexdigest(),
                                source=hashlib.sha256(source).hexdigest())
                require(not setup or setup == expected, "conflict")
                setup = expected
                self.save(docker_setup=setup)
                require(not os.path.lexists(key), "conflict")
                write(key, data, 0o644)
            if not os.path.lexists(DOCKER_SOURCE):
                require(setup["source"] == hashlib.sha256(source).hexdigest(), "conflict")
                write(DOCKER_SOURCE, source, 0o644)
            self.repository_files(complete=True)
            run("apt-get", "update", error="docker", timeout=600)
            self.repository_files(complete=True)
            run("apt-get", "install", "-y", "--no-remove", "--no-install-recommends", "docker-ce",
                "docker-ce-cli", "containerd.io", "docker-compose-plugin", error="docker", timeout=1200)
            setup = {**setup, "packages": self.package_fingerprint()}
            self.save(docker_setup=setup)
        if setup.get("packages"):
            self.pending_service()
            run("systemctl", "enable", "--now", "docker.service", error="docker")
        report = {}
        self.docker_version(report)
        if setup.get("packages"):
            approved = {**approval, **report}
            self.save(installed_docker=approved, docker_setup={})
            # До включения службы нельзя узнать раздел Docker и проверить фактические ресурсы.
            inspection = self.reply["inspection"]
            inspection.update(report)
            inspection.pop("docker_setup", None)
            self.inspect_docker_resources(inspection)
            inspection["services"] = [dict(port=p, name=n) for p, n in sorted(self.listeners.items())]
            self.confirm_install(approved)
        elif approval and not self.state.get("image"):
            require(all(approval.get(key) == value for key, value in report.items()), "identity")

    def load_image(self, image, config):
        self.docker()
        tag, existing = self.check_tag(config)
        if not existing:
            run("docker", "image", "load", "-i", image, error="package", timeout=1200)
        identity = run("docker", "image", "inspect", "--format", "{{.Os}}/{{.Architecture}} {{.Id}}",
                       tag, error="package").strip().decode()
        require(re.fullmatch(r"linux/amd64 sha256:[0-9a-f]{64}", identity), "package")
        require(not existing or existing == identity.split()[1], "conflict")
        self.save(loaded={**self.state.get("loaded", {}), tag: identity.split()[1]})
        run("docker", "pull", "--platform=linux/amd64", config["postgres"], timeout=1200, error="docker")
        return identity.split()[1]

    @property
    def data(self):
        return self.root / self.state.get("slot", "data")

    @property
    def guard(self):
        return (self.data if self.state.get("slot") else self.root) / "guard"

    @property
    def project(self):
        return self.state.get("project", "mywork-vps")

    def compose(self, *args, error="database", stdin=None, timeout=600):
        if args[0] != "ps":
            self.check_paths()
            self.check_project(self.project, self.job(), self.containers(), False)
        env = dict(COMPOSE_DISABLE_ENV_FILE="1", MW_DATA=str(self.data), MW_ROOT=str(self.root), MW_GUARD=str(self.guard),
                   MW_VPS_ID=self.state["install_id"], MW_API_PORT=str(self.state["api_port"]),
                   MW_IMAGE=self.state["image"], MW_POSTGRES=self.config["postgres"],
                   MW_TIMEZONE=self.config["timezone"], MW_GATEWAY=self.state.get("gateway", "127.0.0.1"))
        return run("docker", "compose", "-p", self.project, "-f", self.release / "compose.yaml",
                   *args, error=error, stdin=stdin, env=env, timeout=timeout)

    @contextlib.contextmanager
    def checked_image(self, config):
        # Проверяем именно закрытую копию, которую затем прочтёт docker load.
        with tempfile.TemporaryDirectory(dir=self.root.parent) as tmp:
            image = Path(tmp) / "image.tar.gz"
            incoming = self.inbox / image.name
            require(incoming.is_file() and not incoming.is_symlink(), "package")
            size = incoming.stat().st_size
            require(0 < size <= 4 * GIB, "package")
            self.check_space(image.parent, size * 4 + GIB + 1)
            fd = os.open(incoming, os.O_RDONLY | os.O_NOFOLLOW)
            with os.fdopen(fd, "rb") as src, image.open("xb") as out:
                require(os.fstat(fd).st_nlink == 1, "package")
                shutil.copyfileobj(src, out, length=1024**2)
            with image.open("rb") as src:
                require(hashlib.file_digest(src, "sha256").hexdigest() == config["sha256"], "package")
            yield image

    def prepare(self, config, install_id, operation_id, approval):
        with self.checked_image(config) as image:
            if self.state["state"] == "empty":
                self.pending = install_id, operation_id, config
                self.preflight()
                self.pending = None
                self.confirm_install(approval)
                staged = image.parent / "installation"
                staged.mkdir(mode=0o700)
                bundle = staged / "releases" / config["version"]
                bundle.mkdir(parents=True)
                for name in SCRIPTS:
                    mode = 0o555 if name == "create-db.sh" else 0o600
                    write(bundle / name, read(self.inbox / name, "package", 1024**2), mode)
                for name in ("secrets", "backups", "data", "data/files", "data/postgres", "guard"):
                    (staged / name).mkdir(mode=0o700)
                for name in ("backups", "data/files"):
                    os.chown(staged / name, 10001, -1)
                for name in ("db_password", "app_password"):
                    # Путь закрыт каталогом 0700. В контейнерах файлы читают разные UID.
                    write(staged / "secrets" / name, secrets.token_hex(32).encode(), 0o444)
                if config["mode"] == "new":
                    password = read(self.inbox / "admin.password", "initialize", 4096).removesuffix(b"\n")
                    require(password and b"\r" not in password and b"\n" not in password, "initialize")
                    write(staged / "secrets/admin.password", password + b"\n")
                api_port = approval["http_port"]
                require(port_free(api_port, required=True), "port")
                digests = {name: hashlib.sha256((bundle / name).read_bytes()).hexdigest() for name in SCRIPTS}
                initial = dict(self.state, format=2, api_port=api_port, tls_port=approval["https_port"] or TLS_PORTS[0],
                                  project="mywork-" + install_id, approval=approval, files_sha256=digests,
                                  state="staging", install_id=install_id, operation_id=operation_id,
                                  config=config, step="prepare")
                write(staged / "status.json", state_bytes(initial))
                require(not os.path.lexists(self.root), "conflict")
                staged.rename(self.root)
                self.state = initial
            (self.inbox / "admin.password").unlink(missing_ok=True)
            image_id = self.load_image(image, config)
            self.save(image=image_id, step="database")

    def database(self, persist=True):
        self.compose("up", "-d", "--wait", "--wait-timeout", "180", "db")
        require(read(self.data / "postgres/PG_VERSION", "database").strip() == b"17", "database")
        write(self.guard / "initialized", b"17\n", 0o444)
        gateway = run("docker", "network", "inspect", self.project + "_default", "--format",
                      "{{(index .IPAM.Config 0).Gateway}}", error="docker").strip()
        try:
            self.state["gateway"] = str(ipaddress.IPv4Address(gateway.decode()))
            if persist:
                self.save()
        except ValueError:
            raise Failure("docker") from None

    def check_database(self):
        require(read(self.data / "postgres/PG_VERSION", "database").strip() == b"17", "database")
        require((self.data / "files").is_dir() and not (self.data / "files").is_symlink(), "database")
        self.compose("exec", "-T", "db", "pg_isready", "-h", "127.0.0.1", "-U", "mywork", "-d", "mywork",
                     timeout=15)

    def setup_id(self):
        ident = run("docker", "container", "inspect", "--format", "{{.Id}}", self.job(),
                    error="uncertain").strip().decode()
        self.check_container(ident, "server", True)
        return ident

    def previous_result(self):
        # Контейнер одноразовой команды не удаляем до фиксации её результата.
        ident = self.setup_id()
        raw = run("docker", "container", "inspect", "--format", "{{json .State}}", ident,
                  error="uncertain")
        result = parse(raw, "uncertain")
        require(result.get("Status") == "exited", "uncertain")
        output = run("docker", "logs", ident, error="uncertain")
        require(result.get("ExitCode") == 0, "uncertain")
        return output

    def job(self):
        return "mywork-setup-" + (self.state["operation_id"] or self.state["install_id"])

    def reopen_setup(self):
        # Повтор допустим только до успешного создания владельца. Потеря
        # ответа самой команды не означает, что контейнер завершился с ошибкой.
        if self.config["mode"] != "new" or not self.state.get("attempted") or self.state.get("initialized"):
            return
        try:
            container = self.containers().get(self.job())
            if container is not None:
                ident = container["ID"]
                self.check_container(ident, "server", True)
                raw = run("docker", "container", "inspect", "--format", "{{json .State}}", ident,
                          error="uncertain")
                result = parse(raw, "uncertain")
                code = result.get("ExitCode")
                failed = result.get("Status") == "exited" and type(code) is int and code != 0
                if result.get("Status") != "created" and not failed:
                    return
                run("docker", "logs", ident, error="uncertain")
                run("docker", "rm", ident, error="uncertain")
        except Failure:
            # Прежняя проверка результата остаётся обязательной при любой неопределённости.
            return
        self.save(attempted=False)

    def initialize(self):
        transfer = self.config["mode"] == "transfer"
        password = self.root / "secrets/admin.password"
        if self.state.get("attempted"):
            output = self.previous_result()
            require(output is not None, "uncertain")
        else:
            args = ["run", "--name", self.job(), "--no-deps", "-T"]
            if transfer:
                args.extend(["-v", f"{self.root}/transfer:/source:ro", "server",
                             "transfer-from-sqlite", "/source", "--json"])
                stdin, step = None, "transfer"
            else:
                args.extend(["server", "create-admin", "--login", self.config["login"]])
                stdin, step = read(password, "initialize"), "initialize"
            previous = self.state["step"]
            self.save(attempted=True, step=step)
            try:
                output = self.compose(*args, stdin=stdin, error=step, timeout=7200)
            except DockerUnavailable:
                self.save(attempted=False, step=previous)
                raise
        report = None
        if transfer:
            report = transfer_report(output)
        self.save(initialized=True, report=report, step="verify")
        password.unlink(missing_ok=True)
        with contextlib.suppress(Failure):
            run("docker", "rm", self.setup_id(), error="docker")

    def reset(self):
        # Сначала запрещаем даже опоздавшую активацию. Никакой очистки данных:
        # при обрыве повторяем только недостающие перемещения в закрытый архив.
        require(self.state["state"] == "staging" and self.config["mode"] == "transfer", "identity")
        if self.state["step"] == "cancelled":
            return
        require(not (self.root / "data/files/mywork-health.json").exists(), "identity")
        if self.state.get("image"):
            labels = ("--filter", "label=com.docker.compose.project=" + self.project,
                      "--filter", "label=com.docker.compose.service=server")
            require(not run("docker", "ps", "-q", *labels, error="docker").strip(), "busy")
            require(not run("docker", "ps", "-aq", *labels, "--filter", "label=com.docker.compose.oneoff=False",
                            error="docker").strip(), "identity")
        self.save(step="resetting", initialized=False)
        if self.state.get("image"):
            self.compose("down", "--timeout", "90")
        archived = self.root / ("staging-" + self.state["operation_id"])
        archived.mkdir(mode=0o700, exist_ok=True)
        for name in ("data", "guard", "transfer"):
            source = self.root / name
            if source.exists():
                require(not (archived / name).exists(), "conflict")
                source.rename(archived / name)
        self.save(step="cancelled", attempted=False, report=None)

    def install(self, request, only_prepare=False):
        config = configuration(request)
        operation_id = request.get("operation_id")
        if config["mode"] == "transfer":
            require(valid_id(operation_id), "request")
        else:
            require(not only_prepare, "request")
            operation_id = None
        if self.state["state"] != "empty":
            require(self.config == config, "identity")
            if self.state["state"] == "active":
                if self.state["step"] == "verify":
                    self.activate()
                else:
                    self.check_database()
                    self.api()
                self.cleanup()
                return
            if self.state["step"] == "cancelled":
                require(only_prepare and not (self.root / ("staging-" + operation_id)).exists(), "identity")
                for name in ("data", "data/files", "data/postgres", "guard"):
                    (self.root / name).mkdir(mode=0o700, exist_ok=True)
                os.chown(self.root / "data/files", 10001, -1)
                self.save(step="prepare", operation_id=operation_id)
        if not self.state.get("image"):
            self.prepare(config, request["install_id"], operation_id, request.get("approval"))
        if not self.state.get("initialized"):
            self.reopen_setup()
            if not self.state.get("attempted"):
                self.database()
                if only_prepare:
                    self.save(step="database")
                    (self.inbox / "image.tar.gz").unlink(missing_ok=True)
                    return
                if config["mode"] == "transfer" and not (self.root / "transfer").exists():
                    copy_transfer(self.inbox / "transfer", self.root / "transfer")
            self.initialize()
        self.check_database()
        if config["mode"] == "new":
            self.activate()
        else:
            self.save(step="verify")
        self.cleanup()

    def activate(self):
        require(self.state.get("initialized"), "uncertain")
        self.check_database()
        self.https.pause()
        # Даже если ответ потерян, после этой записи нельзя начинать новую мастерскую.
        self.save(state="active", step="verify")
        self.compose("up", "-d", "--no-build", "--no-deps", "server", error="restart")
        self.api()
        self.schedule()
        self.save(step="ready" if self.state["public"] else "private_ready")
        self.https.resume()
        if (self.root / "transfer").is_dir():
            shutil.rmtree(self.root / "transfer")

    def cleanup(self):
        warm = self.inbox / "warm"
        if os.path.lexists(warm):
            owner = self.inbox.stat().st_uid
            info = warm.lstat()
            require(stat.S_ISDIR(info.st_mode) and info.st_uid == owner, "transfer")
            with contextlib.ExitStack() as stack:
                fd = os.open(warm, os.O_DIRECTORY | os.O_NOFOLLOW)
                stack.callback(os.close, fd)
                require(os.path.samestat(info, os.fstat(fd)), "transfer")
                names = os.listdir(fd)
                for name in names:
                    meta = os.stat(name, dir_fd=fd, follow_symlinks=False)
                    require(re.fullmatch(r"[a-f0-9]{64}", name) and stat.S_ISREG(meta.st_mode)
                            and meta.st_nlink == 1 and meta.st_uid == owner, "transfer")
                for name in names:
                    os.unlink(name, dir_fd=fd)
            warm.rmdir()
        for name in ("admin.password", "server.key", "server.crt", "ca.crt", "image.tar.gz", "backup.tar"):
            (self.inbox / name).unlink(missing_ok=True)
        source = self.inbox / "transfer"
        if source.is_dir() and not source.is_symlink():
            require({p.name for p in source.iterdir()} <= {"attachments", "mywork.db", "mywork-transfer.json"},
                    "transfer")
            shutil.rmtree(source)

    def api(self, port=None):
        for attempt in range(30):
            started = time.monotonic()
            label = f"HTTP 127.0.0.1:{port or self.state['api_port']} · попытка {attempt + 1}"
            connection = http.client.HTTPConnection("127.0.0.1", port or self.state["api_port"], timeout=3)
            try:
                connection.request("GET", "/api/v1/server-info")
                response = connection.getresponse()
                record(f"{label} · /api/v1/server-info · HTTP {response.status}", response.status != 200, started,
                       api_attempt=attempt + 1)
                if response.status == 200:
                    info = parse(response.read(65536), "verify")
                    expected = dict(app="mw", version=self.config["version"], vps_id=self.state["install_id"],
                                    auth_required=True, has_users=True)
                    actual = {k: info.get(k) for k in expected}
                    matches = actual == expected and actual["auth_required"] is True and actual["has_users"] is True
                    record(f"{label} · ожидалось {expected} · получено {actual}", not matches, started,
                           api_attempt=attempt + 1)
                    require(matches, "verify")
                    connection.request("GET", "/api/v1/about")
                    status = connection.getresponse().status
                    record(f"{label} · /api/v1/about · HTTP {status}, ожидался 401", status != 401, started,
                           api_attempt=attempt + 1, success=status == 401)
                    require(status == 401, "verify")
                    return
            except (OSError, http.client.HTTPException) as exc:
                record(f"{label} · {exc}", True, started, api_attempt=attempt + 1)
            finally:
                connection.close()
            if attempt < 29:
                time.sleep(1)
        raise Failure("verify")

    def backup_units(self):
        # systemd принимает явную зону IANA. Локальные часы VPS не меняются.
        service = (
            "[Unit]\nDescription=Резервная копия MyWork\nAfter=docker.service\n"
            "[Service]\nType=oneshot\nUMask=0077\nTimeoutStartSec=3h\n"
            f"ExecStart=/usr/bin/python3 -I -B {self.backup_script}/vps.py scheduled\n"
        ).encode()
        timer = (
            "[Unit]\nDescription=Ежедневная копия MyWork\n[Timer]\n"
            f"OnCalendar=*-*-* 03:00:00 {self.config['timezone']}\nPersistent=true\n"
            "[Install]\nWantedBy=timers.target\n"
        ).encode()
        return {"mywork-vps-backup.service": service, "mywork-vps-backup.timer": timer}

    def schedule(self):
        self.check_units(False)
        for unit, contents in self.backup_units().items():
            write(UNITS / unit, contents, 0o644)
        run("systemctl", "daemon-reload", error="backup")
        run("systemctl", "enable", "--now", "mywork-vps-backup.timer", error="backup")

    def backup(self, promote=None):
        self.check_database()
        running = self.compose("ps", "--status", "running", "--services", "server", error="backup")
        require(running.strip() == b"server", "backup")
        backups = self.root / "backups"
        size = int(run("du", "-sb", self.data, error="backup").split()[0])
        require(space(backups) > size + 128 * 1024**2, "disk")
        original = self.project
        before = set(backups.glob("pg-*"))
        self.https.pause()
        try:
            self.compose("stop", "server", error="backup")
            self.compose("run", "--rm", "--no-deps", "-T", "-v", f"{backups}:/backup", "server",
                         "pg-backup", "/backup", "--include-workfiles", error="backup", timeout=7200)
            created = set(backups.glob("pg-*")) - before
            require(len(created) == 1, "backup")
            path = created.pop()
            require(valid_backup_id(path.name[3:]) and (path / "mywork-postgres.json").is_file()
                    and (path / "mywork.dump").is_file() and (path / "attachments").is_dir(), "backup")
            timestamp = int(path.stat().st_mtime)
            local = datetime.fromtimestamp(timestamp, ZoneInfo(self.config["timezone"]))
            info = dict(name=path.name, time=timestamp, local_time=local.replace(tzinfo=None).isoformat(),
                        size=int(run("du", "-sb", path, error="backup").split()[0]), workfiles=True)
            history = [*self.state.get("backup_history", []), info][-10:]
            self.save(last_backup=info, backup_history=history)
            if promote:
                promote(path)
        finally:
            if self.project == original:
                if not port_free(self.state["api_port"], required=True):
                    self.fail("port", "occupied", "http", "port", self.state["api_port"])
                self.compose("start", "server", error="restart")
                self.api()
                self.https.resume()

    def last_copy(self):
        info = self.state.get("last_backup")
        require(info and info["name"].startswith("pg-") and valid_backup_id(info["name"][3:]), "backup")
        path = self.root / "backups" / info["name"]
        require(path.is_dir() and not path.is_symlink()
                and {p.name for p in path.iterdir()} == {"mywork-postgres.json", "mywork.dump", "attachments"},
                "backup")
        return path

    def remove_abandoned_archives(self):
        # Удаляем только архивы нашей установки у того же владельца. Соседние
        # папки могут принадлежать другим приложениям или уже исчезнуть.
        owner = self.inbox.stat().st_uid
        with contextlib.suppress(OSError), contextlib.ExitStack() as stack:
            home = os.open(self.inbox.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
            stack.callback(os.close, home)
            for name in os.listdir(home):
                if name == self.inbox.name or not re.fullmatch(r"\.mw-[a-f0-9]{32}", name):
                    continue
                with contextlib.suppress(OSError, Failure), contextlib.ExitStack() as files:
                    folder = os.open(name, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=home)
                    files.callback(os.close, folder)
                    if os.fstat(folder).st_uid != owner:
                        continue
                    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
                    with os.fdopen(os.open("request.json", flags, dir_fd=folder), "rb") as request:
                        info = os.fstat(request.fileno())
                        if not (stat.S_ISREG(info.st_mode) and info.st_uid == owner
                                and info.st_nlink == 1 and info.st_size <= 65536):
                            continue
                        if parse(request.read(65536), "request").get("install_id") != self.state["install_id"]:
                            continue
                    info = os.stat("backup.tar", dir_fd=folder, follow_symlinks=False)
                    if stat.S_ISREG(info.st_mode) and info.st_uid == owner and info.st_nlink == 1:
                        os.unlink("backup.tar", dir_fd=folder)

    def export_backup(self):
        copy = self.last_copy()
        self.remove_abandoned_archives()
        require(space(self.inbox) > self.state["last_backup"]["size"] + 128 * 1024**2, "disk")

        def regular(item):
            require(item.isreg() or item.isdir(), "backup")
            item.uname = item.gname = ""
            return item

        # Временный архив доступен только владельцу каталога передачи.
        with tempfile.NamedTemporaryFile(dir=self.inbox, delete=False) as file:
            tmp = Path(file.name)
            try:
                with tarfile.open(fileobj=file, mode="w") as archive:
                    archive.add(copy, arcname=copy.name, filter=regular)
                file.flush()
                os.fsync(file.fileno())
                file.seek(0)
                digest = hashlib.file_digest(file, "sha256").hexdigest()
                os.chown(file.fileno(), self.inbox.stat().st_uid, -1)
                tmp.replace(self.inbox / "backup.tar")
                self.reply.update(size=os.fstat(file.fileno()).st_size, sha256=digest)
            finally:
                tmp.unlink(missing_ok=True)

    def export_ca(self):
        require(self.state["public"] and re.fullmatch(r"tls-[0-9a-f]{24}", self.state.get("tls", "")),
                "certificate")
        ca = read(self.root / self.state["tls"] / "ca.crt", "certificate").decode()
        digest = hashlib.sha256(ssl.PEM_cert_to_DER_cert(ca)).hexdigest()
        require(digest == self.state["ca"], "certificate")
        self.reply["ca_data"] = ca

    def discard_pair(self, candidate):
        path = candidate.data
        match = re.fullmatch(r"pair-([a-f0-9]{32})", path.name)
        previous = self.state.get("previous") or {}
        require(candidate.root == path.parent == self.root and match and isinstance(previous, dict)
                and candidate.project == "mywork-test-" + match[1]
                and path.name not in (self.data.name, previous.get("slot"))
                and stat.S_ISDIR(path.lstat().st_mode), "conflict")
        candidate.compose("down", error="backup")
        shutil.rmtree(path)

    def restore_pair(self, backup, operation_id, config, image):
        require(valid_id(operation_id), "request")
        size = int(run("du", "-sb", self.data, error="backup").split()[0])
        require(space(self.root) > size + 256 * 1024**2, "disk")
        candidate = Operation(self.root, self.inbox)
        candidate.state.pop("files_sha256", None)
        candidate.state.update(slot="pair-" + operation_id, project="mywork-test-" + operation_id,
                               config=config, image=image)
        name = "mywork-check-" + operation_id
        candidate.check_project(candidate.project, name, candidate.containers(), True)
        require(not os.path.lexists(candidate.data) and not candidate.release.is_symlink(), "conflict")
        candidate.data.mkdir(mode=0o700)
        try:
            for folder in ("postgres", "files", "guard"):
                (candidate.data / folder).mkdir(mode=0o700)
            os.chown(candidate.data / "files", 10001, -1)
            candidate.database(persist=False)
            candidate.compose("run", "--rm", "-T", "--no-deps", "-v", f"{backup}:/backup:ro",
                              "server", "pg-restore", "/backup", timeout=7200, error="backup")
            # Новый выпуск применяет миграции только к копии. До проверки доступ
            # снаружи отсутствует, порт основного сервера остаётся свободным.
            output = candidate.compose("run", "--name", name, "-d", "-T", "--no-deps",
                                       "-p", "127.0.0.1::8080", "server", error="verify")
            ident = output.strip().decode()
            candidate.check_container(ident, "server", True, temporary=True)
            try:
                binding = run("docker", "port", ident, "8080/tcp", error="verify").strip()
                require(re.fullmatch(rb"127\.0\.0\.1:[0-9]+", binding), "verify")
                candidate.api(int(binding.split(b":")[1]))
            finally:
                run("docker", "stop", "-t", "60", ident, error="verify")
                run("docker", "rm", ident, error="verify")
        except Exception:
            try:
                self.discard_pair(candidate)
            except (Failure, OSError):
                record("Не удалось удалить временную базу после сбоя восстановления", True)
            raise
        return candidate

    def upgrade(self, request):
        operation_id = request.get("operation_id")
        require(valid_id(operation_id), "request")
        if self.state.get("upgrade_id") == operation_id:
            require(self.config["version"] == request.get("version"), "identity")
            self.activate()
            return
        require(request.get("previous_version") == self.config["version"], "identity")
        config = configuration({**self.config, **{k: request.get(k) for k in ("version", "sha256", "postgres")}})
        old, new = self.config["version"], config["version"]
        current = tuple(map(int, old.partition("-")[0].split(".")))
        target = tuple(map(int, new.partition("-")[0].split(".")))
        require(target > current or target == current and "-" in old and "-" not in new, "package")
        with self.checked_image(config) as archive:
            image = self.load_image(archive, config)
        bundle = self.root / "releases" / new
        require(not bundle.is_symlink(), "conflict")
        bundle.mkdir(mode=0o700, exist_ok=True)
        for name in SCRIPTS:
            data = read(self.inbox / name, "package", 1024**2)
            if os.path.lexists(bundle / name):
                require(read(bundle / name, "package", 1024**2) == data, "conflict")
            else:
                write(bundle / name, data, 0o555 if name == "create-db.sh" else 0o600)

        def promote(copy):
            candidate = self.restore_pair(copy, operation_id, config, image)
            previous = dict(version=old, project=self.project, slot=self.data.name)
            source = Operation(self.root, self.inbox)
            # До переключения при любой ошибке перезапускается прежняя пара.
            # После переключения её уже нельзя запускать вместо новой вслепую.
            self.save(format=2, slot=candidate.data.name, project=candidate.project, config=config, image=image,
                      gateway=candidate.state["gateway"], previous=previous, step="verify",
                      files_sha256={name: hashlib.sha256(read(bundle / name, "package", 1024**2)).hexdigest()
                                    for name in SCRIPTS},
                      upgrade_id=operation_id, last_verified_backup=copy.name)
            self.activate()
            # Прежняя пара остаётся на диске для отдельного восстановления.
            with contextlib.suppress(Failure):
                source.compose("stop", "db")


        self.backup(promote)
        self.cleanup()

    def nginx_override(self):
        config = self.root / "proxy.conf"
        return (
            f"[Unit]\nConditionPathExists={config}\n"
            "[Service]\nExecStartPre=\nExecStart=\nExecReload=\n"
            f"ExecStartPre=/usr/sbin/nginx -t -q -c {config}\n"
            f"ExecStart=/usr/sbin/nginx -c {config}\n"
            f"ExecReload=/usr/sbin/nginx -c {config} -s reload\n"
        ).encode()

    def verify_https(self, ip, ca, bind="127.0.0.1", port=None):
        port = port or self.state["tls_port"]
        label = f"HTTPS через {bind}:{port} · {ip} · /api/v1/server-info"
        started = time.monotonic()
        stage = "загрузка сертификата"
        try:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            context.load_verify_locations(cafile=ca)
            stage = "TCP"
            with socket.create_connection((bind, port), 5) as conn:
                stage = "TLS"
                with context.wrap_socket(conn, server_hostname=ip) as tls:
                    # nginx может ещё выдавать предыдущий сертификат после reload.
                    chain = read(Path(ca).with_name("chain.crt"), "certificate").decode()
                    leaf, end, _ = chain.partition("-----END CERTIFICATE-----")
                    if tls.getpeercert(binary_form=True) != ssl.PEM_cert_to_DER_cert(leaf + end):
                        record(f"{label} · сертификат службы не совпадает с проверенным", True, started)
                        raise Failure("proxy", issue("https_local", "leaf", label))
                    stage = "ответ HTTP"
                    tls.sendall((f"GET /api/v1/server-info HTTP/1.1\r\nHost: {ip}:{port}\r\n"
                                 "Connection: close\r\n\r\n").encode())
                    response = http.client.HTTPResponse(tls)
                    response.begin()
                    record(f"{label} · HTTP {response.status}", response.status != 200, started)
                    if response.status != 200:
                        raise Failure("proxy", issue("https_local", "http", label, 200, response.status))
                    stage = "проверка мастерской"
                    try:
                        actual = parse(response.read(65536), "proxy").get("vps_id")
                    except Failure:
                        record(f"{label} · некорректный JSON", True, started)
                        raise
                    matches = actual == self.state["install_id"]
                    record(f"{label} · мастерская " + ("подтверждена" if matches else "не совпадает")
                           + f" · ожидалось {self.state['install_id']} · получено {actual}",
                           not matches, started)
                    if not matches:
                        raise Failure("proxy", issue("https_local", "identity", label))
        except (OSError, ValueError, http.client.HTTPException) as exc:
            record(f"{label} · {stage} · {type(exc).__name__} · {exc}", True, started)
            if isinstance(exc, ssl.SSLCertVerificationError) and getattr(exc, "verify_code", None) == 10:
                raise Failure("certificate", issue("certificate", "expired", label)) from None
            code = {"TCP": "tcp", "TLS": "tls", "ответ HTTP": "http"}.get(stage, "certificate")
            raise Failure("proxy", issue("https_local", code, label, None, type(exc).__name__)) from None

    @staticmethod
    def unit_status(unit):
        raw = run("systemctl", "show", "--property=LoadState,FragmentPath,DropInPaths,ActiveState,UnitFileState,MainPID,NeedDaemonReload",
                  unit, error="conflict")
        return dict(line.split("=", 1) for line in raw.decode().splitlines() if "=" in line)

    def archive_units(self):
        # Нельзя останавливать посторонний nginx даже при совпадении имени службы.
        units = ["mywork-vps-backup.timer"]
        for unit, contents in self.backup_units().items():
            info = self.unit_status(unit)
            path = UNITS / unit
            require(info.get("FragmentPath") == str(path) and not info.get("DropInPaths")
                    and read(path, "conflict") == contents, "conflict")
        if self.state["public"]:
            if self.state.get("proxy") == "container":
                self.https.check_boot()
                self.https.inspect_proxy(self.state["container"])
                units.append(self.https.boot)
            else:
                paused = self.state.get("https_paused") is True
                retry = paused and self.state["state"] == "active"
                self.https.check_legacy(self.state, None if retry else not paused)
                units.append("nginx.service")
        return units

    def inspect_container(self, role):
        ident = self.compose("ps", "-a", "-q", role, error="verify").strip().decode()
        require(re.fullmatch(r"[a-f0-9]{64}", ident), "conflict")
        return ident, self.check_container(ident, role, False)

    def check_container(self, ident, role, one_off, temporary=False):
        require(re.fullmatch(r"[a-f0-9]{64}", ident), "conflict")
        raw = run("docker", "container", "inspect", "--format", CONTAINER_DETAILS, ident, error="verify")
        details = parse(raw, "conflict")
        labels = details["Config"]["Labels"]
        source, target = (("postgres", "/var/lib/postgresql/data") if role == "db"
                          else ("files", "/var/lib/mywork"))
        require(labels.get("com.docker.compose.project") == self.project
                and labels.get("com.docker.compose.service") == role
                and labels.get("com.docker.compose.project.config_files") == str(self.release / "compose.yaml")
                and any(m["Type"] == "bind" and m["Source"] == str(self.data / source)
                        and m["Destination"] == target for m in details["Mounts"]), "conflict")
        allowed = {target: self.data / source, "/run/secrets/app_password": self.root / "secrets/app_password"}
        if role == "db":
            allowed.update({"/run/mywork-guard": self.guard, "/run/secrets/db_password": self.root / "secrets/db_password",
                            "/docker-entrypoint-initdb.d/10-mywork.sh": self.release / "create-db.sh"})
        elif one_off and self.config["mode"] == "transfer" and not temporary:
            allowed["/source"] = self.root / "transfer"
        for mount in details["Mounts"]:
            require(mount["Type"] == "bind" and mount["Destination"] in allowed
                    and mount["Source"] == str(allowed[mount["Destination"]]), "conflict")
        if "approval" in self.state:
            require(labels.get("io.mywork.installation") == self.state["install_id"]
                    and labels.get("com.docker.compose.oneoff", "").lower() == str(one_off).lower()
                    and details["Config"]["Image"] == (self.state["image"] if role == "server"
                                                       else self.config["postgres"]), "conflict")
            ports = details["HostConfig"].get("PortBindings") or {}
            expected = {} if role == "db" or one_off else {
                "8080/tcp": [dict(HostIp="127.0.0.1", HostPort=str(self.state["api_port"]))]}
            if temporary:
                require(list(ports) == ["8080/tcp"] and len(ports["8080/tcp"]) == 1
                        and ports["8080/tcp"][0]["HostIp"] == "127.0.0.1", "conflict")
            else:
                require(ports == expected, "conflict")
        return details

    def owned_container(self, role, stopped=False):
        ident, details = self.inspect_container(role)
        if stopped:
            require(details["State"]["Running"] is False
                    and details["HostConfig"]["RestartPolicy"]["Name"] == "no", "uncertain")
        return ident

    def start_server(self, *, resume_https):
        # При открытии туннеля не трогаем работающую службу и не создаём
        # контейнеры взамен пропавших. Запуск БД и активация здесь запрещены.
        require(self.state["state"] == "active" and self.state["step"] in ("ready", "private_ready")
                and self.state.get("initialized") is True, "identity")
        self.check_database()
        ident, details = self.inspect_container("server")
        if details["State"]["Running"] is not True:
            host = details["HostConfig"]
            require(details["State"]["Running"] is False and details["State"]["Status"] == "exited"
                    and host["RestartPolicy"]["Name"] == "unless-stopped", "uncertain")
            # У 0.2.2 ещё нет approval. Проверяем также исходный образ, сеть
            # и точную привязку порта, прежде чем запускать существующий контейнер.
            port = self.state["api_port"]
            require(("approval" in self.state or details["Config"]["Image"] == self.state["image"])
                    and host.get("NetworkMode") == self.project + "_default" and not host.get("PublishAllPorts")
                    and host.get("PortBindings") == {"8080/tcp": [dict(HostIp="127.0.0.1", HostPort=str(port))]},
                    "conflict")
            # При отключённом docker-proxy публикация может быть не видна через bind.
            self.containers()
            if port in self.listeners or not port_free(port, required=True):
                self.fail("port", "occupied", "http", "port", port)
            run("docker", "start", ident, error="restart")
        self.api()
        if resume_https and self.state.get("https_paused"):
            self.https.resume()

    def export_local(self, operation):
        state = self.state["state"]
        if state == "exporting":
            require(self.state["operation_id"] == operation and self.state["step"] == "export_ready",
                    "uncertain")
            return
        require(state == "active" and not self.cancelled(operation).exists(), "identity")
        destination = self.inbox / "workshop"
        require(not os.path.lexists(destination), "conflict")
        self.check_database()
        self.api()
        needed = int(run("du", "-sb", self.data, error="transfer").split()[0])
        require(min(space(self.root), space(self.inbox)) > needed * 3 + 128 * 1024**2, "disk")
        self.archive_units()
        server = self.owned_container("server")
        database = self.owned_container("db")
        self.https.pause()
        self.save(state="exporting", operation_id=operation, step="exporting", report=None,
                  export_server=server, export_db=database,
                  source_operation_id=self.state["operation_id"], source_report=self.state["report"])
        # При аварийном перезапуске Docker прежняя пара не начнёт принимать записи.
        run("docker", "update", "--restart=no", server, error="transfer")
        run("docker", "stop", "-t", "90", server, error="transfer")
        self.stopped()
        with tempfile.TemporaryDirectory(dir=self.root) as out:
            os.chown(out, 10001, -1)
            raw = self.compose("run", "--rm", "-T", "--no-deps", "-v", f"{out}:/export", "server",
                               "export-sqlite", "/export/workshop", "--json", error="transfer", timeout=7200)
            report = transfer_report(raw)
            copy_transfer(Path(out) / "workshop", destination, self.inbox.stat().st_uid)
            info = destination.lstat()
            write(self.root / ("exported-" + operation), f"{info.st_dev}:{info.st_ino}".encode())
        self.save(step="export_ready", report=report)

    def stopped(self):
        require(self.owned_container("server", stopped=True) == self.state["export_server"], "identity")

    def cancelled(self, operation):
        return self.root / ("cancelled-" + operation)

    def finish_export(self, operation, confirm):
        state = self.state["state"]
        if state == "active" and not confirm:
            write(self.cancelled(operation), b"1")
            return
        require(self.state["operation_id"] == operation, "identity")
        if confirm and state == "archived":
            return
        require(state == "exporting", "identity")
        if confirm:
            require(self.state["step"] in ("export_ready", "archiving") and not self.cancelled(operation).exists(),
                    "uncertain")
            self.stopped()
            database = self.owned_container("db")
            require(database == self.state["export_db"], "identity")
            units = self.archive_units()
            # Подтверждение уже поступило от владельца. С этой отметки можно
            # только завершить остановку, в том числе после перезагрузки VPS.
            self.save(step="archiving")
            for unit in units:
                run("systemctl", "disable", "--now", unit, error="restart")
                info = self.unit_status(unit)
                require(info.get("ActiveState") == "inactive" and info.get("UnitFileState") == "disabled",
                        "uncertain")
            run("docker", "update", "--restart=no", database, error="restart")
            run("docker", "stop", "-t", "90", database, error="restart")
            require(self.owned_container("db", stopped=True) == database, "identity")
            self.stopped()
            warning = self.https.archive()
            self.save(state="archived", step="archived", archive_issue=warning)
        else:
            require(self.state["step"] != "archiving", "identity")
            require(self.owned_container("db") == self.state["export_db"], "identity")
            server = self.owned_container("server")
            require(self.state["step"] == "cancelling" or server == self.state["export_server"], "identity")
            # До возобновления службы делаем невозможным запоздалое подтверждение.
            write(self.cancelled(operation), b"1")
            self.save(step="cancelling")
            self.compose("up", "-d", "--no-build", "--no-deps", "--force-recreate", "server", error="restart")
            self.api()
            self.save(state="active", step="ready" if self.state["public"] else "private_ready",
                      operation_id=self.state["source_operation_id"], report=self.state["source_report"],
                      source_operation_id=None, source_report=None, export_server=None, export_db=None)
            self.https.resume()

    def cleanup_workshop(self, operation):
        require(valid_id(operation), "request")
        # При конфликте с чужим каталогом отмена всё равно записывает запрет
        # запоздалого запуска. Только квитанция о нашей копии разрешает удаление.
        marker = self.root / ("exported-" + operation)
        if not marker.exists():
            return
        require(self.state["state"] != "exporting" and
                (self.state["operation_id"] == operation or self.cancelled(operation).exists()), "identity")
        workshop = self.inbox / "workshop"
        info = workshop.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == self.inbox.stat().st_uid
                and read(marker) == f"{info.st_dev}:{info.st_ino}".encode(), "identity")
        shutil.rmtree(workshop)
        marker.unlink()

    def execute(self, action):
        self.reply.clear()
        self.pending = None
        self.listeners.clear()

        def snapshot(when):
            fields = ("state", "step", "public", "api_port", "tls_port", "proxy", "https_status", "rollback")
            record(f"{when} {action} · " + " · ".join(f"{k}={self.state[k]}" for k in fields if k in self.state))

        snapshot("До")
        try:
            self.execute_checked(action)
        except Failure as exc:
            if exc.cause and exc.cause["resource"] == "docker.service" and exc.cause["expected"] == "active":
                self.reply.get("inspection", {})["docker"] = exc.cause["code"]
            self.reply.setdefault("issue", exc.cause or issue(action, str(exc), self.state["state"]))
            raise
        finally:
            snapshot("После")

    def execute_checked(self, action):
        if action in ("inspect", "status"):
            if action == "inspect":
                with locked(self.root, readonly=True):
                    self.read_state()
                    self.preflight()
                    if self.state["state"] == "staging" and "approval" in self.state:
                        self.confirm_install(self.state.get("installed_docker", self.state["approval"]), True)
            return
        with locked(self.root):
            self.read_state()
            if action in ("rollback", "boot"):
                require(self.inbox == self.manager, "identity")
                self.require_docker()
                self.https.system_action(action)
                return
            if action == "scheduled":
                require(self.inbox == self.backup_script, "identity")
                if self.state["state"] in ("exporting", "archived"):
                    record("Плановая копия пропущена · состояние " + self.state["state"])
                    return
                request = {"install_id": self.state["install_id"]}
                action = "backup"
            else:
                require(re.fullmatch(r"\.mw-[a-fA-F0-9-]{16,64}", self.inbox.name)
                        and not self.inbox.is_symlink() and self.inbox.stat().st_mode & 0o077 == 0, "permission")
                request = parse(read(self.inbox / "request.json"), "request")
                require(valid_id(request.get("install_id")), "request")
            if self.state["state"] == "empty":
                if action == "cleanup":
                    self.cleanup()
                    return
                require(action in ("prepare", "install") and "previous_operation_id" not in request, "identity")
            else:
                require(request["install_id"] == self.state["install_id"], "identity")
                if action in ("install", "prepare", "activate", "reset") and self.config["mode"] == "transfer":
                    require(valid_id(self.state.get("operation_id")), "identity")
                    if self.state["state"] == "staging":
                        require(self.state["step"] in ("prepare", "database", "transfer", "verify",
                                                       "resetting", "cancelled"), "identity")
                    if self.state["step"] == "cancelled" and action == "prepare":
                        require(self.state["operation_id"] == request.get("previous_operation_id")
                                and self.state["operation_id"] != request.get("operation_id"), "identity")
                    else:
                        require(request.get("operation_id") == self.state["operation_id"], "identity")
                        require(action == "reset" or self.state["step"] not in ("cancelled", "resetting"), "identity")
            if self.state["state"] == "staging" and action in ("install", "prepare", "activate", "reset"):
                if "approval" in self.state:
                    if action != "activate":
                        require(request.get("approval") == self.state["approval"], "identity")
                    self.preflight()
                    self.confirm_install(self.state.get("installed_docker", self.state["approval"]), action == "activate")
            if action == "cleanup":
                self.cleanup()
                if os.path.lexists(self.inbox / "workshop"):
                    self.cleanup_workshop(request.get("operation_id"))
                return
            if action in HTTPS_ACTIONS:
                try:
                    require(self.state["state"] == "active", "identity")
                    if action != "diagnose":
                        self.require_docker()
                    self.https.execute(action, request)
                finally:
                    if action == "publish":
                        (self.inbox / "server.key").unlink(missing_ok=True)
                return
            if self.state.get("transition"):
                require(action in ("check", "export_ca", "start", "start_private"), "busy")
            if action in ("export_local", "cancel_export", "confirm_export"):
                operation = request.get("operation_id")
                require(valid_id(operation), "request")
                if action == "export_local":
                    self.export_local(operation)
                else:
                    self.finish_export(operation, action == "confirm_export")
                self.save(error=None)
                return
            require(self.state["state"] not in ("exporting", "archived"), "identity")
            try:
                if self.state["state"] == "active" and action not in ("export_ca", "export_backup"):
                    self.require_docker()
                if action in ("prepare", "install"):
                    self.install(request, only_prepare=action == "prepare")
                elif action == "reset":
                    self.reset()
                elif action == "activate":
                    self.activate()
                else:
                    require(self.state["state"] == "active", "uncertain")
                    if action == "backup":
                        self.backup()
                    elif action == "export_ca":
                        self.export_ca()
                    elif action == "export_backup":
                        self.export_backup()
                    elif action == "upgrade":
                        self.upgrade(request)
                    elif action == "verify_backup":
                        copy = self.last_copy()
                        pair = self.restore_pair(copy, request.get("operation_id"), self.config, self.state["image"])
                        self.discard_pair(pair)
                        self.save(last_verified_backup=copy.name)
                    elif action in ("start", "start_private"):
                        self.start_server(resume_https=action == "start")
                    elif action == "restart":
                        if self.state["step"] == "verify":
                            self.activate()
                        else:
                            self.check_database()
                            self.https.pause()
                            self.compose("restart", "server", error="restart")
                            self.api()
                            self.https.resume()
                    elif action == "check":
                        self.check_database()
                        self.api()
                    else:
                        raise Failure("request")
                self.save(error=None)
            except DockerUnavailable:
                raise
            except Failure as exc:
                if self.state["state"] != "empty" and self.root.is_dir() and str(exc) != "identity":
                    self.save(error=str(exc))
                raise
            finally:
                if action == "install":
                    (self.inbox / "admin.password").unlink(missing_ok=True)


def response(operation, error=None, cause=None):
    if operation:
        reply = operation.status(error)
    else:
        reply = dict(ok=False, error=error or "internal", state="unknown", step="inspect",
                     install_id="", operation_id=None, busy=False, public=False, port_free=False,
                     api_port=8080, tls_port=8443, free_bytes=0, report=None)
    if error:
        reply.setdefault("issue", cause or issue(reply["step"], error, reply["state"]))
    return reply


def worker(command, script):
    operation = None
    started = time.monotonic()
    try:
        operation = Operation(ROOT, script.parent)
        operation.execute(command)
        reply = response(operation)
        # При успешном чтении состояния поле error может относиться к
        # прежней команде. Сохраняем сам ответ и его код для старых клиентов.
        if command in ("inspect", "status") and not reply["ok"] and not reply["busy"]:
            reply["saved_error"] = True
    except Failure as exc:
        record(traceback.format_exc(), True)
        reply = response(operation, str(exc), exc.cause)
    except OSError as exc:
        record(traceback.format_exc(), True)
        reply = response(operation, "disk" if exc.errno == errno.ENOSPC else "internal")
    except Exception:
        record(traceback.format_exc(), True)
        reply = response(operation, "internal")
    # Ответ остаётся доступным и при потере канала после завершения службы.
    record("Результат · " + json.dumps(reply, ensure_ascii=False),
           not reply["ok"] and not reply.get("saved_error", False), started)
    return reply


def main():
    steps.clear()
    requested = None
    os.umask(0o077)
    try:
        require(os.geteuid() == 0, "permission")
        require(len(sys.argv) in (2, 3, 4), "request")
        command = sys.argv[1]
        script = Path(__file__).absolute()
        if command in ACTIONS:
            require(len(sys.argv) <= 3, "request")
            trace = sys.argv[2] if len(sys.argv) == 3 else sys._xoptions.get("mywork_journal", secrets.token_hex(16))
            require(valid_id(trace), "request")
            requested = trace
            # Закрытие SSH не прерывает запись внутри службы. Управляющий
            # ответ не содержит копию журнального файла.
            output = run("systemd-run", "--quiet", "--collect", "--wait", "--pipe",
                         "--property=UMask=0077", "--property=RuntimeMaxSec=4h",
                         "/usr/bin/python3", "-I", "-B", script, "_run", command, trace, timeout=14500)
            reply = parse(output, "internal")
            reply["journal_trace"] = trace
            reply.setdefault("steps", []).extend(steps)
            print(json.dumps(reply))
            return 0 if reply["ok"] else 1
        install = None
        if command == "_run":
            require(len(sys.argv) in (3, 4) and sys.argv[2] in ACTIONS, "request")
            command = sys.argv[2]
            trace = sys.argv[3] if len(sys.argv) == 4 else secrets.token_hex(16)
            require(valid_id(trace), "request")
        else:
            require(len(sys.argv) == 2 and command in ("inspect", "status", "scheduled", "rollback", "boot"), "request")
            trace = None
            if command not in ("inspect", "status"):
                trace = secrets.token_hex(16)
                with contextlib.suppress(Failure, OSError, AttributeError):
                    install = parse(read(ROOT / "status.json", "conflict"), "conflict").get("install_id")
        with journal(trace, command, install):
            reply = worker(command, script)
    except Failure as exc:
        reply = response(None, str(exc), exc.cause)
    except OSError as exc:
        record(str(exc), True)
        reply = response(None, "disk" if exc.errno == errno.ENOSPC else "internal")
    except Exception:
        record(traceback.format_exc(), True)
        reply = response(None, "internal")
    if requested:
        reply["journal_trace"] = requested
    reply["steps"] = steps
    print(json.dumps(reply))
    return 0 if sys.argv[1:2] == ["_run"] or reply["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
