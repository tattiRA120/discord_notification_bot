from pathlib import Path
from unittest.mock import patch

import supervisor_notify


def test_parse_kv() -> None:
    parsed = supervisor_notify.parse_kv("ver:3.0 eventname:PROCESS_STATE_FATAL len:42")
    assert parsed == {
        "ver": "3.0",
        "eventname": "PROCESS_STATE_FATAL",
        "len": "42",
    }


def test_load_webhook_url_from_env_file(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.delenv("DISCORD_WEBHOOK_URL", raising=False)
    env_file = tmp_path / ".env"
    env_file.write_text(
        'DISCORD_WEBHOOK_URL="https://discord.com/api/webhooks/test/token"\n',
        encoding="utf-8",
    )

    assert (
        supervisor_notify.load_webhook_url(env_file)
        == "https://discord.com/api/webhooks/test/token"
    )


def test_build_alert_message_includes_tail_log(tmp_path: Path) -> None:
    log_file = tmp_path / "err.log"
    log_file.write_text(
        "line1\nModuleNotFoundError: No module named 'aiohttp'\n", encoding="utf-8"
    )

    msg = supervisor_notify.build_alert_message(
        "PROCESS_STATE_FATAL",
        {"processname": "discord-bot", "from_state": "BACKOFF"},
        hostname="gce-test",
        log_path=log_file,
    )
    assert "gce-test" in msg
    assert "`discord-bot`" in msg
    assert "PROCESS_STATE_FATAL" in msg
    assert "ModuleNotFoundError" in msg


def test_handle_event_ignores_non_fatal() -> None:
    with patch.object(supervisor_notify, "send_discord_webhook") as mock_send:
        supervisor_notify.handle_event(
            "ver:3.0 eventname:PROCESS_STATE_RUNNING len:30",
            "processname:discord-bot from_state:STARTING",
        )
        mock_send.assert_not_called()


def test_handle_event_sends_on_fatal(monkeypatch) -> None:
    monkeypatch.setenv(
        "DISCORD_WEBHOOK_URL", "https://discord.com/api/webhooks/123/abc"
    )
    with patch.object(
        supervisor_notify, "send_discord_webhook", return_value=True
    ) as mock_send:
        supervisor_notify.handle_event(
            "ver:3.0 eventname:PROCESS_STATE_FATAL len:30",
            "processname:discord-bot from_state:BACKOFF",
        )
        mock_send.assert_called_once()
        url, message = mock_send.call_args[0]
        assert url == "https://discord.com/api/webhooks/123/abc"
        assert "discord-bot" in message
