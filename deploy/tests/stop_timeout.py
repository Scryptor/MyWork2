"""Служба должна дождаться и ответов на запросы, и фоновой работы."""
from pathlib import Path
import re


ROOT = Path(__file__).resolve().parents[2]


def seconds(path, pattern):
    text = (ROOT / path).read_text(encoding="utf-8")
    match = re.search(pattern, text, re.MULTILINE)
    assert match, f"Не найден срок ожидания в {path}"
    return int(match[1])


def server_wait():
    def duration(path, name):
        return seconds(path, rf"const {name}:[^;]+?from_secs\((\d+)\)")

    return duration("crates/mw-api/src/lib.rs", "REQUEST_TIMEOUT") + duration(
        "crates/mw-server/src/server.rs", "BACKGROUND_WAIT"
    )


if __name__ == "__main__":
    wait = server_wait()
    for path, pattern in (
        ("deploy/mywork.service", r"^TimeoutStopSec=(\d+)$"),
        ("deploy/compose.yaml", r"^\s*stop_grace_period:\s*(\d+)s$"),
        ("deploy/vps/compose.yaml", r"^\s*stop_grace_period:\s*(\d+)s$"),
    ):
        assert seconds(path, pattern) > wait, f"{path}: срок остановки должен быть больше {wait} с"
