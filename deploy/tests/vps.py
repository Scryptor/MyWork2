"""Проверки автомата установки без обращения к серверу и без прав root."""
import hashlib
import io
import importlib.util
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import tarfile
import unittest
from unittest.mock import Mock, patch

DEPLOY = Path(__file__).resolve().parents[1]
SCRIPT = DEPLOY / "vps" / "vps.py"
spec = importlib.util.spec_from_file_location("installer", SCRIPT)
vps = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vps)

IMAGE = b"synthetic-image"
PASSWORD = b"synthetic-admin-password"
REPORT = dict(orders=18, clients=16, attachments=2, files=5, rows=100, bytes=1200)
APPROVAL = dict(http_port=8080, https_port=8443, docker="compatible",
                engine_version="28.3.1", compose_version="2.38.1")
REQUEST = dict(
    approval=APPROVAL,
    install_id="0123456789abcdef0123456789abcdef", operation_id="1" * 32,
    mode="new", version="0.1.5", login="admin", timezone="Europe/Moscow",
    sha256=hashlib.sha256(IMAGE).hexdigest(),
    postgres="postgres:17-bookworm@sha256:" + "a" * 64,
)


real_run = vps.run
real_port_free = vps.port_free
ACTIVE_DOCKER = b"LoadState=loaded\nActiveState=active\nMainPID=382\n"
STOPPED_DOCKER = b"LoadState=loaded\nActiveState=inactive\nMainPID=0\n"


class Fixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        home = Path(temp.name)
        self.root = home / "mywork-vps"
        self.inbox = home / ".mw-0123456789abcdef"
        self.inbox.mkdir(mode=0o700)
        for name in vps.SCRIPTS:
            if name == "create-db.sh":
                continue
            shutil.copyfile(SCRIPT.parent / name, self.inbox / name)
        shutil.copyfile(DEPLOY / "create-db.sh", self.inbox / "create-db.sh")
        (self.inbox / "admin.password").write_bytes(PASSWORD)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        self.request()
        ports = patch.object(vps, "port_free", return_value=True)
        self.port_free = ports.start()
        self.addCleanup(ports.stop)
        for name in ("chown", "run"):
            target = vps.os if name == "chown" else vps
            p = patch.object(target, name, return_value=b"")
            setattr(self, name, p.start())
            self.addCleanup(p.stop)
        self.new_process()

    def request(self, **fields):
        (self.inbox / "request.json").write_text(json.dumps({**REQUEST, **fields}))

    def new_process(self):
        self.op = vps.Operation(self.root, self.inbox)
        for name in ("preflight", "require_docker", "load_image", "database", "check_database", "api", "schedule"):
            setattr(self.op, name, Mock())
        self.op.preflight.side_effect = lambda: self.op.reply.update(inspection={
            **APPROVAL, "http_port": vps.choose_port(vps.API_PORTS), "https_port": vps.choose_port(vps.TLS_PORTS)})
        self.op.load_image.return_value = "sha256:" + "b" * 64
        self.op.compose = Mock(return_value=b"")
        self.op.previous_result = Mock(return_value=None)

    def transfer(self):
        self.request(mode="transfer", login="")
        (self.inbox / "admin.password").unlink()
        src = self.inbox / "transfer"
        src.mkdir()
        (src / "mywork.db").write_bytes(b"synthetic SQLite")
        (src / "mywork-transfer.json").write_text("{}")
        (src / "attachments").mkdir()
        (src / "attachments" / "пример").write_bytes(b"synthetic attachment")
        self.op.compose.return_value = json.dumps(REPORT).encode()
        return src

    def calls(self):
        return [call.args for call in self.op.compose.call_args_list]


class Install(Fixture):
    def test_second_failure_carries_its_own_cause_without_replacing_the_first_issue(self):
        with self.assertRaises(vps.Failure) as first:
            self.op.fail("port", "occupied", "http", "port")
        with self.assertRaises(vps.Failure) as second:
            self.op.fail("ownership", "foreign", "https")
        self.assertEqual(self.op.reply["issue"], first.exception.cause)
        self.assertEqual(second.exception.cause["code"], "foreign")
        self.assertEqual(second.exception.cause["resource"], "https")

    def shared_server(self):
        # Реальный осмотр, все обращения к системе заменены ответами стенда.
        del self.op.preflight
        del self.op.require_docker
        self.docker_present = True
        self.docker_service = ACTIVE_DOCKER
        self.packages = b"installed openssl\n"
        self.engine = b"28.3.1"
        self.project = "mywork-" + REQUEST["install_id"]
        self.foreign = b""
        self.network = b""
        self.tags = b""
        self.unit = b""
        self.labels = b""
        self.ufw = b"Status: inactive"
        self.units = self.root.parent / "units"
        self.units.mkdir()
        original = Path.is_dir
        lexists = vps.os.path.lexists
        for obj, name, value in (
            (vps, "UNITS", self.units),
            (vps.os.path, "lexists", lambda path: isinstance(path, Path) and lexists(path)),
            (vps.platform, "freedesktop_os_release", lambda: dict(ID="ubuntu", VERSION_ID="24.04")),
            (vps.platform, "machine", lambda: "x86_64"),
            (vps.os, "geteuid", lambda: 0),
            (Path, "is_dir", lambda path: str(path) == "/run/systemd/system" or original(path)),
            (vps.shutil, "which", lambda name, path: name if name != "docker" or self.docker_present else None),
            (vps, "space", lambda path: 30 * vps.GIB),
        ):
            mock = patch.object(obj, name, value)
            mock.start()
            self.addCleanup(mock.stop)
        self.run.side_effect = self.host_command

    def host_command(self, *args, **kwargs):
        if args[:2] == ("docker", "version"):
            if isinstance(self.engine, Exception):
                raise self.engine
            return self.engine
        if args[:3] == ("docker", "compose", "version"):
            return b"2.38.1"
        if args[:2] == ("docker", "ps"):
            if "--filter" in args:
                return self.labels
            return (self.foreign + b'{"ID":"abc","Names":"site","State":"running","Ports":"0.0.0.0:443->443/tcp"}\n'
                    b'{"ID":"def","Names":"mail","State":"exited","Ports":""}\n')
        if args[:3] == ("docker", "network", "ls") and "--filter" not in args:
            return self.network + b"site_default\n"
        if args[:3] == ("docker", "volume", "ls") and "--filter" not in args:
            return b"site_files\n"
        if args[:3] == ("docker", "image", "ls"):
            return self.tags
        if args[:2] == ("systemctl", "show"):
            if self.docker_present and args[-1] == "docker.service":
                if isinstance(self.docker_service, Exception):
                    raise self.docker_service
                return self.docker_service
            if self.docker_present and args[-1] == "docker.socket":
                return b"LoadState=loaded\nActiveState=active\n"
            return self.unit or b"LoadState=not-found\nFragmentPath=\nDropInPaths=\n"
        if args[0] == "ip":
            return b'[{"ifname":"enp4s0","addr_info":[{"family":"inet","scope":"global","local":"192.168.10.15","prefixlen":23}]}]'
        if args[0] == "ss":
            return b'LISTEN 0 128 0.0.0.0:443 0.0.0.0:* users:(("caddy",pid=12,fd=5))\n'
        if args[0] == "ufw":
            return self.ufw
        if args[0] == "dpkg-query":
            if "docker-ce" in args:
                return b"docker-ce 28.3.1\n"
            return self.packages
        if args[:2] == ("docker", "info"):
            return b"/var/lib/docker"
        return b""

    def test_unrelated_setup_container_is_never_removed(self):
        self.shared_server()
        self.op.execute("install")
        self.assertFalse(any(c.args[:2] == ("docker", "rm") for c in self.run.call_args_list))

    def test_foreign_setup_container_cannot_supply_previous_result(self):
        self.op.execute("install")
        self.run.return_value = b'{"Status":"exited","ExitCode":0}'
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            vps.Operation.previous_result(self.op)
        self.assertFalse(any(c.args[:2] == ("docker", "logs") for c in self.run.call_args_list))

    def test_resuming_a_failed_setup_reads_the_entire_job_log(self):
        self.op.setup_id = Mock(return_value="known-container")
        self.run.side_effect = [b'{"Status":"exited","ExitCode":1}', b'first line\n' * 80]
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            vps.Operation.previous_result(self.op)
        self.run.assert_called_with("docker", "logs", "known-container", error="uncertain")

    def test_resume_keeps_selected_http_and_no_https_when_ports_free_up(self):
        self.shared_server()
        approval = dict(APPROVAL, http_port=18080, https_port=None)
        self.port_free.side_effect = lambda port, **kwargs: port == 18080
        self.request(mode="transfer", login="", approval=approval)
        self.op.execute("prepare")
        (self.inbox / "admin.password").touch()
        self.transfer()
        self.request(mode="transfer", login="", approval=approval)
        self.port_free.side_effect = None
        uid = self.root.stat().st_uid
        with patch.object(vps.os, "geteuid", side_effect=[uid, 0, uid, 0]):
            self.op.execute("install")
            self.op.execute("activate")
        self.assertEqual(self.op.status()["api_port"], 18080)
        self.assertEqual(self.op.status()["inspection"]["http_port"], 18080)
        self.assertIsNone(self.op.status()["inspection"]["https_port"])

    def test_inspection_reports_proven_denial_and_incomplete_service_list(self):
        self.shared_server()
        def process(args, **kwargs):
            if args[0] in ("docker", "ufw", "ss"):
                raise subprocess.CalledProcessError(1, args, stderr=b"arbitrary: permission denied")
            return subprocess.CompletedProcess(args, 0, stdout=self.host_command(*args))

        original = vps.os.stat
        for denied in (False, True):
            def check_socket(path, *args, **kwargs):
                if str(path) == "/var/run/docker.sock":
                    raise PermissionError if denied else FileNotFoundError
                return original(path, *args, **kwargs)

            caps = "CapEff:\t0000000000000000" if denied else "CapEff:\t0000000000001000"
            with patch.object(vps, "run", real_run), patch.object(vps.subprocess, "run", side_effect=process), \
                    patch.object(vps.os, "stat", side_effect=check_socket), patch.object(Path, "read_text", return_value=caps):
                with self.assertRaises(vps.Failure):
                    self.op.execute("inspect")
            facts = self.op.status()["inspection"]
            self.assertEqual(facts["docker"], "denied" if denied else "unknown")
            self.assertEqual(facts["ufw"], "denied" if denied else "unknown")
            self.assertEqual(facts["services_status"], "unknown")

    def observe_host(self):
        self.shared_server()
        self.docker_calls = []
        def process(args, **kwargs):
            if args[0] == "docker":
                self.assertEqual(args[1], "--host=unix:///var/run/docker.sock")
                self.docker_calls.append(args[2])
                self.assertEqual(self.docker_service, ACTIVE_DOCKER)
                args = ("docker", *args[2:])
            if args[0] in ("systemctl", "apt-get"):
                self.assertEqual(args[:2], ("systemctl", "show"))
            return subprocess.CompletedProcess(args, 0, stdout=self.host_command(*args))
        for obj, value in ((vps, real_run), (vps.subprocess, process)):
            mock = patch.object(obj, "run", value)
            mock.start()
            self.addCleanup(mock.stop)

    def test_inspection_does_not_activate_docker_socket(self):
        self.observe_host()
        for service, code, actual in (
                (STOPPED_DOCKER, "stopped", "inactive"),
                (b"LoadState=loaded\nActiveState=failed\n", "stopped", "failed"),
                (b"LoadState=loaded\nActiveState=deactivating\n", "stopped", "deactivating"),
                (b"LoadState=not-found\nActiveState=inactive\n", "unknown", "not-found"),
                (b"LoadState=loaded\nActiveState=unexpected\n", "unknown", "unknown"),
                (b"LoadState=loaded\n", "unknown", "unknown"),
                (subprocess.CalledProcessError(1, ["systemctl"], stderr=b"permission denied"), "unknown", "unknown"),
                (PermissionError(), "denied", "denied")):
            with self.subTest(service=service):
                self.docker_service = service
                with self.assertRaises(vps.Failure):
                    self.op.execute("inspect")
                result = self.op.status()
                self.assertEqual(result["inspection"]["docker"], code)
                cause = result["issue"]
                self.assertEqual((cause["stage"], cause["code"], cause["resource"], cause["expected"], cause["actual"]),
                                 ("docker", code, "docker.service", "active", actual))
                self.assertFalse(self.docker_calls)
                self.assertFalse(self.root.exists())

    def test_approval_does_not_allow_starting_existing_docker(self):
        self.observe_host()
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["inspection"]["docker"], "compatible")
        self.docker_calls.clear()
        self.docker_service = STOPPED_DOCKER
        for action in ("install", "prepare"):
            with self.subTest(action=action):
                self.op.root = self.root.parent / action
                if action == "prepare":
                    self.request(mode="transfer", login="")
                with self.assertRaises(vps.Failure):
                    self.op.execute(action)
                self.assertEqual(self.op.status()["issue"]["code"], "stopped")
                self.assertEqual(self.op.status()["inspection"]["docker"], "stopped")
                self.assertFalse(self.docker_calls)
                self.assertFalse(self.op.root.exists())

    def test_service_stops_between_docker_commands(self):
        self.observe_host()
        host = self.host_command
        def stop_after_version(*args):
            if args[:2] == ("docker", "version"):
                self.docker_service = STOPPED_DOCKER
            return host(*args)
        self.host_command = stop_after_version
        with self.assertRaises(vps.Failure):
            self.op.execute("inspect")
        self.assertEqual(self.op.status()["inspection"]["docker"], "stopped")
        self.assertEqual(self.docker_calls, ["version"])

    def test_stopped_docker_preserves_workshop_and_scheduled_backup(self):
        self.op.execute("install")
        (self.op.data / "postgres/PG_VERSION").write_bytes(b"17\n")
        self.request(ip="203.0.113.11")
        self.observe_host()
        self.docker_service = STOPPED_DOCKER
        status = self.root / "status.json"
        original = status.read_bytes()
        uid = self.root.stat().st_uid
        for action in ("diagnose", "publish", "check", "start", "start_private", "restart", "backup", "scheduled"):
            with self.subTest(action=action), patch.object(vps.os, "geteuid", side_effect=[uid, uid, 0]):
                op = vps.Operation(self.root, self.op.backup_script if action == "scheduled" else self.inbox)
                op.api = Mock()
                with self.assertRaises(vps.Failure):
                    op.execute(action)
                self.assertEqual(op.status()["issue"]["code"], "stopped")
                self.assertFalse(self.docker_calls)
                self.assertEqual(status.read_bytes(), original)

    def test_refused_reinstall_removes_input_password(self):
        self.op.execute("install")
        password = self.inbox / "admin.password"
        password.write_bytes(PASSWORD)
        status = self.root / "status.json"
        original = status.read_bytes()
        self.observe_host()
        self.docker_service = STOPPED_DOCKER
        with patch.object(vps.os, "geteuid", return_value=self.root.stat().st_uid):
            with self.assertRaises(vps.Failure):
                self.op.execute("install")
        self.assertEqual(self.op.status()["issue"]["code"], "stopped")
        self.assertFalse(password.exists())
        self.assertEqual(status.read_bytes(), original)

    def test_stopped_engine_allows_cancelling_a_delayed_export(self):
        self.op.execute("install")
        self.observe_host()
        self.docker_service = STOPPED_DOCKER
        with patch.object(vps.os, "geteuid", return_value=self.root.stat().st_uid):
            self.op.execute("cancel_export")
            self.docker_service = ACTIVE_DOCKER
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("export_local")
        self.assertFalse(self.docker_calls)

    def test_main_keeps_configuration_failure_path(self):
        self.op.execute("install")
        config = self.op.release / "compose.yaml"
        config.write_bytes(b"modified")
        for code in ("modified", "symlink"):
            if code == "symlink":
                config.unlink()
                config.symlink_to(self.inbox / "compose.yaml")
            output = io.StringIO()
            with patch.object(vps, "ROOT", self.root), patch.object(vps.sys, "argv", ["vps.py", "inspect"]), \
                    patch.object(vps.os, "umask"), patch.object(vps.sys, "stdout", output), \
                    patch.object(vps.os, "geteuid", side_effect=[0, self.root.stat().st_uid]):
                self.assertEqual(vps.main(), 1)
            issue = json.loads(output.getvalue())["issue"]
            self.assertEqual((issue["stage"], issue["code"], issue["resource"]),
                             ("ownership", code, str(config)))

    def interrupted_docker(self, interrupt):
        self.shared_server()
        self.docker_present = False
        approval = dict(APPROVAL, docker="missing", engine_version=None, compose_version=None)
        self.request(mode="transfer", login="", approval=approval)
        for name in ("DOCKER_KEY", "DOCKER_SOURCE"):
            mock = patch.object(vps, name, self.root.parent / name)
            mock.start()
            self.addCleanup(mock.stop)
        self.op.load_image.side_effect = lambda *args: (self.op.docker() or "sha256:" + "b" * 64)
        self.interrupt = interrupt
        self.service_active = interrupt != "inactive"
        def command(*args, **kwargs):
            if args[0] == "curl":
                return b"-----BEGIN PGP PUBLIC KEY BLOCK-----"
            if args[:2] == ("apt-get", "update") and vps.DOCKER_SOURCE.exists() and self.interrupt == "update":
                raise vps.Failure("docker")
            if args[:2] == ("apt-get", "install") and "docker-ce" in args:
                self.docker_present = True
                if self.interrupt == "packages":
                    raise vps.Failure("docker")
            if args[:2] == ("systemctl", "enable"):
                if self.interrupt in ("enable", "inactive"):
                    raise vps.Failure("docker")
                self.service_active = True
            if self.docker_present and args[:2] == ("systemctl", "show") and args[-1] == "docker.service":
                if self.interrupt == "unknown":
                    return b"LoadState=loaded\nFragmentPath=/usr/lib/systemd/system/docker.service\n"
                state = b"active" if self.service_active else b"inactive"
                return b"LoadState=loaded\nFragmentPath=/usr/lib/systemd/system/docker.service\nActiveState=" + state
            if args[:2] == ("docker", "version") and not self.service_active:
                raise vps.Failure("docker")
            return self.host_command(*args, **kwargs)
        self.run.side_effect = command
        if interrupt is None:
            return
        original = vps.write
        def interrupted_write(path, *args, **kwargs):
            if path == vps.DOCKER_SOURCE and self.interrupt == "key":
                raise vps.Failure("docker")
            return original(path, *args, **kwargs)
        with patch.object(vps, "write", side_effect=interrupted_write), self.assertRaisesRegex(vps.Failure, "docker"):
            self.op.execute("prepare")
        self.interrupt = None
        self.run.reset_mock()

    def test_retry_after_key_write_finishes_missing_source(self):
        self.interrupted_docker("key")
        key = vps.DOCKER_KEY.stat().st_ino
        self.assertFalse(vps.DOCKER_SOURCE.exists())
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("prepare")
        self.assertEqual(vps.DOCKER_KEY.stat().st_ino, key)
        self.assertTrue(vps.DOCKER_SOURCE.exists())
        self.assertFalse(any(c.args[0] == "curl" for c in self.run.call_args_list))

    def test_retry_can_enable_inactive_service_installed_by_us(self):
        self.interrupted_docker("inactive")
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("prepare")
        self.assertTrue(self.service_active)
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_installed_packages_survive_unknown_initial_service_state(self):
        self.interrupted_docker("unknown")
        self.assertEqual(self.op.status()["issue"]["code"], "unknown")
        self.assertTrue(self.op.state["docker_setup"].get("packages"))
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0] * 2):
            self.op.execute("inspect")
            self.assertEqual(self.op.status()["inspection"]["docker"], "compatible")
            self.op.execute("prepare")
        self.assertEqual(self.op.state["installed_docker"]["engine_version"], "28.3.1")
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_retry_after_unknown_status_rejects_replaced_packages(self):
        self.interrupted_docker("unknown")
        command = self.run.side_effect
        def replaced(*args, **kwargs):
            if args[0] == "dpkg-query" and "docker-ce" in args:
                return b"docker-ce 29.0.0\n"
            return command(*args, **kwargs)
        self.run.side_effect = replaced
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaises(vps.Failure):
                self.op.execute("prepare")
        self.assertEqual(self.op.status()["issue"]["resource"], "docker-ce")
        self.assertFalse(any(c.args[0] in ("apt-get", "docker") or c.args[:2] == ("systemctl", "enable")
                             for c in self.run.call_args_list))

    def test_unconfirmed_package_install_does_not_authorize_enable(self):
        self.interrupted_docker("packages")
        self.assertFalse(self.op.state["docker_setup"].get("packages"))
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("prepare")
        self.assertFalse(any(c.args[0] == "apt-get" or c.args[:2] == ("systemctl", "enable")
                             for c in self.run.call_args_list))

    def test_retry_does_not_enable_service_with_unknown_state(self):
        self.interrupted_docker("inactive")
        command = self.run.side_effect
        def partial_status(*args, **kwargs):
            if args[:2] == ("systemctl", "show") and args[-1] == "docker.service":
                return b"LoadState=loaded\nFragmentPath=/usr/lib/systemd/system/docker.service\n"
            return command(*args, **kwargs)
        self.run.side_effect = partial_status
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaises(vps.Failure):
                self.op.execute("prepare")
        self.assertEqual(self.op.status()["inspection"]["docker"], "unknown")
        self.assertFalse(self.service_active)
        self.assertFalse(any(c.args[0] == "docker" for c in self.run.call_args_list))

    def check_docker_storage_before_load(self, interrupt):
        self.interrupted_docker(interrupt)
        del self.op.load_image
        store = Path("/var/lib/docker")
        def space(path):
            return 123 if path == store else 30 * vps.GIB
        uid = [self.root.stat().st_uid, 0] if self.root.exists() else [0]
        with patch.object(vps, "space", side_effect=space), patch.object(vps.os, "geteuid", side_effect=uid):
            with self.assertRaisesRegex(vps.Failure, "disk"):
                self.op.execute("prepare")
        self.assertEqual(self.op.status()["issue"]["resource"], str(store))
        self.assertTrue(any(c.args[:2] == ("docker", "ps") for c in self.run.call_args_list))
        self.assertFalse(any(c.args[:3] == ("docker", "image", "load") for c in self.run.call_args_list))

    def test_new_engine_checks_separate_storage_before_load(self):
        self.check_docker_storage_before_load(None)

    def test_reenabled_engine_checks_separate_storage_before_load(self):
        self.check_docker_storage_before_load("inactive")

    def test_reenabled_engine_rejects_foreign_project_before_load(self):
        self.interrupted_docker("inactive")
        del self.op.load_image
        self.labels = b"foreign\n"
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.op.execute("prepare")
        self.assertFalse(any(c.args[:3] == ("docker", "image", "load") for c in self.run.call_args_list))

    def test_retry_after_repository_update_reuses_only_owned_files(self):
        self.interrupted_docker("update")
        key = vps.DOCKER_KEY.stat().st_ino
        source = vps.DOCKER_SOURCE.stat().st_ino
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("prepare")
        self.assertEqual((vps.DOCKER_KEY.stat().st_ino, vps.DOCKER_SOURCE.stat().st_ino), (key, source))
        self.assertTrue(self.docker_present)

    def test_retry_after_repository_update_rejects_changed_source(self):
        self.interrupted_docker("update")
        vps.DOCKER_SOURCE.write_text("foreign")
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.op.execute("prepare")
        self.assertEqual(vps.DOCKER_SOURCE.read_text(), "foreign")
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_retry_after_enable_does_not_repeat_package_install(self):
        self.interrupted_docker("enable")
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("prepare")
        self.assertEqual(self.op.state["installed_docker"]["engine_version"], "28.3.1")
        self.assertTrue(any(c.args[:2] == ("systemctl", "enable") for c in self.run.call_args_list))
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_partial_docker_install_resumes_with_original_approval(self):
        self.shared_server()
        self.docker_present = False
        approval = dict(APPROVAL, docker="missing", engine_version=None, compose_version=None)
        self.request(mode="transfer", login="", approval=approval)
        self.op.load_image.side_effect = vps.Failure("package")
        with self.assertRaisesRegex(vps.Failure, "package"):
            self.op.execute("prepare")
        key = self.root.parent / "key"
        source = self.root.parent / "sources"
        def command(*args, **kwargs):
            if args[0] == "curl":
                return b"-----BEGIN PGP PUBLIC KEY BLOCK-----"
            if args[:2] == ("apt-get", "install") and "docker-ce" in args:
                self.docker_present = True
            if self.docker_present and args[:2] == ("systemctl", "show") and args[-1] == "docker.service":
                return ACTIVE_DOCKER + b"FragmentPath=/usr/lib/systemd/system/docker.service\n"
            return self.host_command(*args, **kwargs)

        with patch.object(vps, "DOCKER_KEY", key), patch.object(vps, "DOCKER_SOURCE", source):
            self.run.side_effect = command
            self.op.docker()
            self.assertTrue(key.exists())
            self.assertTrue(source.exists())
        self.run.reset_mock()
        self.op.load_image.side_effect = None
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("prepare")
        self.assertEqual(self.op.state["approval"], approval)
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_old_installation_and_modified_new_config(self):
        self.op.execute("install")
        config = self.op.release / "compose.yaml"
        previous = config.read_bytes()
        config.write_bytes(b"foreign")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.new_process()
        config.write_bytes(previous)
        status = self.root / "status.json"
        old = json.loads(status.read_text())
        for field in ("project", "approval", "files_sha256"):
            del old[field]
        status.write_text(json.dumps(old))
        self.new_process()
        self.assertEqual(self.op.project, "mywork-vps")
        self.assertEqual(self.op.status()["state"], "active")

    def test_disk_issue_contains_actual_filesystem_and_numbers(self):
        self.shared_server()
        with patch.object(vps, "space", return_value=12345):
            with self.assertRaisesRegex(vps.Failure, "disk"):
                self.op.execute("inspect")
        issue = self.op.status()["issue"]
        self.assertEqual(issue["actual"], "12345")
        self.assertEqual(issue["expected"], str(3 * vps.GIB))
        self.assertEqual(issue["resource"], str(self.root.parent))

    def test_missing_docker_with_custom_system_service_is_not_installed(self):
        self.shared_server()
        self.docker_present = False
        def system(*args, **kwargs):
            if args[:2] == ("systemctl", "show") and args[-1] == "docker.service":
                return b"LoadState=loaded\nFragmentPath=/etc/systemd/system/docker.service\n"
            return self.host_command(*args, **kwargs)
        self.run.side_effect = system
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("inspect")
        self.assertEqual(self.op.status()["issue"]["resource"], "docker.service")

    def test_existing_docker_is_only_inspected_and_reused(self):
        self.shared_server()
        self.op.execute("inspect")
        self.assertFalse(self.root.exists())
        report = self.op.status()["inspection"]
        self.assertEqual(report["version"], 1)
        self.assertEqual({key: report[key] for key in APPROVAL}, APPROVAL)
        self.assertEqual((report["running"], report["stopped"]), (1, 1))
        self.assertIn(dict(port=443, name="caddy"), report["services"])
        self.assertIn(dict(address="192.168.10.15", network="192.168.10.0/23"), report["addresses"])
        self.assertEqual(report["ufw"], "inactive")
        self.op.execute("install")
        self.assertEqual(self.op.project, self.project)
        self.op.docker()
        self.assertFalse(any(c.args[0] == "apt-get" or c.args[:2] == ("systemctl", "enable")
                             for c in self.run.call_args_list))

    def test_missing_docker_requires_approval_and_safe_packages(self):
        self.shared_server()
        self.docker_present = False
        self.op.execute("inspect")
        self.assertFalse(self.root.exists())
        self.assertEqual(self.op.status()["inspection"]["docker"], "missing")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("install")
        self.assertFalse(self.root.exists())
        self.packages += b"installed containerd\n"
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("inspect")
        self.assertEqual(self.op.status()["issue"]["resource"], "containerd")
        self.assertFalse(any(c.args[0] == "apt-get" for c in self.run.call_args_list))

    def test_incompatible_or_unavailable_engine_is_never_replaced(self):
        self.shared_server()
        for version, reason in ((b"27.5.0", "incompatible"), (vps.Failure("docker"), "unknown"),
                                (vps.Failure("permission"), "denied")):
            self.engine = version
            with self.assertRaises(vps.Failure):
                self.op.execute("inspect")
            result = self.op.status()
            self.assertEqual(result["inspection"]["docker"], reason)
            self.assertEqual(result["issue"]["stage"], "docker")
            self.assertFalse(self.root.exists())

    def test_occupied_ranges_give_no_choice(self):
        self.shared_server()
        self.port_free.side_effect = lambda port, **kwargs: port == 8080
        self.op.execute("inspect")
        report = self.op.status()["inspection"]
        self.assertIsNone(report["https_port"])
        self.assertFalse(self.op.status()["port_free"])
        self.port_free.side_effect = None
        self.port_free.return_value = False
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("inspect")
        self.assertIsNone(self.op.status()["inspection"]["http_port"])
        self.assertEqual(self.op.status()["issue"]["resource"], "http")

    def test_stale_or_missing_approval_cannot_install(self):
        self.shared_server()
        self.op.execute("inspect")
        for approval in (None, {**APPROVAL, "http_port": 18088}, {**APPROVAL, "engine_version": "28.1.1"}):
            self.request(approval=approval)
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("install")
            self.assertFalse(self.root.exists())
        self.request()
        self.port_free.side_effect = lambda port, **kwargs: port != 8080
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("install")
        self.assertEqual(self.op.status()["inspection"]["http_port"], 18080)
        self.op.load_image.assert_not_called()

    def test_foreign_names_labels_tags_and_timer_appearing_late_stop_install(self):
        self.shared_server()
        self.op.execute("inspect")
        for field, value in (
            ("foreign", json.dumps(dict(ID="abc", Names=self.project + "-server-1",
                                        State="exited", Ports="")).encode() + b"\n"),
            ("labels", b"abc\n"),
            ("tags", b"sha256:" + b"f" * 64),
            ("network", (self.project + "_default\n").encode()),
            ("unit", b"LoadState=loaded\nFragmentPath=/usr/lib/systemd/system/mywork-vps-backup.service\n"),
        ):
            with self.subTest(field=field):
                setattr(self, field, value)
                with self.assertRaisesRegex(vps.Failure, "conflict"):
                    self.op.execute("install")
                self.assertFalse(self.root.exists())
                setattr(self, field, b"")
        (self.units / "mywork-vps-backup.timer").symlink_to(self.units / "missing")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("install")
        self.assertFalse(self.root.exists())
        self.op.load_image.assert_not_called()

    def test_approval_is_rechecked_before_activation(self):
        self.shared_server()
        self.transfer()
        self.op.execute("install")
        self.port_free.side_effect = lambda port, **kwargs: port != 8080
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            with self.assertRaisesRegex(vps.Failure, "port"):
                self.op.execute("activate")
        self.assertEqual(self.op.status()["state"], "staging")

    def test_tag_is_rechecked_immediately_before_load(self):
        self.shared_server()
        self.op.execute("install")
        self.tags = b"sha256:" + b"f" * 64
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            vps.Operation.load_image(self.op, self.inbox / "image.tar.gz", self.op.config)
        self.assertFalse(any(c.args[:3] == ("docker", "image", "load") for c in self.run.call_args_list))

    def test_timer_overrides_block_replacement(self):
        self.shared_server()
        self.op.execute("install")
        self.unit = b"LoadState=loaded\nDropInPaths=/etc/foreign.conf\n"
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            vps.Operation.schedule(self.op)
        self.assertFalse(list(self.units.iterdir()))

    def test_data_symlink_on_resume_cannot_redirect_compose(self):
        self.op.database.side_effect = vps.Failure("database")
        with self.assertRaisesRegex(vps.Failure, "database"):
            self.op.execute("install")
        (self.root / "data/files").rmdir()
        (self.root / "data/files").symlink_to(self.inbox)
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.new_process()
            self.op.execute("install")

    def test_fallback_ports_are_kept_across_reboots(self):
        self.port_free.side_effect = lambda port, **kwargs: port not in (8080, 18080, 8443, 18443, 18444)
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["api_port"], 18081)
        self.assertEqual(self.op.status()["tls_port"], 18445)
        self.request(approval={**APPROVAL, "http_port": 18081, "https_port": 18445})
        self.op.execute("install")
        self.port_free.side_effect = None
        self.new_process()
        self.assertEqual(self.op.status()["api_port"], 18081)
        self.assertEqual(self.op.status()["tls_port"], 18445)
        self.port_free.side_effect = lambda port, **kwargs: port != 18445
        self.request(ip="203.0.113.1")
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("publish")
        self.assertEqual(self.op.status()["tls_port"], 18445)

    def test_occupied_public_range_keeps_private_access(self):
        self.port_free.side_effect = lambda port, **kwargs: port == 8080
        self.request(approval={**APPROVAL, "https_port": None})
        self.op.execute("install")
        self.assertFalse(self.op.status()["port_free"])
        self.assertEqual(self.op.status()["api_port"], 8080)
        self.assertEqual(self.op.status()["state"], "active")

    def test_cleanup_on_an_empty_server_touches_only_its_inbox(self):
        other = self.inbox.with_name(".mw-" + "e" * 32)
        other.mkdir(mode=0o700)
        (other / "image.tar.gz").write_bytes(IMAGE)
        self.op.execute("cleanup")
        self.assertFalse((self.inbox / "image.tar.gz").exists())
        self.assertFalse((self.inbox / "admin.password").exists())
        self.assertFalse(self.root.exists())
        self.assertEqual((other / "image.tar.gz").read_bytes(), IMAGE)
        self.run.assert_not_called()

    def test_cleanup_only_removes_owned_warm_files(self):
        self.op.execute("install")
        warm = self.inbox / "warm"
        warm.mkdir(mode=0o700)
        good = warm / ("a" * 64)
        good.write_bytes(b"synthetic")
        other = self.root.parent / "outside"
        other.write_bytes(b"other")
        link = warm / ("b" * 64)
        link.symlink_to(other)
        with self.assertRaisesRegex(vps.Failure, "transfer"):
            self.op.execute("cleanup")
        self.assertTrue(good.exists())
        self.assertTrue(other.exists())
        link.unlink()
        self.op.execute("cleanup")
        self.assertFalse(warm.exists())

    def test_automatic_service_restart_does_not_restart_the_database(self):
        self.op.execute("install")
        self.new_process()
        self.op.execute("restart")
        self.assertEqual(self.calls(), [("restart", "server")])
        self.assertEqual(self.op.api.call_count, 1)
        self.op.database.assert_not_called()

    def test_fresh_restart_recovers_activation_without_reinitializing(self):
        self.op.api.side_effect = vps.Failure("verify")
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("install")
        self.new_process()
        self.op.execute("restart")
        self.assertEqual(self.op.status()["step"], "private_ready")
        self.assertFalse(any("create-admin" in c for c in self.calls()))

    def test_sftp_directory_cannot_be_a_link(self):
        linked = self.inbox.parent / ".mw-0123456789abcdefabcd"
        linked.symlink_to(self.inbox)
        self.op.inbox = linked
        with self.assertRaisesRegex(vps.Failure, "permission"):
            self.op.execute("install")
        self.op.load_image.assert_not_called()

    def test_wrong_identity_cannot_clean_another_attempt(self):
        self.op.execute("install")
        self.request(install_id="b" * 32)
        secret = self.inbox / "server.key"
        secret.write_bytes(b"untouched")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("cleanup")
        self.assertEqual(secret.read_bytes(), b"untouched")

    def test_aborted_install_does_not_leave_password_in_uploads(self):
        (self.inbox / "image.tar.gz").write_bytes(b"changed")
        with self.assertRaisesRegex(vps.Failure, "package"):
            self.op.execute("install")
        self.assertFalse((self.inbox / "admin.password").exists())

    def test_no_foreign_secret_in_status_or_diagnostic(self):
        self.op.execute("install")
        marker = self.root / "data/files/mywork-health.json"
        marker.write_text(json.dumps({"state": "Unsafe", "log": "never sent"}))
        reply = self.op.status()
        self.assertEqual(reply["health_state"], "Unsafe")
        self.assertNotIn("never sent", json.dumps(reply))

    def server_compose_config(self):
        # config не запускает контейнеры, не обращается к Docker Engine и не требует root.
        import os
        env = dict(os.environ, MW_DATA=str(self.root / "data"), MW_ROOT=str(self.root),
                   MW_GUARD=str(self.root / "guard"), MW_GATEWAY="172.24.0.1",
                   MW_API_PORT="18081", MW_TIMEZONE="Europe/Moscow", MW_VPS_ID=REQUEST["install_id"],
                   MW_IMAGE="sha256:" + "b" * 64, MW_POSTGRES=REQUEST["postgres"])
        out = subprocess.check_output(["docker", "compose", "-p", "mywork-vps", "-f",
            self.inbox / "compose.yaml", "config", "--format", "json"], env=env)
        return json.loads(out)

    @unittest.skipUnless(shutil.which("docker"), "Для разбора YAML нужен Docker Compose")
    def test_server_compose_drops_privileges(self):
        server = self.server_compose_config()["services"]["server"]
        self.assertEqual(server["cap_drop"], ["ALL"])
        self.assertIn("no-new-privileges:true", server["security_opt"])

    @unittest.skipUnless(shutil.which("docker"), "Для разбора YAML нужен Docker Compose")
    def test_compose_uses_the_selected_loopback_port(self):
        config = self.server_compose_config()
        services = config["services"]
        self.assertNotIn("ports", services["db"])
        for resource in (*services.values(), config["networks"]["default"]):
            self.assertEqual(resource["labels"]["io.mywork.installation"], REQUEST["install_id"])
        server = services["server"]
        self.assertEqual(len(server["ports"]), 1)
        self.assertEqual(server["ports"][0]["host_ip"], "127.0.0.1")
        self.assertEqual(str(server["ports"][0]["published"]), "18081")
        self.assertEqual(server["command"], ["--trusted-proxy", "172.24.0.1", "serve"])
        self.assertEqual(server["environment"]["MW_VPS_ID"], REQUEST["install_id"])
        self.assertNotIn("db_password", str(server["secrets"]))

    def test_check_is_read_only(self):
        self.op.execute("inspect")
        self.op.preflight.assert_called_once()
        self.assertFalse(self.root.exists())
        self.assertFalse(self.op.compose.called)

    def test_rejects_foreign_data(self):
        self.root.mkdir()
        file = self.root / "important"
        file.write_text("unchanged")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.new_process()
            self.op.execute("install")
        self.assertEqual(file.read_text(), "unchanged")
        self.assertFalse(self.op.compose.called)

    def test_rejects_foreign_owner_even_with_private_permissions(self):
        self.op.execute("install")
        with patch.object(vps.os, "geteuid", return_value=self.root.stat().st_uid + 1):
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.new_process()

    def test_second_install_is_busy(self):
        with vps.locked(self.root):
            with self.assertRaisesRegex(vps.Failure, "busy"):
                self.op.execute("install")
        self.assertFalse(self.op.compose.called)

    def test_changed_image_never_loaded(self):
        (self.inbox / "image.tar.gz").write_bytes(b"different-image")
        with self.assertRaisesRegex(vps.Failure, "package"):
            self.op.execute("install")
        self.op.load_image.assert_not_called()
        self.op.database.assert_not_called()

    def test_no_interpolated_docker_input(self):
        for fields in ({"version": "0.1.5\nBAD=1"}, {"timezone": "../etc/passwd"},
                       {"postgres": "postgres:latest"}, {"install_id": "../foreign"},
                       {"install_id": "01234567-89ab-cdef-0123-456789abcdef"}):
            self.request(**fields)
            (self.inbox / "admin.password").write_bytes(PASSWORD)
            with self.assertRaises(vps.Failure):
                self.op.execute("install")
        self.op.load_image.assert_not_called()

    def test_resume_preserves_credentials_and_volumes(self):
        self.op.database.side_effect = vps.Failure("database")
        with self.assertRaisesRegex(vps.Failure, "database"):
            self.op.execute("install")
        passwords = [self.root / "secrets" / name for name in ("db_password", "app_password")]
        before = [p.read_bytes() for p in passwords]
        self.assertNotEqual(*before)
        self.assertFalse((self.inbox / "admin.password").exists())
        self.new_process()
        self.op.execute("install")
        self.assertEqual([p.read_bytes() for p in passwords], before)
        self.assertEqual(self.op.state["state"], "active")
        calls = [c for c in self.op.compose.call_args_list if "create-admin" in c.args]
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0].kwargs["stdin"], PASSWORD + b"\n")
        self.assertNotIn(PASSWORD.decode(), repr(calls[0].args))
        self.assertNotIn(PASSWORD.decode(), json.dumps(self.op.status()))
        self.assertFalse(any(f.name == "admin.password" for f in self.root.rglob("*")))
        self.assertFalse((self.inbox / "image.tar.gz").exists())

    def test_active_target_is_never_reinitialized(self):
        self.op.execute("install")
        self.new_process()
        self.op.execute("install")
        self.op.database.assert_not_called()
        self.op.compose.assert_not_called()
        self.request(install_id="b" * 32)
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("install")

    def test_transfer_starts_with_empty_target(self):
        self.transfer()
        self.op.execute("install")
        self.assertEqual(self.op.state["state"], "staging")
        self.assertEqual(self.op.status()["report"], REPORT)
        calls = self.calls()
        self.assertEqual(len(calls), 1)
        self.assertIn("transfer-from-sqlite", calls[0])
        self.assertIn("--json", calls[0])
        self.assertIn("/source", calls[0])
        self.assertNotIn("create-admin", calls[0])
        self.new_process()
        self.op.execute("activate")
        self.assertEqual(self.op.status()["state"], "active")
        self.assertTrue(any("up" in c and "server" in c for c in self.calls()))

    def test_docker_can_be_prepared_before_transfer(self):
        self.request(mode="transfer", login="")
        self.op.execute("prepare")
        self.op.database.assert_called_once()
        self.assertEqual(self.op.status()["operation_id"], REQUEST["operation_id"])
        self.assertEqual(self.op.status()["state"], "staging")
        self.op.compose.assert_not_called()
        self.new_process()
        (self.inbox / "admin.password").touch()
        self.transfer()
        self.op.execute("install")
        self.assertEqual(self.op.status()["report"], REPORT)
        self.op.load_image.assert_not_called()

    def test_ssh_transfer_does_not_reserve_or_require_a_suggested_https_port(self):
        self.port_free.side_effect = lambda port, **kw: port != 8443
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["inspection"]["https_port"], 18443)
        self.transfer()
        self.request(mode="transfer", login="", approval=dict(APPROVAL, https_port=None))
        self.op.execute("prepare")
        self.new_process()
        self.op.compose.return_value = json.dumps(REPORT).encode()
        self.port_free.side_effect = lambda port, **kw: port == 8080
        self.op.execute("inspect")
        self.op.execute("install")
        self.assertEqual(self.op.status()["report"], REPORT)
        self.new_process()
        self.op.execute("inspect")
        self.op.execute("activate")
        self.assertEqual(self.op.state["step"], "private_ready")
        self.assertIsNone(self.op.state["approval"]["https_port"])
        self.assertFalse(self.op.state["public"])

    def test_verified_transfer_activates_privately_if_approved_https_port_was_taken(self):
        self.transfer()
        self.op.execute("install")
        self.new_process()
        self.port_free.side_effect = lambda port, **kw: port != 8443
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["inspection"]["https_port"], 18443)
        self.op.execute("activate")
        self.assertEqual(self.op.state["step"], "private_ready")
        self.assertEqual(self.op.state["approval"], APPROVAL)
        self.assertFalse(self.op.state["public"])

    def test_staging_inspection_and_reset_recheck_approved_ports_under_lock(self):
        self.transfer()
        self.op.execute("install")
        self.new_process()
        for port, resource in ((8080, "http"), (8443, "https")):
            self.port_free.side_effect = lambda selected, **kw: selected != port
            for action in (("inspect", "reset", "activate") if resource == "http" else ("reset",)):
                with self.subTest(port=port, action=action):
                    with self.assertRaisesRegex(vps.Failure, "port"):
                        self.op.execute(action)
                    reply = self.op.status("port")
                    self.assertEqual(reply["issue"]["code"], "occupied")
                    self.assertEqual(reply["issue"]["resource"], resource)
                    self.assertEqual(reply["issue"]["expected"], str(port))
                    self.assertEqual(reply["operation_id"], REQUEST["operation_id"])
                    self.assertEqual(reply["step"], "verify")
                    self.assertTrue((self.root / "data/postgres").is_dir())
                    self.op.compose.assert_not_called()
        self.port_free.side_effect = None
        self.op.execute("inspect")
        self.op.execute("activate")
        self.assertEqual(self.op.status()["state"], "active")

    def test_staging_inspection_keeps_available_fallback_when_preferred_ports_return(self):
        self.port_free.side_effect = lambda port, **kw: port not in (8080, 8443)
        self.transfer()
        approval = dict(APPROVAL, http_port=18080, https_port=18443)
        self.request(mode="transfer", login="", approval=approval)
        self.op.execute("install")
        self.port_free.side_effect = None
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["inspection"], approval)
        self.op.execute("reset")
        self.assertEqual(self.op.state["step"], "cancelled")

    def test_reset_requires_a_recognized_transfer_step_and_operation(self):
        self.transfer()
        self.op.execute("install")
        self.new_process()
        for change in (dict(step="future"), dict(operation_id=None)):
            self.op.save(**change)
            self.request(mode="transfer", login="", operation_id=self.op.state["operation_id"])
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("reset")
            self.op.compose.assert_not_called()
            self.op.save(step="verify", operation_id=REQUEST["operation_id"])

    def test_new_attempt_must_prove_which_cancelled_snapshot_it_replaces(self):
        self.transfer()
        self.op.execute("install")
        first = REQUEST["operation_id"]
        other = "2" * 32
        self.request(mode="transfer", login="", operation_id=other)
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("reset")
        self.request(mode="transfer", login="", approval={**APPROVAL, "https_port": 18443})
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("reset")
        self.request(mode="transfer", login="")
        self.op.execute("reset")
        for previous in (None, "3" * 32):
            self.request(mode="transfer", login="", operation_id=other, previous_operation_id=previous)
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("prepare")
        self.request(mode="transfer", login="", operation_id=other, previous_operation_id=first)
        self.port_free.side_effect = lambda port, **kw: port != 8443
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("prepare")
        self.assertEqual(self.op.status()["operation_id"], first)
        self.assertEqual(self.op.status()["step"], "cancelled")
        self.port_free.side_effect = None
        self.op.execute("prepare")
        self.assertEqual(self.op.status()["operation_id"], other)
        self.op.execute("reset")
        self.request(mode="transfer", login="", operation_id="4" * 32, previous_operation_id=first)
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("prepare")
        self.assertEqual(self.op.status()["operation_id"], other)

    def test_cancelled_snapshot_cannot_be_activated_late(self):
        self.transfer()
        self.op.execute("install")
        self.new_process()
        self.op.execute("reset")
        self.assertEqual(self.op.state["step"], "cancelled")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("activate")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("prepare")
        self.request(mode="transfer", login="", operation_id="2" * 32, previous_operation_id=REQUEST["operation_id"])
        self.op.execute("prepare")
        self.op.load_image.assert_not_called()
        self.assertTrue((self.root / ("staging-" + "1" * 32) / "data/postgres").exists())
        self.request(mode="transfer", login="")
        for action in ("install", "activate", "reset"):
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute(action)

    def test_reset_never_stops_active_database(self):
        self.transfer()
        self.op.execute("install")
        self.op.execute("activate")
        self.new_process()
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("reset")
        self.op.compose.assert_not_called()

    def resume_after_stopped_database_setup(self, job):
        self.observe_host()
        del self.op.compose
        self.op.database.side_effect = lambda: setattr(self, "docker_service", STOPPED_DOCKER)
        jobs = []
        host = self.host_command
        def command(*args):
            if args[:2] == ("docker", "compose") and "run" in args:
                jobs.append(args[args.index("server") + 1])
                return json.dumps(REPORT).encode()
            return host(*args)
        self.host_command = command
        with self.assertRaises(vps.DockerUnavailable):
            self.op.execute("install")
        self.assertEqual(self.op.status()["issue"]["code"], "stopped")
        self.assertEqual(jobs, [])
        self.assertEqual(self.op.status()["step"], "database")
        self.docker_service = ACTIVE_DOCKER
        self.op.database.side_effect = None
        with patch.object(vps.os, "geteuid", side_effect=[self.root.stat().st_uid, 0]):
            self.op.execute("install")
        self.assertEqual(jobs, [job])
        self.assertTrue(self.op.state["initialized"])

    def test_stopped_before_admin_creation_allows_one_retry(self):
        self.resume_after_stopped_database_setup("create-admin")
        self.assertEqual(self.op.status()["state"], "active")

    def test_stopped_before_transfer_allows_one_retry(self):
        self.transfer()
        self.resume_after_stopped_database_setup("transfer-from-sqlite")
        self.assertEqual(self.op.status()["report"], REPORT)

    def test_lost_commit_reply_never_reimports(self):
        self.transfer()
        self.op.compose.side_effect = vps.Failure("transfer")
        with self.assertRaises(vps.Failure):
            self.op.execute("install")
        self.new_process()
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            self.op.execute("install")
        self.op.compose.assert_not_called()
        self.op.previous_result.return_value = json.dumps(REPORT).encode()
        self.op.execute("install")
        self.assertEqual(self.op.status()["report"], REPORT)
        self.op.compose.assert_not_called()

    def interrupted_setup(self, status=None, exit_code=None):
        self.op.compose.side_effect = vps.Failure("initialize")
        with self.assertRaises(vps.Failure):
            self.op.execute("install")
        self.new_process()
        job = "mywork-setup-" + REQUEST["install_id"]
        rows = {job: {"ID": "a" * 64, "State": status}} if status else {}
        self.op.containers = Mock(return_value=rows)
        self.op.check_container = Mock()
        self.run.reset_mock()
        def docker(*args, **kwargs):
            if "{{json .State}}" in args:
                return json.dumps(dict(Status=status, ExitCode=exit_code)).encode()
            return b""
        self.run.side_effect = docker

    def test_missing_create_container_allows_one_retry(self):
        self.interrupted_setup()
        self.op.execute("install")
        self.op.database.assert_called_once()
        self.assertEqual(len([c for c in self.calls() if "create-admin" in c]), 1)
        self.assertEqual(self.op.status()["state"], "active")

    def test_failed_create_container_is_removed_and_retried(self):
        self.interrupted_setup("exited", 1)
        self.op.execute("install")
        self.op.check_container.assert_any_call("a" * 64, "server", True)
        commands = [c.args for c in self.run.call_args_list]
        self.assertLess(commands.index(("docker", "logs", "a" * 64)),
                        commands.index(("docker", "rm", "a" * 64)))
        self.assertEqual(len([c for c in self.calls() if "create-admin" in c]), 1)
        self.assertEqual(self.op.status()["state"], "active")

    def test_created_container_can_retry_after_reboot(self):
        self.interrupted_setup("created", 0)
        self.op.compose.side_effect = vps.Failure("initialize")
        with self.assertRaisesRegex(vps.Failure, "initialize"):
            self.op.execute("install")
        self.assertEqual(len([c for c in self.calls() if "create-admin" in c]), 1)
        self.assertEqual((self.root / "secrets/admin.password").read_bytes(), PASSWORD + b"\n")

    def test_running_create_container_is_never_retried(self):
        self.interrupted_setup("running", 0)
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            self.op.execute("install")
        self.assertFalse(any(c.args[:2] == ("docker", "rm") for c in self.run.call_args_list))
        self.op.compose.assert_not_called()
        self.assertTrue(self.op.state["attempted"])

    def test_foreign_create_container_is_never_removed(self):
        self.interrupted_setup("exited", 1)
        self.op.check_container.side_effect = vps.Failure("conflict")
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            self.op.execute("install")
        self.assertFalse(any(c.args[:2] == ("docker", "rm") for c in self.run.call_args_list))
        self.op.compose.assert_not_called()
        self.assertTrue(self.op.state["attempted"])

    def test_lost_create_reply_never_recreates(self):
        self.interrupted_setup("exited", 0)
        self.op.previous_result.return_value = b""
        self.op.execute("install")
        self.assertEqual(self.op.status()["state"], "active")
        self.assertFalse(any("create-admin" in c for c in self.calls()))

    def test_link_cannot_escape_transfer_or_cleanup(self):
        src = self.transfer()
        outside = self.root.parent / "outside"
        outside.write_bytes(b"never uploaded")
        (src / "attachments" / "link").symlink_to(outside)
        with self.assertRaisesRegex(vps.Failure, "transfer"):
            self.op.execute("install")
        self.assertEqual(outside.read_bytes(), b"never uploaded")
        self.op.compose.assert_not_called()


class Return(Fixture):
    def setUp(self):
        super().setUp()
        units = self.root.parent / "units"
        units.mkdir()
        locations = patch.object(vps, "UNITS", units)
        locations.start()
        self.addCleanup(locations.stop)
        self.op.execute("install")
        self.run.return_value = b"LoadState=not-found\n"
        vps.Operation.schedule(self.op)
        self.request(operation_id="1" * 32)
        self.new_process()
        self.op.compose.side_effect = self.compose
        self.run.reset_mock()
        self.run.side_effect = self.command
        self.running = True
        self.db_running = True
        self.no_restart = set()
        self.foreign = False
        self.disabled = []
        self.fail_disable = False

    def command(self, *args, **kwargs):
        if args[0] == "du":
            return b"1024\tdata"
        if args[:2] == ("openssl", "x509") and "-ext" in args:
            return b"IP Address:203.0.113.11"
        if args[:2] == ("openssl", "pkey") or "-pubkey" in args:
            return b"synthetic-public-key"
        if args[:2] == ("docker", "update"):
            self.no_restart.add(args[-1])
        if args[:2] == ("docker", "stop"):
            if args[-1] == "b" * 64:
                self.running = False
            else:
                self.db_running = False
        if args[:3] == ("docker", "container", "inspect"):
            db = args[-1] == "d" * 64
            labels = {"com.docker.compose.project": self.op.project,
                      "com.docker.compose.service": "db" if db else "server",
                      "com.docker.compose.project.config_files": str(self.op.release / "compose.yaml")}
            labels.update({"io.mywork.installation": REQUEST["install_id"], "com.docker.compose.oneoff": "False"})
            mount = dict(Type="bind", Source=str(self.op.data / ("postgres" if db else "files")),
                         Destination="/var/lib/postgresql/data" if db else "/var/lib/mywork")
            if self.foreign:
                mount["Source"] = "/foreign"
            restart = "no" if args[-1] in self.no_restart else "unless-stopped"
            running = self.db_running if db else self.running
            return json.dumps(dict(Config=dict(Labels=labels, Image=REQUEST["postgres"] if db
                                                           else self.op.state["image"]), Mounts=[mount],
                                   State=dict(Running=running, Status="running" if running else "exited"),
                                   HostConfig=dict(NetworkMode=self.op.project + "_default",
                                                   RestartPolicy=dict(Name=restart), PortBindings={} if db else {
                                       "8080/tcp": [dict(HostIp="127.0.0.1", HostPort="8080")]} ))).encode()
        if args[:2] == ("docker", "start"):
            self.assertEqual(args[-1], "b" * 64)
            self.running = True
        if args[:2] == ("systemctl", "disable"):
            if self.fail_disable:
                raise vps.Failure("restart")
            self.disabled.append(args[-1])
        if args[:2] == ("systemctl", "show"):
            unit = args[-1]
            nginx = unit == "nginx.service"
            path = Path("/usr/lib/systemd/system") / unit if nginx else vps.UNITS / unit
            override = str(vps.UNITS / "nginx.service.d/mywork.conf") if nginx else ""
            status = ("UnitFileState=enabled\nActiveState=active\n" if nginx and unit not in self.disabled
                      else "UnitFileState=disabled\nActiveState=inactive\n")
            return (f"FragmentPath={path}\nDropInPaths={override}\nLoadState=loaded\n"
                    f"MainPID={301 if unit not in self.disabled else 0}\nNeedDaemonReload=no\n{status}").encode()
        if args[0] == "ss":
            return b'LISTEN 0 128 0.0.0.0:8443 0.0.0.0:* users:(("nginx",pid=301,fd=5))\n'
        return b""

    def compose(self, *args, **kwargs):
        if "ps" in args:
            if "db" in args:
                return b"d" * 64
            return b"b" * 64 if self.running or "-a" in args else b""
        if "stop" in args:
            self.running = False
        if "start" in args or "up" in args:
            self.running = True
        if "export-sqlite" in args:
            self.assertFalse(self.running)
            path = Path(next(a.split(":")[0] for a in args if a.endswith(":/export"))) / "workshop"
            path.mkdir()
            (path / "mywork.db").write_bytes(b"synthetic")
            (path / "mywork-transfer.json").write_text("{}")
            return json.dumps(REPORT).encode()
        return b""

    def test_return_to_local_uses_latest_server_data(self):
        self.op.execute("export_local")
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["state"], "exporting")
        self.assertEqual(self.op.status()["step"], "export_ready")
        self.assertEqual(self.op.status()["report"], REPORT)
        self.assertEqual((self.inbox / "workshop/mywork.db").read_bytes(), b"synthetic")
        self.op.execute("confirm_export")
        self.op.execute("confirm_export")
        self.assertEqual(self.op.status()["state"], "archived")
        self.assertEqual(self.disabled, ["mywork-vps-backup.timer"])
        self.assertFalse(self.db_running)
        self.assertEqual(self.no_restart, {"b" * 64, "d" * 64})
        for action in ("start", "start_private", "restart", "activate", "install", "backup", "cancel_export", "upgrade"):
            with self.assertRaises(vps.Failure):
                self.op.execute(action)
        self.assertFalse(self.running)
        self.op.execute("cleanup")
        self.assertFalse((self.inbox / "workshop").exists())

    def test_start_reuses_running_server_and_starts_only_exited_service(self):
        self.op.execute("start")
        self.assertTrue(self.running)
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))
        self.running = False
        self.op.execute("start")
        self.assertTrue(self.running)
        self.assertEqual(self.op.api.call_count, 2)
        self.assertFalse(any(c.args[:2] == ("docker", "restart") for c in self.run.call_args_list))
        self.assertTrue(all(c.args[0] == "ps" for c in self.op.compose.call_args_list))

    def test_private_start_reuses_only_own_server_without_restoring_https(self):
        self.assertIn("start_private", vps.ACTIONS)
        for proxy in ("container", "legacy"):
            with self.subTest(proxy=proxy):
                self.running = False
                self.op.save(step="ready", public=True, proxy=proxy, https_paused=True, ca="a" * 64,
                             ufw_rule="unchanged", https_issue={"code": "expired"})
                before = dict(self.op.state)
                self.run.reset_mock()
                self.op.https.resume = Mock(side_effect=AssertionError("unexpected HTTPS"))
                for _ in range(2):
                    self.op.execute("start_private")
                self.assertEqual(self.op.state, before)
                self.assertTrue(self.running)
                self.assertTrue(self.db_running)
                self.assertEqual([c.args for c in self.run.call_args_list if c.args[:2] == ("docker", "start")],
                                 [("docker", "start", "b"*64)])
                self.assertFalse(any(c.args[0] in ("systemctl", "ufw", "nginx") for c in self.run.call_args_list))
                self.assertTrue(all(c.args[0] == "ps" for c in self.op.compose.call_args_list))
                self.op.https.resume.assert_not_called()
        self.assertEqual(self.op.api.call_count, 4)

    def test_private_start_checks_identity_and_requires_authenticated_api(self):
        del self.op.api
        server = dict(app="mw", version=REQUEST["version"], vps_id=REQUEST["install_id"],
                      auth_required=True, has_users=True)
        for change, status in ((dict(vps_id="c" * 32), 401), (dict(auth_required=False), 401),
                               (dict(has_users=False), 401), ({}, 200), ({}, 401)):
            with self.subTest(change=change, status=status), patch.object(vps.http.client, "HTTPConnection") as http:
                self.running = False
                first = Mock(status=200)
                first.read.return_value = json.dumps({**server, **change}).encode()
                connection = http.return_value
                connection.getresponse.side_effect = [first, Mock(status=status)]
                if change or status != 401:
                    with self.assertRaisesRegex(vps.Failure, "verify"):
                        self.op.execute("start_private")
                else:
                    self.op.execute("start_private")
                http.assert_called_once_with("127.0.0.1", 8080, timeout=3)
                paths = [("GET", "/api/v1/server-info")]
                if not change:
                    paths.append(("GET", "/api/v1/about"))
                self.assertEqual([c.args for c in connection.request.call_args_list], paths)
                connection.close.assert_called_once()

    def test_both_start_paths_check_host_and_docker_listeners_before_starting(self):
        for action in ("start", "start_private"):
            for docker in (False, True):
                with self.subTest(action=action, docker=docker):
                    self.running = False
                    self.op.save(https_paused=True)
                    self.op.https.resume = Mock()
                    self.op.api.reset_mock()
                    self.run.reset_mock()
                    self.port_free.return_value = docker
                    def blocked(*args, **kwargs):
                        if docker and args[:2] == ("docker", "ps"):
                            return json.dumps(dict(ID="f"*64, Names="other", State="running",
                                                   Ports="127.0.0.1:8080->8081/tcp")).encode()
                        return self.command(*args, **kwargs)
                    self.run.side_effect = blocked
                    with self.assertRaisesRegex(vps.Failure, "port") as failure:
                        self.op.execute(action)
                    cause = failure.exception.cause
                    self.assertEqual((cause["stage"], cause["code"], cause["resource"], cause["expected"]),
                                     ("port", "occupied", "http", "8080"))
                    self.assertFalse(self.running)
                    self.op.api.assert_not_called()
                    self.op.https.resume.assert_not_called()
                    self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))
                    self.port_free.return_value = True
                    def released(*args, **kwargs):
                        if args[:2] == ("docker", "ps"):
                            return json.dumps(dict(ID="b"*64, Names="own", State="exited",
                                                   Ports="127.0.0.1:8080->8080/tcp")).encode()
                        return self.command(*args, **kwargs)
                    self.run.side_effect = released
                    self.op.execute(action)
                    self.assertTrue(self.running)
                    self.op.api.assert_called_once()
                    self.assertEqual(self.op.https.resume.call_count, int(action == "start"))

    def test_private_start_rejects_foreign_pending_stopped_db_and_exporting(self):
        self.running = False
        self.op.save(step="verify")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("start_private")
        self.op.save(step="private_ready")
        self.foreign = True
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("start_private")
        self.foreign = False
        self.op.check_database.side_effect = vps.Failure("database")
        with self.assertRaisesRegex(vps.Failure, "database"):
            self.op.execute("start_private")
        self.op.check_database.side_effect = None
        self.request(install_id="b"*32)
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("start_private")
        self.request()
        for phase in ("exporting", "archived"):
            self.op.save(state=phase)
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.op.execute("start_private")
        self.op.api.assert_not_called()
        self.assertFalse(self.running)

    def test_private_start_checks_database_ownership_before_pg_isready(self):
        del self.op.compose
        del self.op.check_database
        self.running = False
        with self.assertRaisesRegex(vps.Failure, "database"):
            self.op.execute("start_private")
        (self.op.data / "postgres/PG_VERSION").write_bytes(b"17\n")
        self.foreign = True
        def incorrect_database(*args, **kwargs):
            if args[:2] == ("docker", "ps"):
                if "--filter" in args:
                    return b"d" * 64
                return json.dumps(dict(ID="d" * 64, Names=self.op.project + "-db-1",
                                       State="running", Ports="")).encode()
            return self.command(*args, **kwargs)
        self.run.side_effect = incorrect_database
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("start_private")
        commands = [c.args for c in self.run.call_args_list]
        self.assertTrue(any(c[:3] == ("docker", "container", "inspect") and c[-1] == "d" * 64 for c in commands))
        self.assertFalse(any(c[:2] in (("docker", "compose"), ("docker", "start")) for c in commands))
        self.op.api.assert_not_called()
        self.assertFalse(self.running)

    def test_container_query_checks_ownership_and_ports_without_reading_environment(self):
        self.op.inspect_container("server")
        format_arg = next(c.args[4] for c in self.run.call_args_list
                          if c.args[:3] == ("docker", "container", "inspect"))
        for field in (".Config.Labels", ".Config.Image", ".HostConfig.PortBindings",
                      ".NetworkSettings.Ports", ".State.Running", ".Mounts"):
            self.assertIn(field, format_arg)
        for unrelated in ("{{json .}}", "{{json .Config}}", ".Env", ".Health"):
            self.assertNotIn(unrelated, format_arg)

    def test_start_checks_legacy_container_loopback_binding_even_without_approval(self):
        self.running = False
        state = self.op.state
        del state["approval"]
        state["project"] = "mywork-vps"
        self.op.save()
        def changed(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args[:3] == ("docker", "container", "inspect"):
                container = json.loads(output)
                container["HostConfig"]["PortBindings"]["8080/tcp"][0]["HostIp"] = "0.0.0.0"
                return json.dumps(container).encode()
            return output
        self.run.side_effect = changed
        for action in ("start", "start_private"):
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.op.execute(action)
        self.assertFalse(self.running)
        self.op.api.assert_not_called()
        self.run.side_effect = self.command
        self.op.execute("start_private")
        self.assertTrue(self.running)

    def test_start_rejects_pending_foreign_or_unhealthy_server(self):
        self.op.save(step="verify")
        self.running = False
        with self.assertRaises(vps.Failure):
            self.op.execute("start")
        self.op.save(step="private_ready")
        self.foreign = True
        with self.assertRaises(vps.Failure):
            self.op.execute("start")
        self.foreign = False
        self.op.check_database.side_effect = vps.Failure("database")
        with self.assertRaises(vps.Failure):
            self.op.execute("start")
        self.assertFalse(self.running)

    def test_start_cannot_restore_an_application_using_the_host_network(self):
        self.running = False
        def changed(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args[:3] == ("docker", "container", "inspect"):
                container = json.loads(output)
                container["HostConfig"]["NetworkMode"] = "host"
                return json.dumps(container).encode()
            return output
        self.run.side_effect = changed
        for action in ("start", "start_private"):
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.op.execute(action)
        self.assertFalse(self.running)
        self.op.api.assert_not_called()

    def test_cancel_prevents_late_confirm(self):
        source_id = "e" * 32
        self.op.save(operation_id=source_id, report=REPORT, config={**self.op.config, "mode": "transfer"})
        self.op.execute("export_local")
        self.op.execute("cancel_export")
        self.assertTrue(self.running)
        self.assertTrue(self.db_running)
        self.assertFalse(self.disabled)
        for action in ("confirm_export", "export_local"):
            with self.assertRaises(vps.Failure):
                self.op.execute(action)
        self.assertEqual(self.op.status()["state"], "active")
        self.assertEqual(self.op.status()["operation_id"], source_id)
        self.assertEqual(self.op.status()["report"], REPORT)
        self.op.execute("cleanup")
        self.assertFalse((self.inbox / "workshop").exists())

    def test_delayed_export_after_cancel_never_stops_server(self):
        self.op.execute("cancel_export")
        with self.assertRaises(vps.Failure):
            self.op.execute("export_local")
        self.assertTrue(self.running)

    def test_collision_prevents_export_before_stop(self):
        (self.inbox / "workshop").mkdir()
        other = self.inbox / "workshop/foreign"
        other.write_bytes(b"other")
        with self.assertRaises(vps.Failure):
            self.op.execute("export_local")
        self.assertTrue(self.running)
        self.op.execute("cancel_export")
        self.op.execute("cleanup")
        self.assertEqual(other.read_bytes(), b"other")

    def test_replaced_directory_is_never_cleaned(self):
        self.op.execute("export_local")
        self.op.execute("confirm_export")
        original = self.inbox / "workshop"
        original.rename(self.inbox / "saved")
        original.mkdir()
        other = original / "foreign"
        other.write_bytes(b"other")
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("cleanup")
        self.assertEqual(other.read_bytes(), b"other")

    def test_export_cannot_be_committed_while_service_accepts_writes(self):
        self.op.execute("export_local")
        self.running = True
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            self.op.execute("confirm_export")
        self.assertEqual(self.op.status()["state"], "exporting")

    def test_crash_after_cancellation_cannot_confirm_export(self):
        self.op.execute("export_local")
        self.op.api.side_effect = vps.Failure("verify")
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("cancel_export")
        self.assertEqual(self.op.status()["step"], "cancelling")
        with self.assertRaisesRegex(vps.Failure, "uncertain"):
            self.op.execute("confirm_export")
        self.op.api.side_effect = None
        self.op.execute("cancel_export")
        self.assertEqual(self.op.status()["state"], "active")

    def test_foreign_secondary_bind_is_not_an_owned_container(self):
        def changed(*args, **kwargs):
            data = self.command(*args, **kwargs)
            if args[:3] == ("docker", "container", "inspect"):
                details = json.loads(data)
                details["Mounts"].append(dict(Type="bind", Source="/foreign", Destination="/var/log"))
                return json.dumps(details).encode()
            return data
        self.run.side_effect = changed
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.owned_container("server")

    def test_foreign_mount_or_unit_never_stopped(self):
        self.foreign = True
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("export_local")
        self.foreign = False
        (vps.UNITS / "mywork-vps-backup.timer").write_bytes(b"foreign")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("export_local")
        self.assertTrue(self.running and self.db_running)
        self.assertFalse(self.disabled or self.no_restart)

    def test_interrupted_archive_can_only_continue(self):
        self.op.execute("export_local")
        self.fail_disable = True
        with self.assertRaisesRegex(vps.Failure, "restart"):
            self.op.execute("confirm_export")
        self.assertEqual(self.op.status()["step"], "archiving")
        with self.assertRaises(vps.Failure):
            self.op.execute("cancel_export")
        self.fail_disable = False
        self.op.execute("confirm_export")
        self.assertFalse(self.running or self.db_running)
        self.assertEqual(self.op.status()["state"], "archived")

    def test_changed_ufw_rule_cannot_trap_an_already_stopped_workshop_in_archiving(self):
        self.op.save(public=True, tls="tls-" + "0"*24, ip=IP, bind=BIND, source=SOURCE,
                     proxy="container", container={"id": "c"*64}, https_status="confirmed",
                     ufw_rule=dict(marker="mywork-" + REQUEST["install_id"], before="b"*64))
        # Этот стенд имитирует остановленный контейнер веб-службы.
        self.op.https.check_boot = Mock()
        self.op.https.inspect_proxy = Mock(return_value=False)
        def firewall_changed(*args, **kwargs):
            if args[:3] == ("ufw", "status", "verbose"):
                return (UFW + RULE + "   # administrative rule\n").encode()
            return self.command(*args, **kwargs)
        self.run.side_effect = firewall_changed
        self.op.execute("export_local")
        self.op.execute("confirm_export")
        self.op.execute("confirm_export")
        self.assertFalse(self.db_running or self.running)
        self.assertFalse(any(c.args[0] == "ufw" and "delete" in c.args for c in self.run.call_args_list))
        self.new_process()
        result = self.op.status()
        self.assertTrue(result["ok"])
        self.assertEqual(result["state"], "archived")
        warning = result["https"]["archive_issue"]
        self.assertEqual((warning["stage"], warning["code"]), ("ufw", "changed"))

    def legacy_proxy(self):
        self.op.save(public=True, tls="tls-" + "0"*24, ip=IP, ca=CA)
        directory = self.root / self.op.state["tls"]
        directory.mkdir()
        (directory / "ca.crt").write_bytes(b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----")
        (directory / "chain.crt").write_bytes((directory / "ca.crt").read_bytes())
        (directory / "server.key").write_bytes(b"synthetic-key")
        config = (DEPLOY / "tests/legacy-proxy.conf").read_text().replace("@IP@", IP)
        config = config.replace("@TLS@", str(directory)).replace("@PORT@", "8443").replace("@API_PORT@", "8080")
        (directory / "proxy.conf").write_text(config)
        (self.root / "proxy.conf").write_text(config)
        overrides = vps.UNITS / "nginx.service.d"
        overrides.mkdir()
        override = overrides / "mywork.conf"
        override.write_bytes(self.op.nginx_override())
        return override

    def test_export_retries_an_interrupted_legacy_disable_before_stopping_server(self):
        self.legacy_proxy()
        self.op.save(https_paused=True)
        def partial(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args[:2] == ("systemctl", "show") and args[-1] == "nginx.service":
                return output.replace(b"UnitFileState=enabled", b"UnitFileState=disabled")
            if args[:2] == ("docker", "stop"):
                self.assertIn("nginx.service", self.disabled)
            return output
        self.run.side_effect = partial
        self.op.execute("export_local")
        self.assertEqual(self.op.status()["step"], "export_ready")
        self.assertFalse(self.running)

    def test_only_our_proxy_is_disabled_after_confirmation(self):
        override = self.legacy_proxy()
        override.write_bytes(b"foreign")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("export_local")
        self.assertTrue(self.running)
        override.write_bytes(self.op.nginx_override())
        self.op.execute("export_local")
        self.assertEqual(self.disabled, ["nginx.service"])  # Приостановлен до повторной проверки приложения.
        self.op.execute("confirm_export")
        self.assertEqual(set(self.disabled), {"mywork-vps-backup.timer", "nginx.service"})
        # Ответ потерян после записи archived. Повтор не открывает доступ.
        self.new_process()
        self.run.reset_mock()
        self.op.execute("confirm_export")
        self.assertEqual(self.op.status()["state"], "archived")
        for action in ("start", "restart", "cancel_export"):
            with self.assertRaises(vps.Failure):
                self.op.execute(action)
        self.run.assert_not_called()


    def test_return_pauses_proxy_before_stopping_and_cancel_checks_identity_before_resume(self):
        events = []
        self.op.https.pause = lambda: events.append(("pause", self.running))
        self.op.https.resume = lambda: events.append(("resume", self.running))
        self.op.api.side_effect = lambda: events.append(("identity", self.running))
        self.op.execute("export_local")
        self.assertIn(("pause", True), events)
        self.assertNotIn(("resume", True), events)
        events.clear()
        self.op.execute("cancel_export")
        self.assertEqual(events, [("identity", True), ("resume", True)])


IP = "203.0.113.11"
BIND = "192.168.10.15"
SOURCE = "192.168.10.0/24"
CA = hashlib.sha256(b"abc").hexdigest()
ENDPOINT = dict(ip=IP, bind=BIND, source=SOURCE, https_port=8443)
UFW = ("Status: active\nLogging: on (low)\nDefault: deny (incoming), allow (outgoing), disabled (routed)\n"
       "New profiles: skip\n\nTo                         Action      From\n"
       "--                         ------      ----\n22/tcp                     ALLOW IN    Anywhere\n")
RULE = "192.168.10.15 8443/tcp     ALLOW IN    192.168.10.0/24"


class Proxy(Fixture):
    def host(self):
        self.op.execute("install")
        self.units = self.root.parent / "units"
        self.units.mkdir()
        units = patch.object(vps, "UNITS", self.units)
        units.start()
        self.addCleanup(units.stop)
        self.enabled = set()
        self.ufw = UFW
        self.legacy = False
        self.legacy_enabled = False
        self.running = set()
        self.proxy = {}
        self.run.side_effect = self.command
        self.backend()

    def backend(self):
        self.op.preflight.side_effect = lambda: self.op.reply.update(inspection={
            **APPROVAL, "services_status": "checked", "ufw": "active", "addresses_known": True,
            "addresses": [dict(address=BIND, network=SOURCE)]})
        self.op.inspect_container = Mock(return_value=("b"*64, {
            "State": {"Running": True}, "NetworkSettings": {"Ports": {
                "8080/tcp": [dict(HostIp="127.0.0.1", HostPort=str(self.op.state["api_port"]))]}}}))
        self.op.verify_https = Mock()

    def command(self, *args, **kwargs):
        if args[0] == "du":
            return b"1024\tdata"
        if args[0] == "ss":
            return b'LISTEN 0 128 0.0.0.0:8443 0.0.0.0:* users:(("nginx",pid=301,fd=5))\n' if self.legacy else b""
        if args[:2] == ("systemctl", "show") and args[-1] == "nginx.service":
            override = self.units / "nginx.service.d/mywork.conf"
            status = "UnitFileState=enabled\n" if self.legacy_enabled else "UnitFileState=disabled\n"
            status += "ActiveState=active\n" if self.legacy else "ActiveState=inactive\n"
            return (f"FragmentPath=/usr/lib/systemd/system/nginx.service\nDropInPaths={override}\n"
                    f"LoadState=loaded\nMainPID={301 if self.legacy else 0}\nNeedDaemonReload=no\n{status}").encode()
        if args[:2] == ("openssl", "pkey") or "-pubkey" in args:
            return b"synthetic-public-key"
        if args[:2] == ("openssl", "x509"):
            return b"IP Address:203.0.113.11"
        if args[:2] == ("systemctl", "show"):
            unit = args[-1]
            path = self.units / unit
            if not path.exists():
                return b"LoadState=not-found\n"
            state = "UnitFileState=enabled\nActiveState=active" if unit in self.enabled else (
                "UnitFileState=disabled\nActiveState=inactive")
            return f"FragmentPath={path}\nDropInPaths=\nLoadState=loaded\n{state}\n".encode()
        if args[:2] in (("systemctl", "enable"), ("systemctl", "disable")):
            if args[1] == "enable":
                self.enabled.add(args[-1])
            else:
                self.enabled.discard(args[-1])
            if args[-1] == "nginx.service":
                self.legacy_enabled = args[1] == "enable"
                if "--now" in args:
                    self.legacy = self.legacy_enabled
        if args == ("systemctl", "start", "nginx.service"):
            self.legacy = True
        if args[:2] == ("ufw", "status"):
            return self.ufw.encode()
        if args[:2] == ("ufw", "allow"):
            self.ufw += RULE + "       # " + args[-1] + "\n"
        if args[0] == "ufw" and "delete" in args:
            self.ufw = UFW
        if args[:3] == ("docker", "image", "inspect"):
            return b"linux/amd64 sha256:" + b"c" * 64
        if args[:2] == ("docker", "compose") and "create" in args:
            project = args[args.index("-p") + 1]
            file = args[args.index("-f") + 1]
            env = kwargs["env"]
            tls = Path(env["MW_TLS"])
            labels = {"com.docker.compose.project": project, "com.docker.compose.service": "proxy",
                      "com.docker.compose.project.config_files": str(file),
                      "io.mywork.installation": REQUEST["install_id"], "com.docker.compose.oneoff": "False"}
            ident = f"{len(self.proxy) + 1:064x}"
            self.proxy[ident] = dict(Config=dict(Labels=labels, Image=vps.PROXY_IMAGE, User="101:101",
                Entrypoint=["/usr/sbin/nginx"], Cmd=["-g", "daemon off;", "-c", "/run/mywork/proxy.conf"]),
                Image="sha256:" + "c"*64, HostConfig=dict(NetworkMode="host", ReadonlyRootfs=True,
                SecurityOpt=["no-new-privileges:true"], CapDrop=["ALL"], RestartPolicy={"Name": "no"}),
                Mounts=[dict(Type="bind", Source=str(tls / name), Destination="/run/mywork/" + name, RW=False)
                        for name in ("chain.crt", "server.key", "proxy.conf")])
        if args[:2] == ("docker", "ps"):
            if "--filter" in args:
                return "\n".join(ident for ident, data in self.proxy.items()
                    if args[-1].endswith("=" + data["Config"]["Labels"]["com.docker.compose.project"])).encode()
            return "\n".join(json.dumps(dict(ID=ident, State="running" if ident in self.running else "exited",
                Names=data["Config"]["Labels"]["com.docker.compose.project"] + "-proxy-1", Ports=""))
                for ident, data in self.proxy.items()).encode()
        if args[:3] == ("docker", "container", "inspect"):
            ident = args[-1]
            return json.dumps(dict(self.proxy[ident], State=dict(Running=ident in self.running))).encode()
        if args[:2] == ("docker", "start"):
            self.running.add(args[-1])
        if args[:2] == ("docker", "stop"):
            self.running.discard(args[-1])
        if args[:2] == ("docker", "rm"):
            self.proxy.pop(args[-1])
        return b""

    def action(self, action, **data):
        body = dict(install_id=REQUEST["install_id"], operation_id=vps.secrets.token_hex(16))
        if action != "diagnose":
            result = self.op.status()["https"]
            body.update(ENDPOINT, revision=result["revision"])
            if action == "publish":
                body.update(mode="new", ca_sha256=CA)
            else:
                body.update(publication_id=result["publication_id"])
        (self.inbox / "request.json").write_text(json.dumps({**body, **data}))
        self.op.execute(action)
        return self.op.status()["https"]

    def certificates(self):
        for name in ("ca.crt", "server.crt"):
            (self.inbox / name).write_bytes(b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----")
        (self.inbox / "server.key").write_bytes(b"synthetic-key")

    def publish(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        return self.action("publish")

    def test_https_now_is_measured_after_diagnosis_without_changing_revision(self):
        self.publish()
        revision = self.action("diagnose")["revision"]
        for now in (1700000100, 1700000200):
            with patch.object(vps.time, "time", return_value=now):
                result = self.op.status()["https"]
            self.assertEqual(result["now"], now)
            self.assertEqual(result["revision"], revision)
        self.assertNotIn("now", self.op.reply["https"])

    def test_proxy_queries_only_the_settings_used_for_ownership(self):
        self.publish()
        formats = [c.args[4] for c in self.run.call_args_list
                   if c.args[:3] == ("docker", "container", "inspect") and c.args[-1] in self.proxy]
        self.assertTrue(formats)
        for template in formats:
            self.assertIn(".Config.Entrypoint", template)
            self.assertIn(".HostConfig.SecurityOpt", template)
            self.assertNotIn("{{json .}}", template)
            self.assertNotIn(".Env", template)

    def test_publish_isolated_and_diagnose_does_not_change_anything(self):
        result = self.publish()
        self.assertEqual(result["status"], "pending")
        self.assertEqual(result["local"], "ok")
        self.assertEqual(result["rule"], "available")
        self.assertEqual(self.ufw, UFW)
        self.assertFalse(any(c.args[0] == "apt-get" or "nginx.service" in c.args for c in self.run.call_args_list))
        self.assertEqual(len(self.running), 1)
        config = (self.root / self.op.state["tls"] / "proxy.conf").read_text()
        self.assertIn("listen 192.168.10.15:8443 ssl default_server;", config)
        self.assertIn("allow 192.168.10.0/24;", config)
        self.assertIn("deny all;", config)
        self.assertIn("203.0.113.11:8443", config)
        previous = (self.root / "status.json").read_bytes()
        self.assertNotIn("state", json.loads(previous))  # Скрипт 0.2.2 не может управлять этой схемой.
        self.run.reset_mock()
        self.assertEqual(result["revision"], self.action("diagnose")["revision"])
        self.assertEqual((self.root / "status.json").read_bytes(), previous)
        for call in self.run.call_args_list:
            self.assertNotIn(call.args[1], ("pull", "start", "stop", "allow", "delete", "enable", "disable"))
        self.assertEqual(self.action("confirm_https")["status"], "confirmed")
        with self.assertRaises(vps.Failure):
            self.action("cancel_https")
        self.assertTrue(self.running)

    def test_ufw_rule_only_after_separate_consent_and_can_be_reversed(self):
        pending = self.publish()
        self.assertEqual(self.action("allow_https")["rule"], "owned")
        self.op.execute("allow_https")  # Потеря ответа.
        rules = [c.args for c in self.run.call_args_list if c.args[:2] == ("ufw", "allow")]
        self.assertEqual(len(rules), 1)
        rule = rules[0]
        self.assertNotIn("0.0.0.0/0", rule)
        self.assertEqual(rule[2:-1], ("in", "proto", "tcp", "from", SOURCE, "to", BIND,
                                      "port", "8443", "comment"))
        self.assertIn(REQUEST["install_id"], rule[-1])
        self.assertNotEqual(pending["revision"], self.op.status()["https"]["revision"])
        self.assertEqual(self.action("cancel_https")["status"], "off")
        self.assertFalse(self.op.status()["public"] or self.running)
        self.assertEqual(self.ufw, UFW)

    def test_ufw_inserts_its_ipv4_rule_before_existing_ipv6_rules(self):
        self.publish()
        tail = "22/tcp (v6)                ALLOW IN    Anywhere (v6)\n"
        self.ufw += tail
        self.action("diagnose")
        def ordered_ufw(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args[:2] == ("ufw", "allow"):
                self.ufw = self.ufw.replace(tail, "") + tail
            if args[0] == "ufw" and "delete" in args:
                self.ufw += tail
            return output
        self.run.side_effect = ordered_ufw
        self.assertEqual(self.action("allow_https")["rule"], "owned")
        self.action("cancel_https")
        self.assertEqual(self.ufw, UFW + tail)

    def test_inactive_or_unavailable_firewall_never_creates_a_rule(self):
        self.publish()
        for status in ("inactive", "missing", "denied", "unknown"):
            self.op.preflight.side_effect = lambda: self.op.reply.update(inspection={
                **APPROVAL, "services_status": "checked", "ufw": status, "addresses_known": True,
                "addresses": [dict(address=BIND, network=SOURCE)]})
            self.assertEqual(self.action("diagnose")["rule"], status)
            with self.assertRaises(vps.Failure):
                self.action("allow_https")
        self.assertEqual(self.ufw, UFW)

    def test_existing_or_denied_rules_are_never_changed(self):
        self.publish()
        for line, outcome in ((RULE, "existing"), (RULE.replace("ALLOW", "DENY"), "conflict"),
                              ("Anywhere                  REJECT IN   Anywhere", "conflict")):
            before = self.ufw = UFW + line + "  # other\n"
            self.assertEqual(self.action("diagnose")["rule"], outcome)
            with self.assertRaises(vps.Failure):
                self.action("allow_https")
            self.assertEqual(self.ufw, before)
        self.action("diagnose")
        self.action("cancel_https")
        self.assertEqual(self.ufw, before)

    def test_elsewhere_allowed_and_port_specific_ssh_rules(self):
        self.publish()
        for line, outcome in (
            ("10.0.2.15 22/tcp on enp0s2 ALLOW IN    10.0.2.0/24   # fixture ssh", "available"),
            ("22/tcp (OpenSSH)           ALLOW IN    Anywhere", "available"),
            ("22/tcp on enp0s2           DENY IN     Anywhere", "available"),
            ("8443/tcp on enp0s2         ALLOW IN    Anywhere", "conflict"),
            ("8443/tcp                   ALLOW IN    10.0.2.0/24", "conflict"),
            ("8443/tcp                   ALLOW IN    Anywhere", "existing"),
            ("192.168.10.15 8443/tcp     ALLOW IN    192.168.0.0/16", "existing"),
            ("192.168.10.21 8443/tcp     ALLOW IN    Anywhere", "conflict"),
            ("Anywhere                   ALLOW IN    192.168.10.22", "conflict"),
            ("Anywhere                   ALLOW IN    Anywhere", "existing"),
            ("8443/udp on enp0s2         DENY IN     Anywhere", "available"),
        ):
            with self.subTest(line=line):
                self.ufw = UFW + line + "\n"
                self.assertEqual(self.action("diagnose")["rule"], outcome)

    def test_changed_ufw_rule_is_not_deleted(self):
        self.publish()
        self.action("allow_https")
        changed = self.ufw = self.ufw.replace(SOURCE, "192.168.0.0/16")
        self.assertEqual(self.action("diagnose")["rule"], "changed")
        with self.assertRaises(vps.Failure):
            self.action("cancel_https")
        self.assertEqual(self.ufw, changed)
        self.assertEqual(self.op.status()["https"]["rollback"], "failed")
        self.assertFalse(self.op.status()["public"])
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["https"]["rollback_issue"]["code"], "changed")
        self.op.check_database.return_value = None
        self.op.execute("check")
        self.assertEqual(self.op.status()["https"]["rollback"], "failed")

    def test_changed_firewall_after_review_blocks_rule(self):
        self.publish()
        self.ufw += RULE + "\n"
        with self.assertRaises(vps.Failure):
            self.action("allow_https")
        self.assertFalse(any(c.args[:2] == ("ufw", "allow") for c in self.run.call_args_list))

    def test_request_cannot_widen_access_or_substitute_an_address(self):
        self.host()
        for field in [dict(source="192.168.10.4/24"), dict(source="::/0"), dict(bind="192.168.10.27"),
                      dict(ip="127.0.0.1"), dict(https_port=443), dict(command="rm"),
                      dict(mode="migrate"), dict(revision="f"*64), dict(source=SOURCE + "\nallow all;")]:
            with self.subTest(field=field):
                self.action("diagnose")
                self.certificates()
                with self.assertRaises(vps.Failure):
                    self.action("publish", **field)
                self.assertFalse(self.running or self.proxy)
        self.certificates()
        self.action("diagnose")
        self.action("publish")
        for field in [dict(source="0.0.0.0/0"), dict(bind=IP), dict(https_port=18443),
                      dict(publication_id="0"*32)]:
            with self.subTest(field=field):
                self.action("diagnose")
                with self.assertRaises(vps.Failure):
                    self.action("allow_https", **field)
                self.assertEqual(self.ufw, UFW)

    def test_foreign_mount_blocks_proxy_change(self):
        self.publish()
        self.proxy[next(iter(self.running))]["Mounts"][0]["Source"] = "/foreign"
        with self.assertRaises(vps.Failure):
            self.action("cancel_https")
        self.assertTrue(self.running)

    def test_docker_can_occupy_https_port_after_inspection_without_a_host_socket(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        def late_container(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args[:2] == ("docker", "ps") and "--filter" not in args and self.proxy:
                return output + (b'\n{"ID":"other","Names":"site","State":"running",'
                                 b'"Ports":"0.0.0.0:8443->443/tcp"}')
            return output
        self.run.side_effect = late_container
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.action("publish")
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["issue"]["resource"], "https")
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))

    def test_paused_marker_does_not_replace_a_fresh_listener_check(self):
        self.publish()
        self.op.save(https_paused=True)
        # Предыдущий процесс успел запустить контейнер до записи результата.
        self.op.https.pause()
        self.assertFalse(self.running)

    def test_activation_retry_never_updates_server_behind_active_proxy(self):
        self.publish()
        self.action("confirm_https")
        def guarded_compose(*args, **kwargs):
            if "up" in args and "server" in args:
                self.assertFalse(self.running)
            return b""
        self.op.compose.side_effect = guarded_compose
        self.op.activate()
        self.assertEqual(len(self.running), 1)

    def test_renewal_preserves_approved_endpoint_and_certificate_authority(self):
        self.publish()
        self.action("confirm_https")
        current = self.op.state["tls"]
        for change in (dict(source="0.0.0.0/0"), dict(ca_sha256="e"*64), dict(ip="203.0.113.10")):
            self.certificates()
            self.action("diagnose")
            with self.assertRaises(vps.Failure):
                self.action("publish", mode="renew", **change)
            self.assertEqual(self.op.state["tls"], current)
        self.action("diagnose")
        self.certificates()
        self.assertEqual(self.action("publish", mode="renew")["status"], "confirmed")
        self.assertNotEqual(self.op.state["tls"], current)
        self.assertEqual(len(self.running), 1)

    def test_existing_legacy_proxy_renews_without_a_container_or_firewall_change(self):
        self.host()
        folder = self.legacy_host()
        previous = (folder / "proxy.conf").read_text()
        self.assertIsNone(self.action("diagnose")["publication_id"])
        self.certificates()
        self.op.verify_https.side_effect = [None, vps.Failure("proxy"), None, None]
        with patch.object(vps.time, "sleep"):
            result = self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0",
                                 operation_id="a"*32)
        self.assertEqual(result["proxy"], "legacy")
        self.assertEqual(result["publication_id"], "a"*32)
        self.assertNotEqual(self.op.state["tls"], folder.name)
        self.assertEqual((folder / "proxy.conf").read_text(), previous)
        self.assertEqual(self.ufw, UFW)
        self.assertFalse(self.proxy or self.enabled)

    def test_legacy_renewal_after_expired_resume_allows_next_backup_and_return(self):
        self.host()
        expired = self.legacy_host()
        vps.Operation.schedule(self.op)
        copies = []

        def verify(ip, ca, *args):
            if ca.parent == expired:
                raise vps.Failure("certificate", vps.issue("certificate", "expired", IP))

        def compose(*args, **kwargs):
            if "ps" in args:
                return b"server\n"
            if "pg-backup" in args:
                self.assertFalse(self.legacy)
                path = self.root / "backups" / f"pg-{len(copies):032x}"
                path.mkdir()
                (path / "mywork-postgres.json").write_text("{}")
                (path / "mywork.dump").write_bytes(b"dump")
                (path / "attachments").mkdir()
                copies.append(path.name)
            return b""

        def command(*args, **kwargs):
            if args[0] == "du":
                return b"1024\tdata"
            return self.command(*args, **kwargs)

        self.run.side_effect = command
        self.op.verify_https.side_effect = verify
        self.op.compose.side_effect = compose
        with self.assertRaisesRegex(vps.Failure, "certificate"):
            self.op.execute("backup")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertFalse(self.op.state["https_paused"])
        self.assertEqual(self.op.status()["issue"]["code"], "expired")
        self.assertEqual(self.action("diagnose")["issue"]["code"], "expired")
        self.certificates()
        renewed = self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0")
        self.assertEqual(renewed["local"], "ok")
        self.new_process()
        self.backend()
        self.op.verify_https.side_effect = verify
        self.op.compose.side_effect = compose
        self.request()
        self.op.execute("backup")
        self.assertEqual(len(copies), 2)
        self.assertEqual([item["name"] for item in self.op.state["backup_history"]], copies)
        self.assertTrue(self.legacy)
        self.assertFalse(self.op.state["https_paused"])
        self.assertIn("nginx.service", self.op.archive_units())

    def test_expired_legacy_leaf_allows_renewal_but_never_migration(self):
        self.host()
        folder = self.legacy_host()
        def verify(ip, ca, *args):
            if ca.parent == folder:
                raise vps.Failure("certificate", vps.issue("certificate", "expired", IP))
        self.op.verify_https.side_effect = verify
        self.assertEqual(self.action("diagnose")["local"], "failed")
        with self.assertRaises(vps.Failure):
            self.action("publish", mode="migrate")
        self.assertEqual(self.op.status()["issue"]["code"], "expired")
        self.action("diagnose")
        self.certificates()
        self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0", operation_id="a"*32)
        # Ответ потерян. Новый процесс только проверяет результат продления.
        saved = (self.root / "status.json").read_bytes()
        self.new_process()
        self.backend()
        self.op.verify_https.side_effect = verify
        result = self.action("diagnose", operation_id="b"*32)
        self.assertEqual((self.root / "status.json").read_bytes(), saved)
        self.assertEqual(result["publication_id"], "a"*32)
        self.assertEqual((result["local"], result["proxy"], result["ca_sha256"]), ("ok", "legacy", CA))
        self.assertTrue(self.legacy)
        self.assertFalse(self.proxy)

    def test_legacy_renewal_rechecks_configuration_after_the_new_leaf_is_served(self):
        self.host()
        folder = self.legacy_host()
        self.action("diagnose")
        self.certificates()

        def replace_config(ip, ca, *args):
            if ca.parent != folder:
                (self.root / "proxy.conf").write_bytes(b"foreign")

        self.op.verify_https.side_effect = replace_config
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0")
        self.new_process()
        self.assertEqual(self.op.state["tls"], folder.name)
        self.assertIsNone(self.op.status()["https"]["publication_id"])
        self.assertEqual((self.root / "proxy.conf").read_bytes(), b"foreign")

    def test_failed_legacy_renewal_restores_original_configuration_after_reload(self):
        self.host()
        folder = self.legacy_host(api_port=18087)
        previous = (folder / "proxy.conf").read_bytes()
        self.op.save(publication_id="c"*32)
        self.action("diagnose")
        self.certificates()
        def verify(ip, ca, *args):
            if ca.parent != folder:
                raise vps.Failure("proxy", vps.issue("https_local", "leaf", "https"))
        self.op.verify_https.side_effect = verify
        with patch.object(vps.time, "sleep"), self.assertRaisesRegex(vps.Failure, "proxy"):
            self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0")
        self.new_process()
        self.backend()
        result = self.action("diagnose")
        self.assertEqual(result["publication_id"], "c"*32)
        self.assertEqual((result["local"], result["rollback"], result["issue"]["code"]), ("ok", "ok", "leaf"))
        self.assertEqual((self.root / "proxy.conf").read_bytes(), previous)
        self.assertEqual(self.op.state["tls"], folder.name)
        self.assertTrue(self.legacy)
        self.assertFalse(self.proxy)

    def test_legacy_renewal_and_failing_rollback_reload_have_distinct_issues(self):
        self.host()
        folder = self.legacy_host()
        self.action("diagnose")
        self.certificates()
        reloads = 0
        def verify(ip, ca, *args):
            if ca.parent != folder:
                raise vps.Failure("proxy", vps.issue("https_local", "leaf", "https"))
        def fail_second_reload(*args, **kwargs):
            nonlocal reloads
            if args[:2] == ("systemctl", "reload"):
                reloads += 1
                if reloads == 2:
                    raise vps.Failure("proxy")
            return self.command(*args, **kwargs)
        self.op.verify_https.side_effect = verify
        self.run.side_effect = fail_second_reload
        with patch.object(vps.time, "sleep"), self.assertRaises(vps.Failure):
            self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0")
        self.assertEqual(reloads, 2)
        self.assertEqual(self.op.status()["issue"]["code"], "leaf")
        self.new_process()
        result = self.op.status()["https"]
        self.assertIsNone(result["publication_id"])
        self.assertEqual(result["issue"]["code"], "leaf")
        self.assertEqual(result["rollback"], "failed")
        self.assertEqual(result["rollback_issue"]["code"], "reload")

    def test_proxy_ownership_failure_during_rollback_does_not_repeat_the_tcp_issue(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        def changed_owner(*args):
            self.proxy[next(iter(self.running))]["Mounts"][0]["Source"] = "/foreign"
            raise vps.Failure("proxy", vps.issue("https_local", "tcp", BIND))
        self.op.verify_https.side_effect = changed_owner
        with patch.object(vps.time, "sleep"), self.assertRaises(vps.Failure):
            self.action("publish")
        self.assertTrue(self.running)
        self.assertEqual(self.op.status()["issue"]["code"], "tcp")
        self.new_process()
        result = self.op.status()["https"]
        self.assertEqual(result["issue"]["code"], "tcp")
        self.assertEqual(result["rollback"], "failed")
        self.assertEqual(result["rollback_issue"]["code"], "modified")

    def test_local_tls_probe_rejects_old_leaf_before_sending_http(self):
        self.op.execute("install")
        folder = self.root / ("tls-" + "0"*24)
        folder.mkdir()
        pem = b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n"
        (folder / "chain.crt").write_bytes(pem + pem)
        with patch.object(vps.ssl, "SSLContext") as context, patch.object(vps.socket, "create_connection"):
            tls = context.return_value.wrap_socket.return_value.__enter__.return_value
            tls.getpeercert.return_value = b"previous-leaf"
            body = json.dumps(dict(vps_id=REQUEST["install_id"])).encode()
            tls.makefile.return_value = io.BytesIO(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n" + body)
            with self.assertRaisesRegex(vps.Failure, "proxy") as error:
                self.op.verify_https(IP, folder / "ca.crt", BIND, 18443)
            self.assertEqual(error.exception.cause["code"], "leaf")
            tls.sendall.assert_not_called()

    def test_failure_to_pull_identifies_stage_and_preserves_ssh(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        def fail_pull(*args, **kw):
            if args[:2] == ("docker", "pull"):
                raise vps.Failure("proxy")
            return self.command(*args, **kw)
        self.run.side_effect = fail_pull
        with self.assertRaises(vps.Failure):
            self.action("publish")
        self.assertEqual(self.op.status()["issue"]["code"], "pull")
        self.assertFalse(self.running or self.op.state["public"])

    def legacy_host(self, api_port=8080):
        self.legacy = True
        self.legacy_enabled = True
        tls = self.root / ("tls-" + "0"*24)
        tls.mkdir()
        self.certificates()
        for name in ("ca.crt", "server.key"):
            (self.inbox / name).rename(tls / name)
        (tls / "chain.crt").write_bytes((self.inbox / "server.crt").read_bytes())
        override = self.units / "nginx.service.d/mywork.conf"
        override.parent.mkdir()
        override.write_bytes(self.op.nginx_override())
        config = (DEPLOY / "tests/legacy-proxy.conf").read_text().replace("@IP@", IP)
        config = config.replace("@TLS@", str(tls)).replace("@PORT@", "8443").replace("@API_PORT@", str(api_port))
        (tls / "proxy.conf").write_text(config)
        (self.root / "proxy.conf").write_text(config)
        self.op.save(public=True, tls=tls.name, ca=CA, ip=IP, api_port=api_port, step="ready")
        self.backend()
        return tls

    def migrate(self, command=None, api_port=8080):
        self.host()
        if command:
            self.run.side_effect = command
        self.legacy_host(api_port)
        name = "pg-" + "1"*32
        backup = self.root / "backups" / name
        backup.mkdir()
        (backup / "attachments").mkdir()
        (backup / "mywork.dump").write_bytes(b"dump")
        (backup / "mywork-postgres.json").write_bytes(b"{}")
        self.op.save(last_backup=dict(name=name, time=int(vps.time.time())), last_verified_backup=name)
        self.assertTrue(self.action("diagnose")["backup_ready"])
        return self.action("publish", mode="migrate")

    def test_cancel_after_restart_restores_original_nginx_and_verified_endpoint(self):
        self.migrate(api_port=18087)
        self.new_process()
        self.backend()
        self.action("diagnose")
        result = self.action("cancel_https")
        self.assertEqual((result["proxy"], result["local"], result["rollback"]), ("legacy", "ok", "ok"))
        self.assertTrue(self.legacy)
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["api_port"], 18087)

    def test_changed_legacy_template_prevents_unsafe_restore(self):
        pending = self.migrate(api_port=18087)
        self.new_process()
        self.backend()
        self.op.inbox = self.op.manager
        (self.root / "proxy.conf").write_text("foreign")
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            with self.assertRaises(vps.Failure):
                self.op.execute("rollback")
        self.assertFalse(self.legacy)
        self.assertEqual(self.op.status()["https"]["rollback"], "failed")

    def test_legacy_trust_must_be_verified_before_reenabling_the_service(self):
        pending = self.migrate()
        previous = self.root / self.op.state["transition"]["previous"]["tls"]
        (previous / "ca.crt").write_bytes(b"-----BEGIN CERTIFICATE-----\nY2Jh\n-----END CERTIFICATE-----")
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            with self.assertRaises(vps.Failure):
                self.op.execute("rollback")
        self.assertFalse(self.legacy or self.legacy_enabled)
        self.assertEqual(self.op.status()["https"]["rollback"], "failed")

    def test_timer_retry_with_already_stopped_candidate_recovers_from_switching(self):
        pending = self.migrate(api_port=18087)
        self.op.save(https_status="switching")
        self.running.clear()
        self.new_process()
        self.backend()
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"] + 10):
            self.op.execute("rollback")
        self.assertTrue(self.legacy)
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")
        self.assertIsNone(self.op.state["transition"])
        self.assertFalse(self.proxy)

    def test_stopped_docker_keeps_expired_switch_pending_for_systemd_retry(self):
        pending = self.migrate()
        status = self.root / "status.json"
        original = status.read_bytes()
        def process(args, **kwargs):
            self.assertEqual(args[:2], ("systemctl", "show"))
            self.assertEqual(args[-1], "docker.service")
            return subprocess.CompletedProcess(args, 0, stdout=STOPPED_DOCKER)
        for action in ("boot", "rollback"):
            op = vps.Operation(self.root, self.op.manager)
            with self.subTest(action=action), patch.object(vps.time, "time", return_value=pending["deadline"]), \
                    patch.object(vps, "run", real_run), patch.object(vps.subprocess, "run", process):
                with self.assertRaises(vps.Failure):
                    op.execute(action)
                self.assertEqual(op.status()["issue"]["code"], "stopped")
                self.assertEqual(status.read_bytes(), original)

    def test_unconfirmed_migration_rolls_back_autonomously(self):
        pending = self.migrate(api_port=18087)
        self.assertFalse(self.legacy)
        self.assertTrue(self.running)
        timer = next(self.units.glob("*rollback*.timer"))
        self.assertIn("Persistent=true", timer.read_text())
        self.assertIn(timer.name, self.enabled)
        self.assertIn(pending["deadline"] - int(vps.time.time()), (299, 300))
        self.assertTrue(any("127.0.0.1" in str(c) for c in self.op.verify_https.call_args_list))
        # У таймера свой процесс. Вложенная запись previous хранит только маршрут HTTPS.
        saved = json.loads((self.root / "status.json").read_bytes())
        self.assertEqual(saved["transition"]["previous"]["proxy"], "legacy")
        self.assertEqual(saved["api_port"], 18087)
        self.new_process()
        self.backend()
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            self.op.execute("rollback")
        self.assertTrue(self.legacy)
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")
        self.op.inbox = self.inbox
        with self.assertRaises(vps.Failure):
            self.action("confirm_https", publication_id=pending["publication_id"], revision=pending["revision"])
        self.assertTrue(self.legacy)

    def test_confirmation_is_bound_to_attempt_and_cannot_be_replayed(self):
        pending = self.migrate()
        with self.assertRaises(vps.Failure):
            self.action("confirm_https", publication_id="1"*32)
        self.action("diagnose")
        self.action("confirm_https")
        self.op.execute("confirm_https")
        self.assertEqual(self.op.status()["https"]["status"], "confirmed")
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"] + 1):
            self.op.execute("rollback")
        self.assertFalse(self.legacy)
        self.assertTrue(self.running)

    def test_autonomous_restore_enables_active_but_disabled_legacy_service(self):
        pending = self.migrate()
        self.running.clear()
        self.legacy, self.legacy_enabled = True, False
        self.op.inbox = self.op.manager
        self.run.reset_mock()
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            self.op.execute("rollback")
        self.assertTrue(self.legacy and self.legacy_enabled)
        commands = [c.args for c in self.run.call_args_list if c.args[-1] == "nginx.service" and c.args[1] != "show"]
        self.assertEqual(commands, [("systemctl", "enable", "nginx.service")])

    def test_autonomous_restore_starts_inactive_but_enabled_legacy_service(self):
        pending = self.migrate()
        self.legacy, self.legacy_enabled = False, True
        self.op.inbox = self.op.manager
        self.run.reset_mock()
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            self.op.execute("rollback")
        self.assertTrue(self.legacy and self.legacy_enabled)
        commands = [c.args for c in self.run.call_args_list if c.args[-1] == "nginx.service" and c.args[1] != "show"]
        self.assertEqual(commands, [("systemctl", "start", "nginx.service")])

    def test_repeated_timer_recovers_after_enable_completed_but_start_failed(self):
        pending = self.migrate()
        def fail_start(*args, **kwargs):
            if args == ("systemctl", "start", "nginx.service"):
                raise vps.Failure("proxy")
            return self.command(*args, **kwargs)
        self.op.inbox = self.op.manager
        self.run.side_effect = fail_start
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            with self.assertRaises(vps.Failure):
                self.op.execute("rollback")
        self.assertFalse(self.legacy)
        self.assertTrue(self.legacy_enabled)
        self.run.side_effect = self.command
        self.new_process()
        self.backend()
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"] + 10):
            self.op.execute("rollback")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")

    def test_expired_confirmation_restores_legacy_proxy(self):
        pending = self.migrate()
        with patch.object(vps.time, "time", return_value=pending["deadline"] + 1):
            with self.assertRaises(vps.Failure):
                self.action("confirm_https")
        self.assertTrue(self.legacy)
        self.assertFalse(self.running)

    def test_no_firewall_widening_when_review_crosses_deadline(self):
        pending = self.migrate()
        now = pending["deadline"] - 1
        def delayed(*args):
            nonlocal now
            now = pending["deadline"] + 1
        self.op.verify_https.side_effect = delayed
        with patch.object(vps.time, "time", side_effect=lambda: now):
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.action("allow_https")
        self.assertTrue(self.legacy)
        self.assertFalse(any(c.args[:2] == ("ufw", "allow") for c in self.run.call_args_list))

    def test_expiry_during_final_firewall_read_rolls_back_without_adding_a_rule(self):
        pending = self.migrate()
        now = pending["deadline"] - 1
        reads = 0
        def delayed(*args, **kwargs):
            nonlocal now, reads
            result = self.command(*args, **kwargs)
            if args[:3] == ("ufw", "status", "verbose"):
                reads += 1
                if reads == 2:
                    now = pending["deadline"]
            return result
        self.run.side_effect = delayed
        with patch.object(vps.time, "time", side_effect=lambda: now):
            with self.assertRaisesRegex(vps.Failure, "identity"):
                self.action("allow_https")
        self.assertGreaterEqual(reads, 2)
        self.assertFalse(any(c.args[:2] == ("ufw", "allow") for c in self.run.call_args_list))
        self.assertTrue(self.legacy)
        self.assertEqual(self.op.status()["issue"]["code"], "expired")
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")

    def test_expired_migration_keeps_changed_firewall_but_restores_old_service(self):
        pending = self.migrate()
        self.action("allow_https")
        altered = self.ufw = self.ufw.replace(SOURCE, "192.168.10.0/23")
        self.op.inbox = self.op.manager
        with patch.object(vps.time, "time", return_value=pending["deadline"]):
            with self.assertRaises(vps.Failure):
                self.op.execute("rollback")
        self.assertTrue(self.legacy)
        self.assertFalse(self.running)
        self.assertEqual(self.ufw, altered)
        report = self.op.status()["https"]
        self.assertEqual(report["proxy"], "legacy")
        self.assertEqual(report["issue"]["code"], "expired")
        self.assertEqual(report["rollback_issue"]["code"], "changed")
        self.assertEqual(report["rollback"], "failed")

    def test_interrupt_before_switch_is_acknowledged_is_recovered_by_the_timer(self):
        def disconnected(*args, **kwargs):
            result = self.command(*args, **kwargs)
            if args[:2] == ("systemctl", "disable") and args[-1] == "nginx.service":
                raise KeyboardInterrupt
            return result
        with self.assertRaises(KeyboardInterrupt):
            self.migrate(disconnected)
        self.assertFalse(self.legacy or self.running)
        self.run.side_effect = self.command
        self.op.inbox = self.op.manager
        self.op.execute("status")
        deadline = self.op.status()["https"]["deadline"]
        with patch.object(vps.time, "time", return_value=deadline + 1):
            self.op.execute("rollback")
        self.assertTrue(self.legacy)
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")

    def test_boot_cancels_interrupted_unverified_new_publication(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        self.op.verify_https.side_effect = KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            self.action("publish")
        self.assertTrue(self.running)
        self.op.inbox = self.op.manager
        self.op.execute("boot")
        self.assertFalse(self.running)
        self.assertEqual(self.op.status()["https"]["status"], "off")
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")
        self.assertFalse(any(c.args[:3] == ("systemctl", "disable", "--now")
                             and c.args[-1] == self.op.https.boot for c in self.run.call_args_list))

    def test_repeated_publication_reuses_one_result_after_answer_was_lost(self):
        result = self.publish()
        container = set(self.running)
        before = (self.root / "status.json").read_bytes()
        self.op.execute("publish")
        self.assertEqual(self.op.status()["https"], result)
        self.assertEqual(self.running, container)
        self.assertEqual((self.root / "status.json").read_bytes(), before)

    def test_server_boot_rechecks_backend_before_starting_any_proxy(self):
        self.publish()
        self.action("confirm_https")
        self.op.inbox = self.op.manager
        self.running.clear()
        self.op.inspect_container.return_value[1]["State"]["Running"] = False
        with self.assertRaises(vps.Failure):
            self.op.execute("boot")
        self.assertFalse(self.running)
        self.op.inspect_container.return_value[1]["State"]["Running"] = True
        self.op.execute("boot")
        self.assertEqual(len(self.running), 1)

    def test_opening_ssh_without_a_publication_change_keeps_stopped_proxy_stopped(self):
        self.publish()
        self.action("confirm_https")
        self.running.clear()
        self.op.execute("start")
        self.assertFalse(self.running)

    def backup_compose(self, *args, **kwargs):
        if "ps" in args:
            return b"server\n"
        if "stop" in args or "pg-backup" in args:
            self.assertFalse(self.running or self.legacy)
        if "pg-backup" in args:
            path = self.root / "backups" / ("pg-" + "0"*32)
            path.mkdir()
            (path / "mywork-postgres.json").write_text("{}")
            (path / "mywork.dump").write_bytes(b"dump")
            (path / "attachments").mkdir()
        return b""

    def interrupt_pause(self, command):
        def disconnected(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args == command:
                raise KeyboardInterrupt
            return output
        self.op.compose.side_effect = self.backup_compose
        self.run.side_effect = disconnected
        with self.assertRaises(KeyboardInterrupt):
            self.op.execute("backup")
        self.assertFalse(self.running or self.legacy)
        self.assertNotIn(("stop", "server"), self.calls())
        self.run.side_effect = self.command
        self.new_process()
        self.backend()
        self.op.execute("start_private")
        self.assertFalse(self.running or self.legacy)

    def test_interrupted_container_pause_is_recovered_by_explicit_start(self):
        self.publish()
        self.action("confirm_https")
        ident, = self.running
        self.interrupt_pause(("docker", "stop", "-t", "10", ident))
        self.op.execute("start")
        self.assertEqual(self.running, {ident})
        self.assertFalse(self.op.state["https_paused"])
        self.assertEqual(self.action("diagnose")["local"], "ok")

    def test_interrupted_legacy_pause_is_recovered_by_explicit_start(self):
        self.host()
        self.legacy_host()
        old = dict(self.op.state)
        for field in ("format", "approval", "project", "files_sha256"):
            old.pop(field)
        (self.root / "status.json").write_text(json.dumps(old))
        self.interrupt_pause(("systemctl", "disable", "--now", "nginx.service"))
        self.op.execute("start")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertFalse(self.op.state["https_paused"])
        self.assertEqual(self.action("diagnose")["local"], "ok")

    def test_backup_and_restart_do_not_reopen_manually_stopped_container(self):
        self.publish()
        self.action("confirm_https")
        self.running.clear()
        self.run.reset_mock()
        self.op.compose.side_effect = self.backup_compose
        self.op.execute("backup")
        self.assertTrue(self.op.state["last_backup"])
        self.assertFalse(self.running or self.op.state.get("https_paused"))
        self.op.execute("restart")
        self.op.execute("start")
        self.assertFalse(self.running or self.op.state.get("https_paused"))
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))

    def test_manually_stopped_legacy_service_is_not_our_pause(self):
        self.host()
        self.legacy_host()
        self.legacy = False
        self.op.compose.side_effect = self.backup_compose
        for enabled in (True, False):
            self.legacy_enabled = enabled
            self.run.reset_mock()
            with self.subTest(enabled=enabled):
                with self.assertRaises(vps.Failure):
                    self.op.execute("backup")
                self.assertEqual(self.op.status()["issue"]["code"], "stopped")
                self.assertNotIn(("stop", "server"), self.calls())
                self.op.execute("start")
                self.assertFalse(self.legacy or self.op.state.get("https_paused"))
                self.assertEqual(self.legacy_enabled, enabled)
                self.assertFalse(any(c.args[-1] == "nginx.service" and c.args[1] != "show"
                                     for c in self.run.call_args_list))

    def test_diagnose_recognizes_stopped_legacy_without_authorizing_publication(self):
        self.host()
        self.legacy_host()
        self.legacy = False
        self.run.reset_mock()
        before = (self.root / "status.json").read_bytes()
        for enabled in (True, False):
            self.legacy_enabled = enabled
            with self.subTest(enabled=enabled):
                view = self.action("diagnose")
                self.assertEqual((view["local"], view["issue"]["stage"], view["issue"]["code"]),
                                 ("failed", "proxy", "stopped"))
                self.assertEqual((self.root / "status.json").read_bytes(), before)
                self.assertEqual(self.legacy_enabled, enabled)
        self.op.verify_https.assert_not_called()
        for mode in ("new", "renew", "migrate"):
            self.action("diagnose")
            with self.assertRaisesRegex(vps.Failure, "proxy"):
                self.action("publish", mode=mode, bind="0.0.0.0", source="0.0.0.0/0")
            self.assertEqual(self.op.status()["issue"]["code"], "stopped")
        self.assertFalse(self.proxy or self.legacy or self.legacy_enabled or self.op.state.get("https_paused"))
        self.assertFalse(any(c.args[-1] == "nginx.service" and c.args[1] != "show"
                             for c in self.run.call_args_list))

    def test_legacy_diagnose_does_not_hide_ownership_conflicts_behind_stopped(self):
        self.host()
        folder = self.legacy_host()
        self.legacy = False
        before = (self.root / "status.json").read_bytes()
        for fault in ("pid", "listener", "dnat", "config", "key", "ca"):
            with self.subTest(fault=fault):
                def changed(*args, **kwargs):
                    output = self.command(*args, **kwargs)
                    if fault == "pid" and args[-1] == "nginx.service":
                        return output.replace(b"MainPID=0", b"MainPID=201")
                    if fault == "dnat" and args[:2] == ("docker", "ps"):
                        return b'{"ID":"other","Names":"site","State":"running","Ports":"0.0.0.0:8443->443/tcp"}'
                    if fault == "key" and args[:2] == ("openssl", "pkey"):
                        return b"different-public-key"
                    return output
                self.run.side_effect = changed
                self.port_free.side_effect = lambda port, **kwargs: fault != "listener" or port != 8443
                path = folder / ("proxy.conf" if fault == "config" else "ca.crt")
                original = path.read_bytes()
                if fault in ("config", "ca"):
                    path.write_bytes(b"foreign")
                try:
                    with self.assertRaises(vps.Failure):
                        self.action("diagnose")
                finally:
                    path.write_bytes(original)
                self.assertNotEqual(self.op.status()["issue"]["code"], "stopped")
                self.assertEqual((self.root / "status.json").read_bytes(), before)
                self.assertFalse(self.legacy)

    def test_external_container_stop_during_pause_write_is_not_claimed(self):
        self.publish()
        self.action("confirm_https")
        save = self.op.save
        def stop_after_write(**fields):
            save(**fields)
            if fields.get("https_paused"):
                self.running.clear()
        self.op.save = stop_after_write
        with self.assertRaises(vps.Failure):
            self.op.execute("restart")
        self.new_process()
        self.backend()
        self.op.execute("start")
        self.assertFalse(self.running or self.op.state.get("https_paused"))

    def test_legacy_unit_replaced_during_pause_write_is_not_disabled(self):
        self.host()
        self.legacy_host()
        save = self.op.save
        def replace_after_write(**fields):
            save(**fields)
            if fields.get("https_paused"):
                (self.units / "nginx.service.d/mywork.conf").write_bytes(b"foreign")
        self.op.save = replace_after_write
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("restart")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertFalse(self.op.state.get("https_paused"))
        self.assertNotIn(("restart", "server"), self.calls())

    def test_disabled_boot_unit_does_not_authorize_pause_or_recovery(self):
        self.publish()
        self.action("confirm_https")
        self.enabled.discard(self.op.https.boot)
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("restart")
        self.assertTrue(self.running)
        self.assertFalse(self.op.state.get("https_paused"))
        self.running.clear()
        self.op.inbox = self.op.manager
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("boot")
        self.assertFalse(self.running)

    def test_restart_reconciles_partial_legacy_pause_before_stopping_http(self):
        self.host()
        self.legacy_host()
        for running, enabled in ((True, False), (False, True), (True, True), (False, False)):
            with self.subTest(running=running, enabled=enabled):
                self.op.save(https_paused=True)
                self.legacy, self.legacy_enabled = running, enabled
                self.new_process()
                self.backend()
                def guarded(*args, **kwargs):
                    if "restart" in args:
                        self.assertFalse(self.legacy or self.legacy_enabled)
                    return b""
                self.op.compose.side_effect = guarded
                self.op.execute("restart")
                self.assertIn(("restart", "server"), self.calls())
                self.assertTrue(self.legacy and self.legacy_enabled)
                self.assertFalse(self.op.state["https_paused"])

    def test_changed_authority_blocks_container_resume_and_boot(self):
        self.publish()
        self.action("confirm_https")
        self.op.https.pause()
        (self.root / self.op.state["tls"] / "ca.crt").write_bytes(
            b"-----BEGIN CERTIFICATE-----\nY2Jh\n-----END CERTIFICATE-----")
        self.run.reset_mock()
        for action in ("start", "boot"):
            self.new_process()
            self.backend()
            if action == "boot":
                self.op.inbox = self.op.manager
            with self.subTest(action=action):
                with self.assertRaisesRegex(vps.Failure, "certificate"):
                    self.op.execute(action)
                self.assertTrue(self.op.state["https_paused"])
                self.assertFalse(self.running)
                self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))

    def test_legacy_pair_is_verified_before_first_pause_and_recovery_without_digest(self):
        self.host()
        folder = self.legacy_host()
        for paused in (False, True):
            for fault in ("key", "signature", "ip"):
                with self.subTest(paused=paused, fault=fault):
                    self.legacy = self.legacy_enabled = not paused
                    self.op.save(https_paused=paused)
                    self.new_process()
                    self.backend()
                    self.run.reset_mock()
                    path = folder / ("server.key" if fault == "key" else "chain.crt")
                    previous = path.read_bytes()
                    path.write_bytes(b"replaced")
                    def changed(*args, **kwargs):
                        if args[:2] == ("openssl", "pkey") and path == args[args.index("-in") + 1]:
                            return b"foreign-public-key"
                        if args[:2] == ("openssl", "verify") and args[-1] == path:
                            if fault == "signature" and args[args.index("-CAfile") + 1] == folder / "ca.crt":
                                raise vps.Failure("certificate")
                            if fault == "ip" and args[args.index("-verify_ip") + 1] == IP:
                                raise vps.Failure("certificate")
                        return self.command(*args, **kwargs)
                    self.run.side_effect = changed
                    try:
                        with self.assertRaisesRegex(vps.Failure, "certificate"):
                            self.op.execute("start" if paused else "restart")
                    finally:
                        path.write_bytes(previous)
                    self.assertEqual(self.op.state["https_paused"], paused)
                    self.assertFalse(any(c.args[-1] == "nginx.service" and c.args[1] != "show"
                                         for c in self.run.call_args_list))
                    self.assertNotIn(("restart", "server"), self.calls())

    def test_expired_pair_does_not_skip_validity_for_issuance_or_client_tls(self):
        self.host()
        self.legacy_host()
        def expired(*args, **kwargs):
            if args[:2] == ("openssl", "verify") and "-no_check_time" not in args:
                raise vps.Failure("certificate")
            return self.command(*args, **kwargs)
        self.run.side_effect = expired
        self.op.verify_https.side_effect = vps.Failure("certificate", vps.issue("certificate", "expired", IP))
        with self.assertRaises(vps.Failure) as failure:
            self.op.execute("restart")
        self.assertEqual(failure.exception.cause["code"], "expired")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertEqual(self.action("diagnose")["issue"]["code"], "expired")
        self.certificates()
        with self.assertRaisesRegex(vps.Failure, "certificate"):
            self.action("publish", mode="renew", bind="0.0.0.0", source="0.0.0.0/0")
        self.assertFalse(any(c.args[:2] == ("systemctl", "reload") for c in self.run.call_args_list))

    def test_legacy_recovery_rejects_replaced_key_and_chain_before_enabling(self):
        self.host()
        folder = self.legacy_host()
        self.op.https.pause()
        for name in ("server.key", "chain.crt"):
            with self.subTest(name=name):
                path = folder / name
                previous = path.read_bytes()
                path.write_bytes(b"replaced")
                self.new_process()
                self.backend()
                with self.assertRaises(vps.Failure):
                    self.op.execute("start")
                self.assertFalse(self.legacy or self.legacy_enabled)
                self.assertTrue(self.op.state["https_paused"])
                path.write_bytes(previous)
        self.op.execute("start")
        self.assertTrue(self.legacy and self.legacy_enabled)

    def test_neither_an_unowned_pid_nor_a_changed_ca_grants_pause(self):
        self.host()
        folder = self.legacy_host()
        def foreign(*args, **kwargs):
            output = self.command(*args, **kwargs)
            return output.replace(b"pid=301,", b"pid=401,") if args[0] == "ss" else output
        self.run.side_effect = foreign
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("restart")
        self.assertFalse(self.op.state.get("https_paused"))
        self.run.side_effect = self.command
        (folder / "ca.crt").write_bytes(b"-----BEGIN CERTIFICATE-----\nY2Jh\n-----END CERTIFICATE-----")
        with self.assertRaisesRegex(vps.Failure, "certificate"):
            self.op.execute("restart")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertNotIn(("restart", "server"), self.calls())
        self.assertFalse(self.op.state.get("https_paused"))

    def test_residual_https_listener_blocks_http_maintenance_and_legacy_start(self):
        self.host()
        self.legacy_host()
        self.port_free.side_effect = lambda port, **kwargs: port != 8443
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("restart")
        self.assertNotIn(("restart", "server"), self.calls())
        self.assertFalse(self.legacy or self.legacy_enabled)
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("start")
        self.assertFalse(self.legacy or self.legacy_enabled)

    def test_residual_https_listener_blocks_http_stop_even_with_stopped_container(self):
        self.publish()
        self.action("confirm_https")
        self.running.clear()
        self.port_free.side_effect = lambda port, **kwargs: port != 8443
        self.op.compose.side_effect = self.backup_compose
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("backup")
        self.assertNotIn(("stop", "server"), self.calls())
        self.assertFalse(self.running or self.op.state.get("https_paused"))

    def test_interrupted_legacy_resume_is_retried_without_restarting_running_service(self):
        self.host()
        self.legacy_host()
        self.op.https.pause()
        for action in ("enable", "start"):
            def disconnected(*args, **kwargs):
                output = self.command(*args, **kwargs)
                if args == ("systemctl", action, "nginx.service"):
                    raise KeyboardInterrupt
                return output
            self.run.side_effect = disconnected
            with self.assertRaises(KeyboardInterrupt):
                self.op.execute("start")
            self.new_process()
            self.backend()
            self.assertTrue(self.op.state["https_paused"])
        self.run.side_effect = self.command
        self.run.reset_mock()
        self.op.execute("start")
        self.assertTrue(self.legacy and self.legacy_enabled)
        self.assertFalse(self.op.state["https_paused"])
        self.assertFalse(any(c.args[-1] == "nginx.service" and c.args[1] != "show"
                             for c in self.run.call_args_list))

    def test_legacy_recovery_rechecks_http_after_enable(self):
        self.host()
        self.legacy_host()
        self.op.https.pause()
        def replaced(*args, **kwargs):
            output = self.command(*args, **kwargs)
            if args == ("systemctl", "enable", "nginx.service"):
                self.op.inspect_container.return_value[1]["State"]["Running"] = False
            return output
        self.run.side_effect = replaced
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("start")
        self.assertFalse(self.legacy)
        self.assertTrue(self.op.state["https_paused"])
        self.assertFalse(any(c.args == ("systemctl", "start", "nginx.service") for c in self.run.call_args_list))

    def expire_then_stop(self):
        self.op.https.pause()
        self.op.verify_https.side_effect = vps.Failure("certificate", vps.issue("certificate", "expired", IP))
        with patch.object(vps.time, "sleep"), self.assertRaises(vps.Failure):
            self.op.execute("start")
        self.assertEqual(self.op.status()["issue"]["code"], "expired")
        self.assertTrue(self.legacy or self.running)
        # После отказа TLS администратор отдельно остановил службу.
        self.legacy = False
        self.running.clear()
        self.new_process()
        self.backend()
        self.op.compose.side_effect = self.backup_compose
        self.run.reset_mock()
        self.op.execute("start")
        self.assertFalse(self.legacy or self.running)

    def test_admin_stop_after_expired_container_resume_survives_start_and_backup(self):
        self.publish()
        self.action("confirm_https")
        self.expire_then_stop()
        self.op.execute("backup")
        self.assertTrue(self.op.state["last_backup"])
        self.assertFalse(self.running or self.op.state.get("https_paused"))
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))

    def test_admin_stop_after_expired_legacy_resume_survives_start_and_backup(self):
        self.host()
        self.legacy_host()
        self.expire_then_stop()
        with self.assertRaisesRegex(vps.Failure, "proxy"):
            self.op.execute("backup")
        self.assertEqual(self.op.status()["issue"]["code"], "stopped")
        self.assertFalse(self.legacy or self.op.state.get("https_paused"))
        self.assertFalse(any(c.args[-1] == "nginx.service" and c.args[1] != "show"
                             for c in self.run.call_args_list))

    def test_container_pause_is_cleared_on_disk_before_tls_probe(self):
        self.publish()
        self.action("confirm_https")
        self.op.https.pause()
        self.op.verify_https.side_effect = KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            self.op.execute("start")
        self.assertTrue(self.running)
        self.new_process()
        self.assertFalse(self.op.state["https_paused"])
        self.assertIsNone(self.op.state["https_pause_digest"])

    def test_expired_leaf_during_container_resume_keeps_failure_until_renewal(self):
        self.publish()
        self.action("confirm_https")
        self.op.https.pause()
        old = self.root / self.op.state["tls"]
        def expired(ip, ca, *args):
            if ca.parent == old:
                raise vps.Failure("certificate", vps.issue("certificate", "expired", IP))
        self.op.verify_https.side_effect = expired
        with patch.object(vps.time, "sleep"), self.assertRaises(vps.Failure):
            self.op.execute("start")
        self.assertFalse(self.op.state["https_paused"])
        problem = self.op.status()["issue"]
        self.assertEqual((problem["stage"], problem["code"]), ("certificate", "expired"))
        self.assertEqual(self.action("diagnose")["issue"]["code"], "expired")
        self.certificates()
        self.assertEqual(self.action("publish", mode="renew")["local"], "ok")
        self.assertFalse(self.op.state["https_paused"])
        self.op.execute("restart")
        self.assertEqual(self.action("diagnose")["local"], "ok")

    def test_stopped_pending_proxy_can_be_cancelled_without_restarting_it(self):
        self.publish()
        self.action("allow_https")
        self.running.clear()
        self.run.reset_mock()
        self.op.verify_https.reset_mock()
        view = self.action("diagnose")
        self.assertTrue(self.op.status()["ok"])
        self.assertEqual((view["local"], view["issue"]["code"], view["rule"]), ("failed", "stopped", "owned"))
        self.assertTrue(view["revision"])
        with self.assertRaises(vps.Failure):
            self.action("confirm_https")
        self.action("diagnose")
        self.assertEqual(self.action("cancel_https")["status"], "off")
        self.op.execute("cancel_https")
        self.assertEqual(self.op.status()["https"]["status"], "off")
        self.assertEqual(sum("delete" in c.args for c in self.run.call_args_list if c.args[0] == "ufw"), 1)
        self.assertFalse(self.proxy or self.running)
        self.assertEqual(self.ufw, UFW)
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))
        self.op.verify_https.assert_not_called()

    def test_unavailable_https_cannot_allow_but_can_cancel_its_pending_proxy(self):
        self.publish()
        self.op.verify_https.side_effect = vps.Failure("proxy", vps.issue("https_local", "tcp", BIND))
        view = self.action("diagnose")
        self.assertEqual(view["issue"]["code"], "tcp")
        with self.assertRaises(vps.Failure):
            self.action("allow_https")
        self.assertEqual(self.ufw, UFW)
        self.action("diagnose")
        self.assertEqual(self.action("cancel_https")["status"], "off")

    def test_expired_leaf_can_only_be_renewed_with_the_original_authority(self):
        self.publish()
        self.action("confirm_https")
        old = self.root / self.op.state["tls"]
        def verify(ip, ca, *args):
            if ca.parent == old:
                raise vps.Failure("certificate", vps.issue("certificate", "expired", IP))
        self.op.verify_https.side_effect = verify
        view = self.action("diagnose")
        self.assertEqual((view["local"], view["issue"]["code"]), ("failed", "expired"))
        self.certificates()
        with self.assertRaisesRegex(vps.Failure, "certificate"):
            self.action("publish", mode="renew", ca_sha256="e"*64)
        self.action("diagnose")
        self.certificates()
        result = self.action("publish", mode="renew")
        self.assertEqual((result["local"], result["ca_sha256"]), ("ok", CA))
        self.assertNotEqual(self.op.state["tls"], old.name)

    def test_expiry_requires_openssl_verification_code(self):
        self.op.execute("install")
        for verify_code, expected in ((10, "expired"), (62, "tls")):
            with self.subTest(verify_code=verify_code), patch.object(vps.ssl, "SSLContext") as context, (
                    patch.object(vps.socket, "create_connection")):
                error = vps.ssl.SSLCertVerificationError(1, "certificate has expired")
                error.verify_code = verify_code
                context.return_value.wrap_socket.side_effect = error
                with self.assertRaises(vps.Failure) as failure:
                    self.op.verify_https(IP, self.root / "ca.crt")
                self.assertEqual(failure.exception.cause["code"], expected)

    def test_explicit_start_recovers_paused_proxy_after_a_failed_backup_restart(self):
        self.publish()
        self.action("confirm_https")
        previous = set(self.running)
        self.op.https.pause()
        application = self.op.inspect_container.return_value[1]
        application["State"] = dict(Running=False, Status="exited")
        application["HostConfig"] = dict(NetworkMode=self.op.project + "_default",
                                         RestartPolicy=dict(Name="unless-stopped"),
                                         PortBindings=application["NetworkSettings"]["Ports"])
        def start_application(*args, **kwargs):
            if args[:2] == ("docker", "start") and args[-1] == "b"*64:
                self.assertFalse(self.running)
                application["State"] = dict(Running=True, Status="running")
                return b""
            return self.command(*args, **kwargs)
        self.run.side_effect = start_application
        self.op.execute("start")
        self.assertTrue(application["State"]["Running"])
        self.assertFalse(self.op.state["https_paused"])
        self.assertEqual(self.running, previous)

    def test_failed_upgrade_restores_only_verified_listener_and_previous_proxy(self):
        self.publish()
        self.action("confirm_https")
        old_proxy = next(iter(self.running))
        self.op.compose.side_effect = self.backup_compose
        self.request(version="0.1.6", previous_version="0.1.5", operation_id="2" * 32)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        self.op.restore_pair = Mock(side_effect=vps.Failure("verify"))
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("upgrade")
        self.assertEqual(self.running, {old_proxy})
        self.assertFalse(self.op.state["https_paused"])
        self.assertEqual(self.op.status()["version"], "0.1.5")
        self.assertEqual(self.op.status()["https"]["source"], SOURCE)

    def test_successful_upgrade_keeps_manually_stopped_container_off(self):
        self.publish()
        self.action("confirm_https")
        self.running.clear()
        self.run.reset_mock()
        self.op.compose.side_effect = self.backup_compose
        self.request(version="0.1.6", previous_version="0.1.5", operation_id="2" * 32)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        self.op.restore_pair = Mock(return_value=Mock(data=self.root / ("pair-" + "2"*32),
            project="mywork-test-" + "2"*32, state={"gateway": "172.20.0.1"}))
        self.op.execute("upgrade")
        self.assertEqual(self.op.status()["version"], "0.1.6")
        self.assertFalse(self.running or self.op.state.get("https_paused"))
        self.assertFalse(any(c.args[:2] == ("docker", "start") for c in self.run.call_args_list))

    def test_ca_substitution_does_not_change_trusted_endpoint(self):
        self.publish()
        self.action("confirm_https")
        (self.root / self.op.state["tls"] / "ca.crt").write_bytes(
            b"-----BEGIN CERTIFICATE-----\nY2Jh\n-----END CERTIFICATE-----")
        with self.assertRaisesRegex(vps.Failure, "certificate"):
            self.action("diagnose")
        self.assertEqual(self.op.status()["issue"]["code"], "authority")
        self.assertEqual(self.op.state["ca"], CA)

    def test_legacy_installation_uses_new_manager_without_modifying_release(self):
        self.host()
        old = dict(self.op.state)
        for field in ("format", "approval", "project", "files_sha256"):
            old.pop(field)
        old["error"] = "proxy"  # Первая публикация не удалась.
        (self.root / "status.json").write_text(json.dumps(old))
        for file in ("https.py", "proxy.compose.yaml"):
            (self.op.release / file).unlink()
        (self.op.release / "vps.py").write_text("version 0.2.2")
        self.op.read_state()
        del self.op.schedule
        self.op.schedule()
        unit = self.units / "mywork-vps-backup.service"
        self.assertIn(str(self.op.release), unit.read_text())
        self.assertEqual(self.action("diagnose")["status"], "off")
        self.assertTrue(self.op.status()["ok"])
        self.certificates()
        self.action("publish")
        self.assertEqual((self.op.release / "vps.py").read_text(), "version 0.2.2")
        self.assertNotEqual(self.op.manager, self.op.release)
        self.assertIn(str(self.op.manager), unit.read_text())
        self.op.inbox = self.op.release
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("scheduled")
        self.op.inbox = self.inbox
        self.action("diagnose")
        self.action("confirm_https")
        proxy = set(self.running)
        self.request(version="0.1.6", previous_version="0.1.5", operation_id="2" * 32)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        def promote(callback):
            self.op.https.pause()
            callback(Path("pg-" + "0"*32))
        self.op.backup = Mock(side_effect=promote)
        self.op.restore_pair = Mock(return_value=Mock(data=self.root / ("pair-" + "2"*32),
            project="mywork-test-" + "2"*32, state={"gateway": "172.20.0.1"}))
        self.op.execute("upgrade")
        self.assertEqual(self.running, proxy)
        self.assertIn(str(self.op.release), unit.read_text())
        self.assertNotIn(str(self.op.manager), unit.read_text())
        self.op.inbox = self.op.manager
        with self.assertRaisesRegex(vps.Failure, "identity"):
            self.op.execute("scheduled")
        self.op.inbox = self.op.release
        self.op.backup = Mock()
        self.op.execute("scheduled")
        self.op.backup.assert_called_once()

    def test_rollback_keeps_earliest_and_last_results(self):
        self.host()
        self.action("diagnose")
        self.certificates()
        vps.steps.clear()
        for _ in range(120):
            vps.record("x" * 2048)
        with patch.object(self.op, "verify_https",
                side_effect=vps.Failure("proxy")), patch.object(vps.time, "sleep"):
            with self.assertRaisesRegex(vps.Failure, "proxy"):
                self.action("publish")
        self.assertTrue(any("Начат откат" in s["message"] for s in vps.steps))
        self.assertTrue(any("завершён" in s["message"] for s in vps.steps))
        self.assertEqual(self.op.status()["https"]["rollback"], "ok")
        self.assertEqual(self.op.status()["issue"]["stage"], "https_local")
        self.assertIn("x" * 2048, vps.steps[0]["message"])
        vps.steps.clear()
        vps.record("Первая причина", True)
        for _ in range(520):
            vps.record("я" * 3000)
        vps.record("Откат завершён")
        steps = vps.steps
        self.assertEqual(len(steps), 522)
        text = "\n".join(s["message"] for s in steps)
        for expected in ("Первая причина", "Откат завершён"):
            self.assertIn(expected, text)
        vps.steps.clear()

    def test_command_result_keeps_output_warning_and_time(self):
        out = b"Status: active\n8443/tcp  ALLOW  192.0.2.0/24\n" + b"ab"*32
        warning = b"token=invalid syntax: code=123456\nsecond line"
        with patch.object(vps.subprocess, "run", return_value=subprocess.CompletedProcess(
                ["ufw"], 0, stdout=out, stderr=warning)), patch.object(vps.time, "time", return_value=123.456):
            self.assertEqual(real_run("ufw", "status"), out)
        event = vps.steps[-1]
        self.assertFalse(event["failed"])
        self.assertIn("Status: active", event["message"])
        self.assertIn(out.decode(), event["message"])
        self.assertIn(warning.decode(), event["message"])
        self.assertEqual(event["at_ms"], 123456)

    def test_command_diagnostics(self):
        for command, cause in [(("nginx", "-t"), b"bind failed"),
                               (("openssl", "verify"), b"certificate expired")]:
            with self.subTest(command=command), patch.object(vps.subprocess, "run") as call:
                call.side_effect = subprocess.CalledProcessError(
                    1, command, output=b"192.0.2.87:8443", stderr=cause + b"\ncode=123456\n" + b"cd"*32)
                with self.assertRaises(vps.Failure):
                    real_run(*command, stdin=PASSWORD, env={"TEST": "unrelated-env"})
                self.assertEqual(call.call_args.kwargs["stderr"], subprocess.PIPE)
                event = vps.steps[-1]
                self.assertTrue(event["failed"])
                for value in (" ".join(command), "код выхода 1", cause.decode(), "192.0.2.87:8443",
                              "code=123456", "cd"*32):
                    self.assertIn(value, event["message"])
                for value in ("unrelated-env", PASSWORD.decode()):
                    self.assertNotIn(value, event["message"])

    def test_command_timeout_keeps_partial_results(self):
        with patch.object(vps.subprocess, "run", side_effect=subprocess.TimeoutExpired(
                "ss", 5, output=b"LISTEN 8443", stderr=b"delayed")):
            with self.assertRaises(vps.Failure):
                real_run("ss", "-lntpH", timeout=5)
        for detail in ("тайм-аут 5", "LISTEN 8443", "delayed"):
            self.assertIn(detail, vps.steps[-1]["message"])

    def test_container_diagnostics_preserve_the_original_response(self):
        info = {"Name": "/example-db", "Id": "ef"*32, "Config": {"Env": ["OTHER=sample-env"]},
                "State": {"Status": "running", "Pid": 123, "Health": {"Status": "healthy", "Log": ["other-log"]}},
                "NetworkSettings": {"Ports": {"8080/tcp": [{"HostPort": "18085"}]}}}
        raw = json.dumps(info).encode()
        with patch.object(vps.Operation, "require_docker"), patch.object(vps.subprocess, "run",
                return_value=subprocess.CompletedProcess([], 0, stdout=raw)):
            self.assertEqual(real_run("docker", "container", "inspect", "--format", "{{json .}}", "test"), raw)
        event = vps.steps[-1]["message"]
        for part in ("/example-db", "ef"*32, "running", "123", "healthy", "18085"):
            self.assertIn(part, event)
        self.assertIn(raw.decode(), event)

    def test_http_retry_confirms_success_only_after_identity_and_auth(self):
        self.op.state.update(api_port=8080, install_id=REQUEST["install_id"], config=REQUEST)
        info = dict(app="mw", version=REQUEST["version"], vps_id=REQUEST["install_id"],
                    has_users=True, auth_required=True)
        server = Mock(status=200)
        server.read.return_value = json.dumps(info).encode()
        start = len(vps.steps)
        with patch.object(vps.http.client, "HTTPConnection") as connection, patch.object(vps.time, "sleep"):
            connection.return_value.getresponse.side_effect = [
                ConnectionResetError("Сброс при запуске"), server, Mock(status=401)]
            vps.Operation.api(self.op)
        rows = vps.steps[start:]
        self.assertEqual([r.get("api_attempt") for r in rows], [1, 2, 2, 2])
        self.assertTrue(rows[0]["failed"])
        self.assertIn("Сброс при запуске", rows[0]["message"])
        self.assertEqual([i for i, r in enumerate(rows) if r.get("success")], [3])

    def test_server_info_disagrees_after_successful_http(self):
        self.op.state.update(api_port=8080, install_id=REQUEST["install_id"], config=REQUEST)
        info = dict(app="mw", version="0.0.2", vps_id="ab"*16, has_users=True, auth_required=True)
        with patch.object(vps.http.client, "HTTPConnection") as connection:
            response = connection.return_value.getresponse.return_value
            response.status = 200
            response.read.return_value = json.dumps(info).encode()
            with self.assertRaises(vps.Failure):
                vps.Operation.api(self.op)
        event = vps.steps[-1]
        self.assertTrue(event["failed"])
        for part in (REQUEST["version"], REQUEST["install_id"], info["version"], info["vps_id"]):
            self.assertIn(part, event["message"])

    def test_embedded_inspection_without_comments_preserves_line_numbers_and_code(self):
        source = SCRIPT.read_text()
        compact = "\n".join("" if line.lstrip().startswith("#") else line for line in source.splitlines()) + "\n"
        self.assertEqual(compile(source, "vps.py", "exec"), compile(compact, "vps.py", "exec"))

    def test_https_loopback_timeout(self):
        self.op.state["tls_port"] = 8443
        with patch.object(vps.ssl, "SSLContext"), patch.object(
                vps.socket, "create_connection", side_effect=TimeoutError("timed out")):
            with self.assertRaisesRegex(vps.Failure, "proxy"):
                self.op.verify_https("203.0.113.11", "ca.crt")
        event = vps.steps[-1]
        self.assertTrue(event["failed"])
        for text in ("127.0.0.1:8443", "203.0.113.11", "TCP", "timed out"):
            self.assertIn(text, event["message"])

    def test_spoofed_client_ip_ignored(self):
        config = (self.inbox / "proxy.conf").read_text()
        self.assertIn("proxy_set_header X-Forwarded-For $remote_addr;", config)
        self.assertNotIn("$proxy_add_x_forwarded_for", config)
        self.assertIn("proxy_set_header Upgrade $http_upgrade;", config)
        self.assertIn("$http_origin", config)
        self.assertIn("$http_host", config)
        self.assertIn("listen @BIND@:@PORT@ ssl default_server;", config)
        self.assertIn("proxy_pass http://127.0.0.1:@API_PORT@;", config)
        self.assertIn("access_log off;", config)

    @unittest.skipUnless(shutil.which("docker"), "Для разбора YAML нужен Docker Compose")
    def test_proxy_compose_has_no_privileges_or_database_mounts(self):
        import os
        env = dict(os.environ, MW_TLS=str(self.root / "private"), MW_VPS_ID=REQUEST["install_id"])
        out = subprocess.check_output(["docker", "compose", "-p", "mywork-proxy", "-f",
            SCRIPT.parent / "proxy.compose.yaml", "config", "--format", "json"], env=env)
        proxy = json.loads(out)["services"]["proxy"]
        self.assertRegex(proxy["image"], r"^nginx:stable-alpine@sha256:[a-f0-9]{64}$")
        self.assertEqual(proxy["network_mode"], "host")
        self.assertNotIn("ports", proxy)
        self.assertEqual(proxy["user"], "101:101")
        self.assertTrue(proxy["read_only"])
        self.assertEqual(proxy["cap_drop"], ["ALL"])
        self.assertIn("no-new-privileges:true", proxy["security_opt"])
        self.assertEqual(proxy["labels"]["io.mywork.installation"], REQUEST["install_id"])
        self.assertEqual({Path(item["source"]).name for item in proxy["volumes"]},
                         {"chain.crt", "server.key", "proxy.conf"})
        self.assertTrue(all(item["read_only"] for item in proxy["volumes"]))

    def test_unreachable_port_keeps_private_access(self):
        self.op.execute("install")
        self.request(ip="203.0.113.11")
        (self.inbox / "server.key").write_bytes(b"synthetic-key")
        with patch.object(vps, "port_free", return_value=False):
            with self.assertRaisesRegex(vps.Failure, "port"):
                self.op.execute("publish")
        self.assertEqual(self.op.status()["state"], "active")
        self.assertFalse(self.op.status()["public"])
        self.assertFalse((self.inbox / "server.key").exists())

    def test_wrong_ip_rejected(self):
        self.op.execute("install")
        self.request(ip="1.1.1.1; include /tmp/*")
        with self.assertRaisesRegex(vps.Failure, "request"):
            self.op.execute("publish")

    def test_recently_closed_listener_can_release_port_before_time_wait(self):
        # Эмуляция bind на Ubuntu. После закрытия рабочего соединения
        # nginx и Docker могут повторно занять порт с SO_REUSEADDR.
        with patch.object(vps.socket, "socket") as create:
            sock = create.return_value.__enter__.return_value
            options = {}
            sock.setsockopt.side_effect = lambda level, key, value: options.update({(level, key): value})
            def bind(_):
                if not options.get((vps.socket.SOL_SOCKET, vps.socket.SO_REUSEADDR)):
                    raise OSError(vps.errno.EADDRINUSE, "Time wait")
            sock.bind.side_effect = bind
            self.assertTrue(real_port_free(8443))
            sock.bind.side_effect = OSError(vps.errno.EADDRINUSE, "Already listening")
            self.assertFalse(real_port_free(8443))

    def test_postgres_is_private_and_images_are_pinned(self):
        compose = (self.inbox / "compose.yaml").read_text()
        self.assertIn('"127.0.0.1:${MW_API_PORT:?}:8080"', compose)
        self.assertEqual(compose.count("ports:"), 1)
        self.assertNotIn("5432:", compose)
        self.assertNotIn("build:", compose)
        self.assertIn("--trusted-proxy", compose)
        self.assertIn("create_host_path: false", compose)


class Backup(Fixture):
    def setUp(self):
        super().setUp()
        self.op.execute("install")
        self.new_process()
        self.op.compose.side_effect = self.compose
        self.run.return_value = b"1024\tdata"

    def compose(self, *args, **kwargs):
        if "ps" in args:
            return b"server\n"
        if "pg-backup" in args:
            copy = self.root / "backups" / "pg-01234567-89ab-cdef-0123-456789abcdef"
            copy.mkdir()
            (copy / "mywork-postgres.json").write_text("{}")
            (copy / "mywork.dump").write_bytes(b"dump")
            (copy / "attachments").mkdir()
        if "start" in args:
            raise vps.Failure("restart")
        return b""

    def test_backup_result_independent_of_restart(self):
        with self.assertRaisesRegex(vps.Failure, "restart"):
            self.op.execute("backup")
        self.assertTrue(self.op.status()["last_backup"])
        self.assertTrue(any("--include-workfiles" in c for c in self.calls()))

    def test_changed_listener_during_backup_never_receives_requests(self):
        self.op.save(public=True, proxy="container")
        events = []
        self.op.https.pause = lambda: events.append("pause")
        self.op.https.resume = lambda: events.append("resume")
        def compose(*args, **kwargs):
            if "stop" in args:
                events.append("stop")
            if "pg-backup" in args:
                self.port_free.return_value = False
            if "start" in args:
                events.append("start")
                return b""
            return self.compose(*args, **kwargs)
        self.op.compose.side_effect = compose
        with self.assertRaisesRegex(vps.Failure, "port"):
            self.op.execute("backup")
        self.assertEqual(events, ["pause", "stop"])
        self.op.api.assert_not_called()
        self.assertTrue(self.op.status()["last_backup"])

    def test_no_backup_no_upgrade(self):
        self.request(version="0.1.6", previous_version="0.1.5", operation_id="2" * 32)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        self.op.backup = Mock(side_effect=vps.Failure("backup"))
        with self.assertRaisesRegex(vps.Failure, "backup"):
            self.op.execute("upgrade")
        self.assertEqual(self.op.status()["version"], "0.1.5")
        self.assertFalse(any("up" in c for c in self.calls()))

    def test_update_pulls_the_new_pinned_postgres_image(self):
        target = {**self.op.config, "postgres": "postgres:17-bookworm@sha256:" + "e" * 64}
        self.op.docker = Mock()
        self.run.side_effect = [b"", b"", b"linux/amd64 sha256:" + b"a" * 64, b""]
        vps.Operation.load_image(self.op, self.inbox / "image.tar.gz", target)
        self.assertEqual(self.run.call_args.args[-1], target["postgres"])

    def test_failed_upgrade_restores_previous_service(self):
        self.request(version="0.1.6", previous_version="0.1.5", operation_id="2" * 32)
        (self.inbox / "image.tar.gz").write_bytes(IMAGE)
        self.op.restore_pair = Mock(side_effect=vps.Failure("verify"))
        self.op.compose.side_effect = lambda *a, **k: b"" if "start" in a else self.compose(*a, **k)
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("upgrade")
        self.assertEqual(self.op.status()["version"], "0.1.5")
        self.assertTrue(any("start" in c for c in self.calls()))
        self.assertTrue(self.op.status()["last_backup"]["workfiles"])
        self.assertRegex(self.op.status()["last_backup"]["local_time"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d$")

    def test_no_backup_to_verify(self):
        with self.assertRaisesRegex(vps.Failure, "backup"):
            self.op.execute("verify_backup")
        self.op.compose.assert_not_called()

    def prepare_verification(self):
        self.op.compose.side_effect = lambda *a, **k: b"" if "start" in a else self.compose(*a, **k)
        self.op.execute("backup")
        self.run.side_effect = lambda *a, **k: b"1024 data" if a[0] == "du" else b"127.0.0.1:18080"
        mocks = {}
        for name in ("containers", "check_project", "database", "check_container", "compose", "api"):
            method = patch.object(vps.Operation, name)
            mocks[name] = method.start()
            self.addCleanup(method.stop)
        mocks["compose"].return_value = b"temporary-server"
        return mocks

    def test_verified_backup_removes_its_temporary_pair(self):
        mocks = self.prepare_verification()
        self.op.execute("verify_backup")
        mocks["api"].assert_called_once_with(18080)
        mocks["compose"].assert_called_with("down", error="backup")
        self.assertFalse((self.root / ("pair-" + REQUEST["operation_id"])).exists())
        self.assertTrue(self.op.data.is_dir())
        self.assertEqual(self.op.state["last_verified_backup"], self.op.state["last_backup"]["name"])

    def test_failed_restore_removes_only_its_pair(self):
        mocks = self.prepare_verification()
        previous = self.root / ("pair-" + "b" * 32)
        previous.mkdir(mode=0o700)
        self.op.save(previous={"slot": previous.name})
        mocks["api"].side_effect = vps.Failure("verify")
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("verify_backup")
        self.assertFalse((self.root / ("pair-" + REQUEST["operation_id"])).exists())
        self.assertTrue(self.op.data.is_dir())
        self.assertTrue(previous.is_dir())

    def test_discard_pair_never_stops_current_or_previous_database(self):
        ids = ["a" * 32, "b" * 32]
        self.op.state.update(slot="pair-" + ids[0], previous={"slot": "pair-" + ids[1]})
        for operation in ids:
            candidate = vps.Operation(self.root, self.inbox)
            candidate.state.update(slot="pair-" + operation, project="mywork-test-" + operation)
            candidate.data.mkdir()
            candidate.compose = Mock()
            with self.assertRaisesRegex(vps.Failure, "conflict"):
                self.op.discard_pair(candidate)
            candidate.compose.assert_not_called()
            self.assertTrue(candidate.data.is_dir())

    def test_cleanup_failure_keeps_the_restore_error(self):
        mocks = self.prepare_verification()
        mocks["api"].side_effect = vps.Failure("verify")
        def compose(*args, **kwargs):
            if "down" in args:
                raise vps.Failure("backup")
            return b"temporary-server"
        mocks["compose"].side_effect = compose
        with self.assertRaisesRegex(vps.Failure, "verify"):
            self.op.execute("verify_backup")
        self.assertTrue((self.root / ("pair-" + REQUEST["operation_id"])).is_dir())

    def test_export_removes_an_abandoned_archive(self):
        self.op.compose.side_effect = lambda *a, **k: b"" if "start" in a else self.compose(*a, **k)
        self.op.execute("backup")
        def archive(name, install_id=REQUEST["install_id"]):
            folder = self.inbox.with_name(".mw-" + name * 32)
            folder.mkdir(mode=0o700)
            (folder / "request.json").write_text(json.dumps({"install_id": install_id}))
            (folder / "backup.tar").write_bytes(b"synthetic archive")
            return folder / "backup.tar"

        abandoned = archive("a")
        foreign = archive("b", "0" * 32)
        link = archive("c")
        link.unlink()
        link.symlink_to(foreign)
        shared = archive("d")
        shared.with_name("shared").hardlink_to(shared)
        self.op.execute("export_backup")
        self.assertFalse(abandoned.exists())
        self.assertTrue((self.inbox / "backup.tar").exists())
        self.assertTrue(link.is_symlink())
        self.assertEqual(foreign.read_bytes(), b"synthetic archive")
        self.assertEqual(shared.read_bytes(), b"synthetic archive")

    def test_backup_archive_is_private_and_removable(self):
        self.op.compose.side_effect = lambda *a, **k: b"" if "start" in a else self.compose(*a, **k)
        self.op.execute("backup")
        self.op.execute("export_backup")
        archive = self.inbox / "backup.tar"
        self.assertEqual(self.op.status()["sha256"], hashlib.sha256(archive.read_bytes()).hexdigest())
        self.assertEqual(self.op.status()["size"], archive.stat().st_size)
        self.assertEqual(archive.stat().st_mode & 0o077, 0)
        with tarfile.open(archive, "r") as tar:
            self.assertTrue(any(f.endswith("/mywork.dump") for f in tar.getnames()))
            self.assertFalse(any("password" in f for f in tar.getnames()))
        self.op.execute("cleanup")
        self.assertFalse(archive.exists())
        self.assertTrue((self.root / "backups" / self.op.status()["last_backup"]["name"]).exists())

    def test_export_only_public_ca(self):
        self.op.state.update(public=True, tls="tls-" + "0"*24)
        folder = self.root / self.op.state["tls"]
        folder.mkdir()
        (folder / "server.key").write_text("never returned")
        (folder / "ca.crt").write_text("-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n")
        self.op.save(ca=hashlib.sha256(b"abc").hexdigest())
        self.op.execute("export_ca")
        self.assertEqual(self.op.status()["ca_data"], (folder / "ca.crt").read_text())
        self.assertNotIn("never returned", json.dumps(self.op.status()))
        self.new_process()
        self.assertNotIn("ca_data", self.op.status())

    def test_stopped_server_stays_stopped(self):
        self.op.compose.side_effect = None
        self.op.compose.return_value = b""
        with self.assertRaisesRegex(vps.Failure, "backup"):
            self.op.execute("backup")
        self.assertFalse(any("start" in c or "pg-backup" in c for c in self.calls()))


class Journal(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name) / "logs"
        self.trace = "ab" * 16
        self.file = self.folder / (self.trace + ".jsonl")
        self.install = "cd" * 16
        patcher = patch.object(vps, "JOURNALS", self.folder, create=True)
        patcher.start()
        self.addCleanup(patcher.stop)
        vps.steps.clear()

    def rows(self):
        self.assertTrue(self.file.is_file(), "журнал должен быть доступен до окончания работы")
        return [json.loads(line) for line in self.file.read_bytes().splitlines()]

    def test_worker_stores_the_actual_reply_before_ssh_can_lose_it(self):
        import sys
        result = io.StringIO()
        problem = vps.issue("proxy", "start", "nginx", "ready", "code 23")

        def fail(command):
            real_run(sys.executable, "-c", "import sys;print('starting');print('not ready',file=sys.stderr)")
            raise vps.Failure("publish_failed", problem)

        with patch.object(vps.sys, "argv", ["vps.py", "_run", "diagnose", self.trace]), \
                patch.object(vps.os, "umask"), patch.object(vps.sys, "stdout", result), \
                patch.object(vps.os, "geteuid", side_effect=[0, self.folder.parent.stat().st_uid]), \
                patch.object(vps, "Operation") as operation:
            operation.return_value.execute.side_effect = fail
            operation.return_value.status.return_value = dict(ok=False, state="active", step="proxy",
                                                               error="publish_failed", issue=problem)
            self.assertEqual(vps.main(), 0)
        sent = json.loads(result.getvalue())
        rows = self.rows()
        self.assertTrue(rows[-1]["done"])
        self.assertEqual([row["message"] for row in rows if row.get("stream") == "stderr"], ["not ready\n"])
        self.assertTrue(any("Traceback" in row["message"] for row in rows))
        self.assertEqual(sent.pop("steps"), [])
        self.assertEqual(json.loads(rows[-2]["message"].removeprefix("Результат · ")), sent)
        self.assertTrue(rows[-2]["failed"])

    def test_successful_inspection_with_last_error_preserves_it_as_history(self):
        reply = dict(ok=False, busy=False, state="active", error="backup", step="ready",
                     issue=vps.issue("ready", "backup", "active"))
        with patch.object(vps, "Operation") as operation:
            operation.return_value.status.return_value = reply.copy()
            result = vps.worker("inspect", SCRIPT)
            self.assertEqual(result["error"], "backup")
            self.assertTrue(result.get("saved_error"))
            self.assertFalse(vps.steps[-1]["failed"])
            operation.return_value.execute.side_effect = vps.Failure("backup")
            operation.return_value.status.return_value = reply.copy()
            self.assertFalse(vps.worker("inspect", SCRIPT).get("saved_error"))
            self.assertTrue(vps.steps[-1]["failed"])

    def test_running_command_already_wrote_both_streams_before_it_can_exit(self):
        import sys
        code = """import os,sys,time,pathlib
os.write(1, bytes.fromhex('d18f')[:1])
time.sleep(.04)
os.write(1, bytes.fromhex('d18f')[1:] + b'123456')
os.write(2, b'warning-' + b'one')
for _ in range(100):
    if b'warning-one' in pathlib.Path(sys.argv[1]).read_bytes():
        break
    time.sleep(.01)
else:
    sys.exit(3)
"""
        with vps.journal(self.trace, "diagnose", self.install):
            self.assertEqual(real_run(sys.executable, "-c", code, self.file), "я123456".encode())
            rows = self.rows()
            self.assertIn("Начало", rows[0]["message"])
            self.assertIn("код выхода 0", rows[-1]["message"])
        self.assertEqual("".join(e["message"] for e in rows if e.get("stream") == "stdout"), "я123456")
        self.assertEqual("".join(e["message"] for e in rows if e.get("stream") == "stderr"), "warning-one")
        self.assertEqual(self.file.stat().st_mode & 0o777, 0o600)

    def test_timeout_records_real_partial_output_and_error(self):
        import sys
        with vps.journal(self.trace, "diagnose", self.install):
            with self.assertRaises(vps.Failure):
                real_run(sys.executable, "-c", "import os,time;os.write(2,b'partial');time.sleep(5)", timeout=0.5)
        rows = self.rows()
        self.assertIn("partial", [e["message"] for e in rows])
        self.assertTrue(any(e["failed"] and "тайм-аут" in e["message"] for e in rows))

    def test_no_omission_for_long_messages_and_many_steps(self):
        original = "начало\n" + "я" * 36000 + "\nконец"
        with vps.journal(self.trace, "diagnose", self.install):
            for _ in range(520):
                vps.record(original)
        self.assertEqual(sum(e["message"] == original for e in self.rows()), 520)
        self.assertGreater(self.file.stat().st_size, 20 * 1024 * 1024)

    def test_command_receives_its_input_and_keeps_all_output(self):
        import sys
        with vps.journal(self.trace, "prepare", self.install):
            original = b"line-1\n" + b"abc" * 1000000 + b"line-2"
            out = real_run(sys.executable, "-c", "import sys;sys.stdout.buffer.write(sys.stdin.buffer.read())",
                           stdin=original)
        self.assertEqual(out, original)
        output = "".join(r["message"] for r in self.rows() if r.get("stream") == "stdout").encode()
        self.assertEqual(output, original)

    def test_legacy_argv_keeps_action_and_forwards_journal_id_to_systemd(self):
        result = io.StringIO()
        with patch.object(vps.sys, "argv", ["vps.py", "activate"]), \
                patch.object(vps.sys, "_xoptions", {"mywork_journal": self.trace}), \
                patch.object(vps.os, "umask"), patch.object(vps.os, "geteuid", return_value=0), \
                patch.object(vps.sys, "stdout", result), patch.object(vps.subprocess, "run") as launch:
            launch.return_value = subprocess.CompletedProcess([], 0, b'{"ok":true}', b'')
            self.assertEqual(vps.main(), 0)
        self.assertEqual(launch.call_args.args[0][-3:], ("_run", "activate", self.trace))
        self.assertIsNone(launch.call_args.kwargs["stderr"])
        self.assertEqual(json.loads(result.getvalue())["journal_trace"], self.trace)

    def test_disk_failure_does_not_change_command_result_or_hide_failure(self):
        import sys
        self.folder.write_text("busy")
        errors = io.BytesIO()
        with patch.object(vps.sys, "stderr", Mock(buffer=errors)), \
                vps.journal(self.trace, "diagnose", self.install):
            output = real_run(sys.executable, "-c", "print('output'*500000)")
        self.assertEqual(output, b"output" * 500000 + b"\n")
        self.assertTrue(any(e["failed"] and "журнал" in e["message"] for e in vps.steps))
        self.assertLess(len(json.dumps(vps.steps)), 4096)
        self.assertEqual(vps.steps[0]["journal_failure"], "stream")
        rows = [json.loads(line.removeprefix(b"\x1eMW ")) for line in errors.getvalue().splitlines()]
        self.assertTrue(rows[-1]["done"])
        self.assertEqual("".join(e["message"] for e in rows if e.get("stream") == "stdout").encode(), output)

    def test_disk_fills_during_command_and_ssh_is_lost(self):
        import sys
        errors = io.BytesIO()
        with patch.object(vps.sys, "stderr", Mock(buffer=errors)), \
                vps.journal(self.trace, "install", self.install):
            vps.sink = Mock(side_effect=OSError("disk full"))
            vps.record("last output", stream="stderr")
            self.assertIn(b"last output", errors.getvalue())
            errors.write = Mock(side_effect=BrokenPipeError("closed"))
            self.assertEqual(real_run(sys.executable, "-c", "print('x'*3000000)"), b"x" * 3000000 + b"\n")
        self.assertLess(len(json.dumps(vps.steps)), 4096)
        self.assertEqual(vps.steps[0]["journal_failure"], "partial")
        self.assertIn("closed", vps.steps[-1]["message"])
        self.assertEqual(len(self.rows()), 1)

    def test_reader_reports_missing_journal_with_exit_code_44(self):
        import runpy
        import sys
        helper = str(SCRIPT.with_name("read_journal.py"))
        self.folder.mkdir(mode=0o700)
        with patch("pathlib.Path", return_value=self.folder), patch.object(
                sys, "argv", [helper, "copy", self.trace, "0"]):
            with self.assertRaises(SystemExit) as error:
                runpy.run_path(helper, run_name="__main__")
            self.assertEqual(error.exception.code, 44)
            self.folder.chmod(0o755)
            with self.assertRaises(PermissionError):
                runpy.run_path(helper, run_name="__main__")

    def test_reader_reopens_from_exact_offset_and_lists_only_own_background_commands(self):
        import runpy
        helper = SCRIPT.with_name("read_journal.py")
        self.assertTrue(helper.is_file(), "нужно чтение прерванного запуска")
        reader = runpy.run_path(str(helper))
        with vps.journal(self.trace, "scheduled", self.install):
            vps.record("первая")
            position = self.file.stat().st_size
            vps.record("вторая")
        self.assertIn(self.trace, reader["background"](self.folder, self.install))
        self.assertFalse(reader["background"](self.folder, "ed" * 16))
        out = io.BytesIO()
        reader["copy"](self.folder, self.trace, position, out)
        self.assertEqual(out.getvalue(), self.file.read_bytes()[position:])
        link = self.folder / ("de" * 16 + ".jsonl")
        link.symlink_to(self.file)
        self.assertEqual(list(reader["background"](self.folder, self.install)), [self.trace])
        for invalid in ("de" * 16, "../" + self.trace):
            with self.assertRaises((ValueError, OSError)):
                reader["copy"](self.folder, invalid, 0, io.BytesIO())

    def test_expiration_keeps_foreign_files(self):
        import os
        self.folder.mkdir(mode=0o700)
        old = self.folder / ("af" * 16 + ".jsonl")
        other = self.folder / "other.txt"
        for path in [old, other]:
            path.write_text("old")
            os.utime(path, (1, 1))
        with vps.journal(self.trace, "prepare", self.install):
            vps.record("new")
        self.assertFalse(old.exists())
        self.assertTrue(other.exists())


if __name__ == "__main__":
    unittest.main()
