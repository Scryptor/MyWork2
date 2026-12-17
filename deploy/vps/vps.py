"""Мастер MyWork для Ubuntu 24.04. Вход — проверенный каталог SFTP, выход — один JSON."""
import contextlib
from datetime import datetime
import errno
import fcntl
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
SCRIPTS = ("vps.py", "compose.yaml", "proxy.conf", "create-db.sh")
ACTIONS = ("prepare", "reset", "install", "activate", "publish", "backup", "check", "start", "restart",
           "upgrade", "verify_backup", "export_ca", "export_backup", "cleanup",
           "export_local", "cancel_export", "confirm_export")
FIELDS = ("orders", "clients", "attachments", "rows", "files", "bytes")
API_PORTS = (8080, *range(18080, 18090))
TLS_PORTS = (8443, *range(18443, 18453))
GIB = 1024**3
PATH = "/usr/sbin:/usr/bin:/sbin:/bin"


class Failure(Exception):
    """Фиксированный код для интерфейса. Технические сведения идут отдельно."""


def require(condition, error):
    if not condition:
        raise Failure(error)


# Один процесс обслуживает одну команду. История не записывается в состояние VPS.
steps = []


def record(message, failed=False, started=None):
    ms = int((time.monotonic() - started) * 1000) if started is not None else None
    if len(steps) >= 96:
        del steps[:2]
        steps.insert(0, dict(message="Часть этапов пропущена", failed=False, ms=None))
    if len(message) > 1024:
        message = message[:1000] + " … [вывод обрезан]"
    steps.append(dict(message=message, failed=failed, ms=ms))


def diagnostic(text, stdin=None):
    if stdin and stdin.strip():
        text = text.replace(stdin.strip().decode(errors="replace"), "[скрыто]")
    if "PRIVATE KEY" in text.upper():
        return "[ключ скрыт]"
    hidden = re.compile(r"password|passphrase|authorization|cookie|token|secret|bearer|"
                        r"парол|приглаш|mw1\.|ticket|api[_-]?key|\bpin\b|invitation|invite|код входа|"
                        r"://\S*@|[?&]\w+=|[a-z0-9+/=_-]{48,}", re.I)
    return " ".join("[скрыто]" if hidden.search(line) else line
                    for line in text.splitlines()) or "причина не передана"


def command_name(args):
    # Никогда не сериализуем окружение, ввод и логин владельца.
    if "--login" in args:
        args = args[:args.index("--login")]
    return " ".join(map(str, args))


def run(*args, error="internal", stdin=None, timeout=300, env=None, cwd="/"):
    started = time.monotonic()
    label = command_name(args)
    try:
        result = subprocess.run(
            args, stdin=subprocess.DEVNULL if stdin is None else None, input=stdin,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=cwd,
            env={"PATH": PATH, "HOME": "/root", "LC_ALL": "C.UTF-8",
                 "DEBIAN_FRONTEND": "noninteractive", **(env or {})},
            timeout=timeout, check=True,
        )
        record(f"{label} · код выхода 0", started=started)
        return result.stdout
    except (OSError, subprocess.SubprocessError) as exc:
        if isinstance(exc, subprocess.CalledProcessError):
            reason = f"код выхода {exc.returncode}"
        elif isinstance(exc, subprocess.TimeoutExpired):
            reason = f"тайм-аут {timeout} с"
        else:
            reason = diagnostic(str(exc), stdin)
        stderr = getattr(exc, "stderr", None) or b""
        detail = diagnostic(stderr.decode(errors="replace"), stdin)
        record(f"{label} · {reason} · stderr: {detail}", True, started)
        raise Failure(error) from None


def write(path, data, mode=0o600):
    """Сначала содержимое и права, затем атомарная замена и фиксация каталога."""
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
            record(f"Чтение файла · {diagnostic(str(exc))}", True)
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
            sock.bind(("0.0.0.0", port))
        return True
    except OSError as exc:
        record(f"bind 0.0.0.0:{port} · {diagnostic(str(exc))}", required)
        return False


def choose_port(ports):
    # Если весь диапазон занят, возвращаем основной номер для подсказки в мастере.
    return next((port for port in ports if port_free(port)), ports[0])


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
    """Копируем только снимок и вложения. Не следуем ссылкам даже при смене файла."""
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


class Operation:
    def __init__(self, root, inbox):
        self.root = root
        self.inbox = inbox
        self.state = {}
        self.reply = {}
        self.read_state()

    def read_state(self):
        require(not self.root.is_symlink(), "conflict")
        if not self.root.exists():
            self.state = dict(state="empty", step="inspect", install_id="", operation_id=None, public=False,
                              error=None, report=None, last_backup=None)
            return
        info = self.root.lstat()
        require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid()
                and info.st_mode & 0o077 == 0, "conflict")
        saved = parse(read(self.root / "status.json", "conflict"), "conflict")
        require(saved.get("state") in ("staging", "active", "exporting", "archived") and valid_id(saved.get("install_id"))
                and "config" in saved, "conflict")
        require(saved.get("api_port") in API_PORTS and saved.get("tls_port") in TLS_PORTS, "conflict")
        self.state = saved

    def save(self, **fields):
        updated = {**self.state, **fields}
        write(self.root / "status.json", json.dumps(updated).encode())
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
        result.update(self.reply)
        error = error or result.get("error")
        if result["state"] == "empty":
            result.update(api_port=choose_port(API_PORTS), tls_port=choose_port(TLS_PORTS))
        result.update(ok=not error, error=error, busy=busy, free_bytes=space(self.root.parent),
                      port_free=port_free(result["tls_port"]), version=self.state.get("config", {}).get("version"))
        return result

    @property
    def config(self):
        return self.state["config"]

    @property
    def release(self):
        return self.root / "releases" / self.config["version"]

    def preflight(self):
        release = platform.freedesktop_os_release()
        require(release.get("ID") == "ubuntu" and release.get("VERSION_ID") == "24.04"
                and platform.machine() == "x86_64" and Path("/run/systemd/system").is_dir(), "unsupported")
        require(os.geteuid() == 0, "permission")
        if self.state["state"] != "empty":
            return
        require(port_free(choose_port(API_PORTS), required=True), "port")
        for path in ("/var/lib/mywork", "/etc/mywork", "/opt/mywork",
                     "/etc/apt/sources.list.d/mywork-docker.sources", "/etc/apt/keyrings/mywork-docker.asc"):
            require(not os.path.lexists(path), "conflict")
        for unit in ("mywork.service", "mywork-vps-proxy.service", "mywork-vps-backup.service",
                     "mywork-vps-backup.timer"):
            require(not os.path.lexists(UNITS / unit), "conflict")
        require(space(self.root.parent) >= 3 * GIB, "disk")
        require(not run("dpkg", "--audit", error="unsupported").strip(), "busy")
        if shutil.which("docker", path=PATH):
            self.docker_version()
            for args in (("ps", "-aq"), ("volume", "ls", "-q")):
                require(not run("docker", *args, error="docker").strip(), "conflict")

    @staticmethod
    def docker_version():
        version = run("docker", "version", "--format", "{{.Server.Version}}", error="docker")
        require(re.match(rb"\d+\.", version) and int(version.split(b".")[0]) >= 28, "docker")
        run("docker", "compose", "version", error="docker")

    def docker(self):
        if not shutil.which("docker", path=PATH):
            key = Path("/etc/apt/keyrings/mywork-docker.asc")
            key.parent.mkdir(mode=0o755, exist_ok=True)
            run("apt-get", "update", error="docker", timeout=600)
            run("apt-get", "install", "-y", "--no-install-recommends", "ca-certificates", "curl",
                error="docker", timeout=600)
            data = run("curl", "--max-time", "60", "-fsS", "https://download.docker.com/linux/ubuntu/gpg",
                       error="docker")
            require(data.startswith(b"-----BEGIN PGP PUBLIC KEY BLOCK-----"), "docker")
            write(key, data, 0o644)
            write(Path("/etc/apt/sources.list.d/mywork-docker.sources"), (
                "Types: deb\nURIs: https://download.docker.com/linux/ubuntu\nSuites: noble\n"
                f"Components: stable\nArchitectures: amd64\nSigned-By: {key}\n"
            ).encode(), 0o644)
            run("apt-get", "update", error="docker", timeout=600)
            run("apt-get", "install", "-y", "--no-remove", "--no-install-recommends", "docker-ce",
                "docker-ce-cli", "containerd.io", "docker-compose-plugin", error="docker", timeout=1200)
            run("systemctl", "enable", "--now", "docker.service", error="docker")
        self.docker_version()

    def load_image(self, image, config):
        self.docker()
        run("docker", "image", "load", "-i", image, error="package", timeout=1200)
        tag = "mywork-server:" + config["version"]
        identity = run("docker", "image", "inspect", "--format", "{{.Os}}/{{.Architecture}} {{.Id}}",
                       tag, error="package").strip().decode()
        require(re.fullmatch(r"linux/amd64 sha256:[0-9a-f]{64}", identity), "package")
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
        env = dict(MW_DATA=str(self.data), MW_ROOT=str(self.root), MW_GUARD=str(self.guard),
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
            require(space(image.parent) > size * 4 + GIB, "disk")
            fd = os.open(incoming, os.O_RDONLY | os.O_NOFOLLOW)
            with os.fdopen(fd, "rb") as src, image.open("xb") as out:
                require(os.fstat(fd).st_nlink == 1, "package")
                shutil.copyfileobj(src, out, length=1024**2)
            with image.open("rb") as src:
                require(hashlib.file_digest(src, "sha256").hexdigest() == config["sha256"], "package")
            yield image

    def prepare(self, config, install_id, operation_id):
        with self.checked_image(config) as image:
            if self.state["state"] == "empty":
                self.preflight()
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
                api_port = choose_port(API_PORTS)
                require(port_free(api_port, required=True), "port")
                self.state.update(api_port=api_port, tls_port=choose_port(TLS_PORTS),
                                  state="staging", install_id=install_id, operation_id=operation_id,
                                  config=config, step="prepare")
                write(staged / "status.json", json.dumps(self.state).encode())
                require(not os.path.lexists(self.root), "conflict")
                staged.rename(self.root)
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

    def previous_result(self):
        # Контейнер одноразовой команды не удаляем до фиксации её результата.
        raw = run("docker", "container", "inspect", "--format", "{{json .State}}", self.job(),
                  error="uncertain")
        result = parse(raw, "uncertain")
        require(result.get("Status") == "exited" and result.get("ExitCode") == 0, "uncertain")
        return run("docker", "logs", "--tail", "20", self.job(), error="uncertain")

    def job(self):
        return "mywork-setup-" + (self.state["operation_id"] or self.state["install_id"])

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
            self.save(attempted=True, step=step)
            output = self.compose(*args, stdin=stdin, error=step, timeout=7200)
        report = None
        if transfer:
            report = transfer_report(output)
        self.save(initialized=True, report=report, step="verify")
        password.unlink(missing_ok=True)
        with contextlib.suppress(Failure):
            run("docker", "rm", self.job(), error="docker")

    def reset(self):
        # Сначала запрещаем даже опоздавшую активацию. Никакой очистки данных:
        # при обрыве повторяем только недостающие перемещения в закрытый архив.
        require(self.state["state"] == "staging" and self.config["mode"] == "transfer", "identity")
        if self.state["step"] == "cancelled":
            return
        require(not (self.root / "data/files/mywork-health.json").exists(), "identity")
        if self.state.get("image"):
            labels = ("--filter", "label=com.docker.compose.project=mywork-vps",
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
            self.prepare(config, request["install_id"], operation_id)
        if not self.state.get("initialized"):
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
        # Даже если ответ потерян, после этой записи нельзя начинать новую мастерскую.
        self.save(state="active", step="verify")
        self.compose("up", "-d", "--no-build", "--no-deps", "server", error="restart")
        self.api()
        self.schedule()
        self.save(step="ready" if self.state["public"] else "private_ready")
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
                record(f"{label} · /api/v1/server-info · HTTP {response.status}", response.status != 200, started)
                if response.status == 200:
                    info = parse(response.read(65536), "verify")
                    require(info.get("app") == "mw" and info.get("version") == self.config["version"]
                            and info.get("vps_id") == self.state["install_id"]
                            and info.get("auth_required") is True and info.get("has_users") is True, "verify")
                    connection.request("GET", "/api/v1/about")
                    status = connection.getresponse().status
                    record(f"{label} · /api/v1/about · HTTP {status}, ожидался 401", status != 401, started)
                    require(status == 401, "verify")
                    return
            except (OSError, http.client.HTTPException) as exc:
                record(f"{label} · {diagnostic(str(exc))}", True, started)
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
            f"ExecStart=/usr/bin/python3 -I -B {self.release}/vps.py scheduled\n"
        ).encode()
        timer = (
            "[Unit]\nDescription=Ежедневная копия MyWork\n[Timer]\n"
            f"OnCalendar=*-*-* 03:00:00 {self.config['timezone']}\nPersistent=true\n"
            "[Install]\nWantedBy=timers.target\n"
        ).encode()
        return {"mywork-vps-backup.service": service, "mywork-vps-backup.timer": timer}

    def schedule(self):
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
                self.compose("start", "server", error="restart")
                self.api()

    def last_copy(self):
        info = self.state.get("last_backup")
        require(info and info["name"].startswith("pg-") and valid_backup_id(info["name"][3:]), "backup")
        path = self.root / "backups" / info["name"]
        require(path.is_dir() and not path.is_symlink()
                and {p.name for p in path.iterdir()} == {"mywork-postgres.json", "mywork.dump", "attachments"},
                "backup")
        return path

    def export_backup(self):
        copy = self.last_copy()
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

    def restore_pair(self, backup, operation_id, config, image):
        require(valid_id(operation_id), "request")
        size = int(run("du", "-sb", self.data, error="backup").split()[0])
        require(space(self.root) > size + 256 * 1024**2, "disk")
        candidate = Operation(self.root, self.inbox)
        candidate.state.update(slot="pair-" + operation_id, project="mywork-test-" + operation_id,
                               config=config, image=image)
        require(not os.path.lexists(candidate.data), "conflict")
        candidate.data.mkdir(mode=0o700)
        for folder in ("postgres", "files", "guard"):
            (candidate.data / folder).mkdir(mode=0o700)
        os.chown(candidate.data / "files", 10001, -1)
        name = "mywork-check-" + operation_id
        try:
            candidate.database(persist=False)
            candidate.compose("run", "--rm", "-T", "--no-deps", "-v", f"{backup}:/backup:ro",
                              "server", "pg-restore", "/backup", timeout=7200, error="backup")
            # Новый выпуск применяет миграции только к копии. До проверки доступ
            # снаружи отсутствует, порт основного сервера остаётся свободным.
            candidate.compose("run", "--name", name, "-d", "-T", "--no-deps",
                              "-p", "127.0.0.1::8080", "server", error="verify")
            try:
                binding = run("docker", "port", name, "8080/tcp", error="verify").strip()
                require(re.fullmatch(rb"127\.0\.0\.1:[0-9]+", binding), "verify")
                candidate.api(int(binding.split(b":")[1]))
            finally:
                run("docker", "stop", "-t", "60", name, error="verify")
                run("docker", "rm", name, error="verify")
        except Exception:
            with contextlib.suppress(Failure):
                candidate.compose("stop", "db", error="backup")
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
        bundle.mkdir(mode=0o700, exist_ok=True)
        for name in SCRIPTS:
            data = read(self.inbox / name, "package", 1024**2)
            if (bundle / name).exists():
                require(read(bundle / name, "package", 1024**2) == data, "conflict")
            else:
                write(bundle / name, data, 0o555 if name == "create-db.sh" else 0o600)

        def promote(copy):
            candidate = self.restore_pair(copy, operation_id, config, image)
            previous = dict(version=old, project=self.project, slot=self.data.name)
            source = Operation(self.root, self.inbox)
            # До переключения при любой ошибке перезапускается прежняя пара.
            # После переключения её уже нельзя запускать вместо новой вслепую.
            self.save(slot=candidate.data.name, project=candidate.project, config=config, image=image,
                      gateway=candidate.state["gateway"], previous=previous, step="verify",
                      upgrade_id=operation_id, last_verified_backup=copy.name)
            self.activate()
            # Прежняя пара остаётся на диске для отдельного восстановления.
            with contextlib.suppress(Failure):
                source.compose("stop", "db")
            if self.state["public"]:
                self.verify_https(self.state["ip"], self.root / self.state["tls"] / "ca.crt")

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

    def nginx(self):
        # Устанавливаем пакет Ubuntu с заранее заданной конфигурацией. До успешного
        # nginx -t запуск через postinst и при перезагрузке запрещён условием службы.
        folder = UNITS / "nginx.service.d"
        override = folder / "mywork.conf"
        contents = self.nginx_override()
        if not override.exists():
            for path in (folder, UNITS / "nginx.service", "/etc/nginx", "/usr/sbin/nginx"):
                require(not os.path.lexists(path), "conflict")
            folder.mkdir(mode=0o755)
            write(override, contents, 0o644)
        require(read(override, "conflict") == contents, "conflict")
        run("systemctl", "daemon-reload", error="proxy")
        if not Path("/usr/sbin/nginx").exists():
            run("apt-get", "update", error="proxy", timeout=600)
            run("apt-get", "install", "-y", "--no-remove", "--no-install-recommends", "nginx",
                error="proxy", timeout=600)

    def verify_https(self, ip, ca):
        label = f"HTTPS через 127.0.0.1:{self.state['tls_port']} · {ip} · /api/v1/server-info"
        started = time.monotonic()
        stage = "загрузка сертификата"
        try:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            context.load_verify_locations(cafile=ca)
            stage = "TCP"
            with socket.create_connection(("127.0.0.1", self.state["tls_port"]), 5) as conn:
                stage = "TLS"
                with context.wrap_socket(conn, server_hostname=ip) as tls:
                    stage = "ответ HTTP"
                    tls.sendall((f"GET /api/v1/server-info HTTP/1.1\r\nHost: {ip}:{self.state['tls_port']}\r\n"
                                 "Connection: close\r\n\r\n").encode())
                    response = http.client.HTTPResponse(tls)
                    response.begin()
                    record(f"{label} · HTTP {response.status}", response.status != 200, started)
                    require(response.status == 200, "proxy")
                    stage = "проверка мастерской"
                    try:
                        actual = parse(response.read(65536), "proxy").get("vps_id")
                    except Failure:
                        record(f"{label} · некорректный JSON", True, started)
                        raise
                    matches = actual == self.state["install_id"]
                    record(f"{label} · мастерская " + ("подтверждена" if matches else "не совпадает"),
                           not matches, started)
                    require(matches, "proxy")
        except (OSError, ValueError, http.client.HTTPException) as exc:
            record(f"{label} · {stage} · {type(exc).__name__} · {diagnostic(str(exc))}", True, started)
            raise Failure("proxy") from None

    def publish(self, request):
        try:
            ip = str(ipaddress.IPv4Address(request.get("ip", "")))
        except ValueError:
            raise Failure("request") from None
        require(self.state["public"] or port_free(self.state["tls_port"], required=True), "port")
        self.api()
        ca = read(self.inbox / "ca.crt", "certificate").strip()
        leaf = read(self.inbox / "server.crt", "certificate").strip()
        for cert in (ca, leaf):
            require(re.fullmatch(rb"-----BEGIN CERTIFICATE-----[a-zA-Z0-9+/=\r\n]+-----END CERTIFICATE-----",
                                 cert), "certificate")
        fingerprint = hashlib.sha256(ssl.PEM_cert_to_DER_cert(ca.decode())).hexdigest()
        require(self.state.get("ca", fingerprint) == fingerprint, "certificate")
        tls = self.root / ("tls-" + secrets.token_hex(12))
        tls.mkdir(mode=0o700)
        key = self.inbox / "server.key"
        write(tls / "server.key", read(key, "certificate"))
        key.unlink()
        write(tls / "ca.crt", ca + b"\n")
        write(tls / "chain.crt", leaf + b"\n" + ca + b"\n")
        run("openssl", "verify", "-purpose", "sslserver", "-verify_ip", ip, "-CAfile", tls / "ca.crt",
            "-no-CApath", "-no-CAstore", tls / "chain.crt", error="certificate")
        san = run("openssl", "x509", "-in", tls / "chain.crt", "-noout", "-ext", "subjectAltName",
                  error="certificate")
        if not san.strip() or san.splitlines()[-1].strip() != f"IP Address:{ip}".encode():
            record(f"Сертификат · ожидался единственный IP {ip} в subjectAltName", True)
            raise Failure("certificate")
        record(f"Сертификат · IP {ip} проверен · SHA-256 центра сертификации {fingerprint}")
        self.nginx()
        rendered = (self.release / "proxy.conf").read_text().replace("@IP@", ip).replace("@TLS@", str(tls))
        rendered = rendered.replace("@PORT@", str(self.state["tls_port"])).replace(
            "@API_PORT@", str(self.state["api_port"]))
        write(tls / "proxy.conf", rendered.encode())
        run("nginx", "-t", "-q", "-c", tls / "proxy.conf", error="certificate")
        current = self.root / "proxy.conf"
        old = current.read_bytes() if current.exists() else None
        try:
            write(current, rendered.encode())
            run("systemctl", "enable", "nginx.service", error="proxy")
            run("systemctl", "reload-or-restart", "nginx.service", error="proxy")
            # При reload прежние процессы ещё могут завершать соединения.
            for attempt in range(10):
                try:
                    record(f"HTTPS на VPS · попытка {attempt + 1}")
                    self.verify_https(ip, tls / "ca.crt")
                    break
                except Failure:
                    if attempt == 9:
                        raise
                    time.sleep(0.5)
            if not shutil.which("ufw", path=PATH):
                record("ufw не найден")
            elif b"Status: active" in run("ufw", "status", error="proxy"):
                run("ufw", "allow", "proto", "tcp", "from", "0.0.0.0/0", "to", "any", "port", str(self.state["tls_port"]),
                    "comment", "MyWork HTTPS", error="proxy")
            else:
                record("ufw не сообщил об активном режиме")
            self.save(public=True, ca=fingerprint, tls=tls.name, ip=ip, step="ready")
        except Exception:
            record("Начат откат конфигурации nginx")
            try:
                if old is not None:
                    write(current, old)
                    run("systemctl", "reload-or-restart", "nginx.service", error="proxy")
                else:
                    current.unlink(missing_ok=True)
                    run("systemctl", "stop", "nginx.service", error="proxy")
            except Exception:
                record("Ошибка отката конфигурации nginx", True)
                raise
            record("Откат конфигурации nginx завершён")
            raise
        self.cleanup()

    @staticmethod
    def unit_status(unit):
        raw = run("systemctl", "show", "--property=FragmentPath,DropInPaths,ActiveState,UnitFileState",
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
            info = self.unit_status("nginx.service")
            override = UNITS / "nginx.service.d/mywork.conf"
            require(info.get("FragmentPath") in ("/usr/lib/systemd/system/nginx.service",
                                                  "/lib/systemd/system/nginx.service")
                    and info.get("DropInPaths") == str(override)
                    and read(override, "conflict") == self.nginx_override(), "conflict")
            require(re.fullmatch(r"tls-[0-9a-f]{24}", self.state.get("tls", ""))
                    and read(self.root / "proxy.conf", "conflict")
                    == read(self.root / self.state["tls"] / "proxy.conf", "conflict"), "conflict")
            units.append("nginx.service")
        return units

    def inspect_container(self, role):
        ident = self.compose("ps", "-a", "-q", role, error="verify").strip().decode()
        require(re.fullmatch(r"[a-f0-9]{64}", ident), "conflict")
        raw = run("docker", "container", "inspect", "--format", "{{json .}}", ident, error="verify")
        details = parse(raw, "conflict")
        labels = details["Config"]["Labels"]
        source, target = (("postgres", "/var/lib/postgresql/data") if role == "db"
                          else ("files", "/var/lib/mywork"))
        require(labels.get("com.docker.compose.project") == self.project
                and labels.get("com.docker.compose.service") == role
                and labels.get("com.docker.compose.project.config_files") == str(self.release / "compose.yaml")
                and any(m["Type"] == "bind" and m["Source"] == str(self.data / source)
                        and m["Destination"] == target for m in details["Mounts"]), "conflict")
        return ident, details

    def owned_container(self, role, stopped=False):
        ident, details = self.inspect_container(role)
        if stopped:
            require(details["State"]["Running"] is False
                    and details["HostConfig"]["RestartPolicy"]["Name"] == "no", "uncertain")
        return ident

    def start_server(self):
        # При открытии туннеля не трогаем работающую службу и не создаём
        # контейнеры взамен пропавших. Запуск БД и активация здесь запрещены.
        require(self.state["step"] in ("ready", "private_ready"), "identity")
        self.check_database()
        ident, details = self.inspect_container("server")
        if not details["State"]["Running"]:
            require(details["State"]["Status"] == "exited"
                    and details["HostConfig"]["RestartPolicy"]["Name"] == "unless-stopped", "uncertain")
            run("docker", "start", ident, error="restart")
        self.api()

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
            self.save(state="archived", step="archived")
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
        if action in ("inspect", "status"):
            if action == "inspect":
                self.preflight()
            return
        with locked(self.root):
            self.read_state()
            if action == "scheduled":
                require(self.inbox == self.release, "identity")
                if self.state["state"] in ("exporting", "archived"):
                    return
                request = {"install_id": self.state["install_id"]}
                action = "backup"
            else:
                require(re.fullmatch(r"\.mw-[a-fA-F0-9-]{16,64}", self.inbox.name)
                        and not self.inbox.is_symlink() and self.inbox.stat().st_mode & 0o077 == 0, "permission")
                request = parse(read(self.inbox / "request.json"), "request")
                require(valid_id(request.get("install_id")), "request")
            if self.state["state"] == "empty":
                require(action in ("prepare", "install"), "identity")
            else:
                require(request["install_id"] == self.state["install_id"], "identity")
                if action in ("install", "prepare", "activate", "reset") and self.config["mode"] == "transfer":
                    if self.state["step"] == "cancelled" and action == "prepare":
                        require(self.state["operation_id"] != request.get("operation_id"), "identity")
                    else:
                        require(request.get("operation_id") == self.state["operation_id"], "identity")
                        require(action == "reset" or self.state["step"] not in ("cancelled", "resetting"), "identity")
            if action == "cleanup":
                self.cleanup()
                if os.path.lexists(self.inbox / "workshop"):
                    self.cleanup_workshop(request.get("operation_id"))
                return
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
                if action in ("prepare", "install"):
                    self.install(request, only_prepare=action == "prepare")
                elif action == "reset":
                    self.reset()
                elif action == "activate":
                    self.activate()
                else:
                    require(self.state["state"] == "active", "uncertain")
                    if action == "publish":
                        self.publish(request)
                    elif action == "backup":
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
                        pair.compose("down", error="backup")
                        self.save(last_verified_backup=copy.name)
                    elif action == "start":
                        self.start_server()
                    elif action == "restart":
                        if self.state["step"] == "verify":
                            self.activate()
                        else:
                            self.check_database()
                            self.compose("restart", "server", error="restart")
                            self.api()
                    elif action == "check":
                        self.check_database()
                        self.api()
                    else:
                        raise Failure("request")
                self.save(error=None)
            except Failure as exc:
                if self.state["state"] != "empty" and self.root.is_dir() and str(exc) != "identity":
                    self.save(error=str(exc))
                raise
            finally:
                if action == "install":
                    (self.inbox / "admin.password").unlink(missing_ok=True)
                if action == "publish":
                    (self.inbox / "server.key").unlink(missing_ok=True)


def main():
    steps.clear()
    os.umask(0o077)
    operation = None
    error = None
    try:
        require(os.geteuid() == 0, "permission")
        require(len(sys.argv) in (2, 3), "request")
        command = sys.argv[1]
        script = Path(__file__).absolute()
        if command in ACTIONS and len(sys.argv) == 2:
            # Временная служба продолжает работу при потере SSH. stdout нужен
            # только для последней строки, все результаты уже сохранены на диске.
            output = run("systemd-run", "--quiet", "--collect", "--wait", "--pipe",
                         "--property=UMask=0077", "--property=RuntimeMaxSec=4h",
                         "/usr/bin/python3", "-I", "-B", script, "_run", command, timeout=14500)
            reply = parse(output, "internal")
            reply.setdefault("steps", []).extend(steps)
            print(json.dumps(reply))
            return 0 if reply["ok"] else 1
        if command == "_run":
            require(len(sys.argv) == 3 and sys.argv[2] in ACTIONS, "request")
            command = sys.argv[2]
        else:
            require(command in ("inspect", "status", "scheduled"), "request")
        operation = Operation(ROOT, script.parent)
        operation.execute(command)
    except Failure as exc:
        error = str(exc)
    except OSError as exc:
        record(diagnostic(str(exc)), True)
        error = "disk" if exc.errno == errno.ENOSPC else "internal"
    except Exception as exc:
        record(f"{type(exc).__name__} · причина не передана", True)
        error = "internal"
    if operation:
        reply = operation.status(error)
    else:
        reply = dict(ok=False, error=error or "internal", state="unknown", step="inspect",
                     install_id="", operation_id=None, busy=False, public=False, port_free=False,
                     api_port=8080, tls_port=8443, free_bytes=0, report=None)
    reply["steps"] = steps
    print(json.dumps(reply))
    return 0 if sys.argv[1:2] == ["_run"] or reply["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
