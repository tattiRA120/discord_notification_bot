#!/usr/bin/env python3
"""Supervisord eventlistener that sends Discord webhook alerts on process failure."""

from __future__ import annotations

import json
import os
import sys
import urllib.error
import urllib.request
from pathlib import Path

DEFAULT_LOG_PATH = Path("/var/log/discord-bot.err.log")
TARGET_EVENTS = {"PROCESS_STATE_FATAL"}
SELF_PROCESS_NAME = "discord-notify"


def load_webhook_url(env_path: Path | None = None) -> str:
    """Resolve DISCORD_WEBHOOK_URL from environment or .env file."""
    url = os.environ.get("DISCORD_WEBHOOK_URL", "").strip()
    if url and url != "YOUR_DISCORD_WEBHOOK_URL_HERE":
        return url

    target_env = env_path or (Path(__file__).resolve().parent / ".env")
    if not target_env.is_file():
        return ""

    for raw_line in target_env.read_text(
        encoding="utf-8", errors="ignore"
    ).splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        if key.strip() == "DISCORD_WEBHOOK_URL":
            cleaned = value.strip().strip('"').strip("'")
            if cleaned and cleaned != "YOUR_DISCORD_WEBHOOK_URL_HERE":
                return cleaned
    return ""


def parse_kv(text: str) -> dict[str, str]:
    """Parse space-separated key:value pairs from supervisor event headers/payloads."""
    result: dict[str, str] = {}
    for token in text.strip().split():
        if ":" in token:
            k, v = token.split(":", 1)
            result[k] = v
    return result


def read_tail_log(
    log_path: Path = DEFAULT_LOG_PATH, max_lines: int = 15, max_chars: int = 1000
) -> str:
    """Read the tail of an error log file safely."""
    try:
        if not log_path.is_file():
            return ""
        lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()
        tail = "\n".join(lines[-max_lines:]).strip()
        if len(tail) > max_chars:
            tail = "...\n" + tail[-max_chars:]
        return tail
    except OSError:
        return ""


def build_alert_message(
    event_name: str,
    payload: dict[str, str],
    hostname: str | None = None,
    log_path: Path = DEFAULT_LOG_PATH,
) -> str:
    """Build a Discord alert message for a supervisor failure event."""
    host = hostname or os.uname().nodename
    proc = payload.get("processname", "unknown")
    from_state = payload.get("from_state", "unknown")
    msg = (
        f"🚨 **[{host}] プロセス異常停止検知**\n"
        f"- **プロセス**: `{proc}`\n"
        f"- **イベント**: `{event_name}` (from `{from_state}`)\n"
    )
    tail = read_tail_log(log_path)
    if tail:
        msg += f"\n**直近のエラーログ (`{log_path}`):**\n```\n{tail}\n```"
    return msg


def send_discord_webhook(webhook_url: str, message: str, timeout: int = 10) -> bool:
    """Send a message to Discord via webhook using only the standard library."""
    if not webhook_url:
        return False
    body = json.dumps({"content": message[:2000]}).encode("utf-8")
    req = urllib.request.Request(
        webhook_url,
        data=body,
        headers={
            "Content-Type": "application/json",
            "User-Agent": "supervisor-discord-notify/1.0",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return 200 <= resp.status < 300
    except (urllib.error.URLError, OSError) as exc:
        print(
            f"Failed to send Discord notification: {exc}", file=sys.stderr, flush=True
        )
        return False


def handle_event(header_line: str, payload_text: str) -> None:
    """Process a single supervisord event."""
    headers = parse_kv(header_line)
    event_name = headers.get("eventname", "")
    if event_name not in TARGET_EVENTS:
        return

    payload = parse_kv(payload_text)
    if payload.get("processname") == SELF_PROCESS_NAME:
        return

    webhook_url = load_webhook_url()
    if not webhook_url:
        print("DISCORD_WEBHOOK_URL is not configured.", file=sys.stderr, flush=True)
        return

    message = build_alert_message(event_name, payload)
    send_discord_webhook(webhook_url, message)


def main() -> None:
    """Run the supervisord eventlistener protocol loop."""
    while True:
        sys.stdout.write("READY\n")
        sys.stdout.flush()

        header_line = sys.stdin.readline()
        if not header_line:
            break

        headers = parse_kv(header_line)
        length = int(headers.get("len", "0"))
        payload_text = sys.stdin.read(length) if length > 0 else ""

        try:
            handle_event(header_line, payload_text)
        except Exception as exc:  # noqa: BLE001 - keep eventlistener alive on unexpected errors
            print(
                f"Error handling supervisor event: {exc}", file=sys.stderr, flush=True
            )

        sys.stdout.write("RESULT 2\nOK")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
