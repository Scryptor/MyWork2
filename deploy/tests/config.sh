#!/bin/sh
set -eu
cd "$(dirname "$0")"/..
python3 tests/stop_timeout.py
MW_PORT=18089 docker compose -f compose.yaml config --format json | python3 -c '
import json, sys
config = json.load(sys.stdin)
services = config["services"]
db = services["db"]
app = services["server"]
assert app["cap_drop"] == ["ALL"]
assert "no-new-privileges:true" in app["security_opt"]
assert not db.get("ports")
port, = app["ports"]
assert port["host_ip"] == "127.0.0.1"
assert port["target"] == 8080 and str(port["published"]) == "18089"
assert "MW_DATABASE_URL" not in app["environment"]
assert app["environment"]["MW_DATA_DIR"] == "/var/lib/mywork"
assert app["depends_on"]["db"]["condition"] == "service_healthy"
assert [s["source"] for s in app["secrets"]] == ["app_password"]
assert any(v["target"] == "/var/lib/mywork" for v in app["volumes"])
assert all("backup" not in v["target"] for v in app["volumes"])
assert any(v["target"] == "/var/lib/postgresql/data" for v in db["volumes"])
'
grep -q '^User=mywork$' mywork.service
grep -q '^EnvironmentFile=/etc/mywork/server.env$' mywork.service
grep -q '^ExecStart=.*/mw-server --trusted-proxy 127.0.0.1' mywork.service
grep -q '^OnCalendar=' mywork-backup.timer
grep -q '^ExecStart=.*/backup.sh systemd' mywork-backup.service
grep -q '^USER mywork$' Dockerfile
for script in create-db.sh start.sh backup.sh; do sh -n "$script"; done
grep -q -- '--no-create-home' Dockerfile
