"""Проверка шаблона WinSW, не требующая установки службы."""
import re
from pathlib import Path
from xml.etree import ElementTree

from stop_timeout import server_wait

service = ElementTree.parse(Path(__file__).parents[1] / "windows" / "MyWork.xml")
assert service.findtext("id") == "MyWork"
amount, unit = service.findtext("stoptimeout").split()
wait = server_wait()
assert unit == "sec" and int(amount) > wait, f"WinSW: срок остановки должен быть больше {wait} с"
assert service.findtext("serviceaccount/username") == "NT AUTHORITY\\LocalService"
assert service.findtext("executable").endswith("mw-server.exe")
assert "--trusted-proxy 127.0.0.1" in service.findtext("arguments")
values = {node.attrib["name"]: node.attrib["value"] for node in service.findall("env")}
assert values["MW_DATABASE_URL"].startswith("postgres://mywork@127.0.0.1:")
assert values["MW_DATA_DIR"] != values["MW_UI_DIR"]
assert values["PGPASSFILE"].endswith("pgpass.conf")

script = (Path(__file__).parents[1] / "windows" / "backup.ps1").read_text()
assert "MyWork.xml" in script
assert script.index("Stop-Service") < script.index("pg-backup") < script.index("finally") < script.index("Start-Service")
assert re.search(r"pg-backup \$Folder @options\s+if \(\$LASTEXITCODE -ne 0\) \{\s+throw ", script)
assert "[switch] $IncludeWorkfiles" in script
assert re.search(r"if \(\$IncludeWorkfiles\) \{\s+\$options \+= '--include-workfiles'\s+\}", script)
