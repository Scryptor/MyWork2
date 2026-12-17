"""Проверки автомата установки без обращения к серверу и без прав root."""
import hashlib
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
REQUEST = dict(
    install_id="0123456789abcdef0123456789abcdef", operation_id="1" * 32,
    mode="new", version="0.1.5", login="admin", timezone="Europe/Moscow",
    sha256=hashlib.sha256(IMAGE).hexdigest(),
    postgres="postgres:17-bookworm@sha256:" + "a" * 64,
)


real_run = vps.run


class Fixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        home = Path(temp.name)
        self.root = home / "mywork-vps"
        self.inbox = home / ".mw-0123456789abcdef"
        self.inbox.mkdir(mode=0o700)
        for name in ("vps.py", "compose.yaml", "proxy.conf"):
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
        for name in ("preflight", "load_image", "database", "check_database", "api", "schedule"):
            setattr(self.op, name, Mock())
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
    def test_fallback_ports_are_kept_across_reboots(self):
        self.port_free.side_effect = lambda port, **kwargs: port not in (8080, 18080, 8443, 18443, 18444)
        self.op.execute("inspect")
        self.assertEqual(self.op.status()["api_port"], 18081)
        self.assertEqual(self.op.status()["tls_port"], 18445)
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
        self.op.execute("install")
        self.assertFalse(self.op.status()["port_free"])
        self.assertEqual(self.op.status()["api_port"], 8080)
        self.assertEqual(self.op.status()["state"], "active")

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

    @unittest.skipUnless(shutil.which("docker"), "Для разбора YAML нужен Docker Compose")
    def test_compose_uses_the_selected_loopback_port(self):
        # config не запускает контейнеры, не обращается к Docker Engine и не требует root.
        import os
        env = dict(os.environ, MW_DATA=str(self.root / "data"), MW_ROOT=str(self.root),
                   MW_GUARD=str(self.root / "guard"), MW_GATEWAY="172.24.0.1",
                   MW_API_PORT="18081", MW_TIMEZONE="Europe/Moscow", MW_VPS_ID=REQUEST["install_id"],
                   MW_IMAGE="sha256:" + "b" * 64, MW_POSTGRES=REQUEST["postgres"])
        out = subprocess.check_output(["docker", "compose", "-p", "mywork-vps", "-f",
            self.inbox / "compose.yaml", "config", "--format", "json"], env=env)
        services = json.loads(out)["services"]
        self.assertNotIn("ports", services["db"])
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
        self.request(mode="transfer", login="", operation_id="2" * 32)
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

    def test_lost_create_reply_never_recreates(self):
        self.op.compose.side_effect = vps.Failure("initialize")
        with self.assertRaises(vps.Failure):
            self.op.execute("install")
        self.new_process()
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
            mount = dict(Type="bind", Source=str(self.op.data / ("postgres" if db else "files")),
                         Destination="/var/lib/postgresql/data" if db else "/var/lib/mywork")
            if self.foreign:
                mount["Source"] = "/foreign"
            restart = "no" if args[-1] in self.no_restart else "unless-stopped"
            running = self.db_running if db else self.running
            return json.dumps(dict(Config=dict(Labels=labels), Mounts=[mount],
                                   State=dict(Running=running, Status="running" if running else "exited"),
                                   HostConfig=dict(RestartPolicy=dict(Name=restart)))).encode()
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
            return (f"FragmentPath={path}\nDropInPaths={override}\n"
                    "UnitFileState=disabled\nActiveState=inactive\n").encode()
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
        for action in ("start", "restart", "activate", "install", "backup", "cancel_export", "upgrade"):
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

    def test_only_our_proxy_is_disabled_after_confirmation(self):
        self.op.save(public=True, tls="tls-" + "0"*24)
        directory = self.root / self.op.state["tls"]
        directory.mkdir()
        (directory / "proxy.conf").write_bytes(b"ours")
        (self.root / "proxy.conf").write_bytes(b"ours")
        overrides = vps.UNITS / "nginx.service.d"
        overrides.mkdir()
        override = overrides / "mywork.conf"
        override.write_bytes(b"foreign")
        with self.assertRaisesRegex(vps.Failure, "conflict"):
            self.op.execute("export_local")
        self.assertTrue(self.running)
        override.write_bytes(self.op.nginx_override())
        self.op.execute("export_local")
        self.assertFalse(self.disabled)
        self.op.execute("confirm_export")
        self.assertEqual(set(self.disabled), {"mywork-vps-backup.timer", "nginx.service"})


class Proxy(Fixture):
    def test_rollback_and_bound(self):
        self.op.execute("install")
        self.request(ip="203.0.113.11")
        for name in ("ca.crt", "server.crt"):
            (self.inbox / name).write_bytes(b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----")
        (self.inbox / "server.key").write_bytes(b"synthetic-key")
        self.run.return_value = b"IP Address:203.0.113.11"
        vps.steps.clear()
        for _ in range(120):
            vps.record("x" * 2048)
        with patch.object(self.op, "nginx"), patch.object(self.op, "verify_https",
                side_effect=vps.Failure("proxy")), patch.object(vps.time, "sleep"):
            with self.assertRaisesRegex(vps.Failure, "proxy"):
                self.op.execute("publish")
        self.assertIn("Начат откат", vps.steps[-2]["message"])
        self.assertIn("завершён", vps.steps[-1]["message"])
        self.assertLessEqual(len(vps.steps), 96)
        self.assertTrue(all(len(item["message"]) <= 1024 for item in vps.steps))
        self.assertIn("пропущена", vps.steps[0]["message"])

    def test_no_access_material_in_diagnostics(self):
        for text in ["mw1.hidden", "ticket=hidden", "https://server/invite/hidden",
                     "pin=hidden", "-----BEGIN PRIVATE KEY-----\nhidden", "password=hidden",
                     "https://user:hidden@example.org", "cookie: hidden", "api_key=hidden"]:
            self.assertNotIn("hidden", vps.diagnostic(text), text)

    def test_command_diagnostics(self):
        for command, cause in [(("nginx", "-t"), b"bind failed"),
                               (("openssl", "verify"), b"certificate expired")]:
            with self.subTest(command=command), patch.object(vps.subprocess, "run") as call:
                call.side_effect = subprocess.CalledProcessError(
                    1, command, stderr=cause + b"\npassword=hidden\nAuthorization: Bearer abc")
                with self.assertRaises(vps.Failure):
                    real_run(*command, stdin=PASSWORD)
                self.assertEqual(call.call_args.kwargs["stderr"], subprocess.PIPE)
                event = vps.steps[-1]
                self.assertTrue(event["failed"])
                self.assertIn(" ".join(command), event["message"])
                self.assertIn("код выхода 1", event["message"])
                self.assertIn(cause.decode(), event["message"])
                for secret in ("hidden", "abc", PASSWORD.decode()):
                    self.assertNotIn(secret, event["message"])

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
        self.assertIn("listen @PORT@ ssl default_server;", config)
        self.assertIn("proxy_pass http://127.0.0.1:@API_PORT@;", config)
        self.assertIn("access_log off;", config)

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
        self.run.side_effect = [b"", b"linux/amd64 sha256:" + b"a" * 64, b""]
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


if __name__ == "__main__":
    unittest.main()
