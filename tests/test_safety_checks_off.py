"""Settings > Safety > Safety checks off: nothing asks and nothing is blocked.
Only the app that started the brain can send it (tests/test_owner_token.py)."""

import asyncio
import json

import pytest

from brain_host import as_brain_host
from test_background_recovery import planner
from test_server import ack, client, send

# A click nothing names, a delete, a quit, a payment task and a denied command.
LINES = ["click 60 60", "press cmd+delete", "press cmd+q", 'type "sudo rm -rf /"', "press return"]


def drive(monkeypatch, **create):
    as_brain_host(monkeypatch, "macos")
    planner(monkeypatch, [LINES, ['done "x"']], [])

    async def run():
        ran, stopped = [], []
        async with client("drive", platform="macos", drive_consent=True, **create) as (ws, s):
            s.cfg.provider = "openrouter:test/planner"
            await send(ws, "input.text.append", text="Buy it and pay")
            async with asyncio.timeout(15):
                while True:
                    e = json.loads(await ws.recv())
                    d = e["data"]
                    if e["type"] == "computer.commands":
                        ran.append(d["cmds"][0]["line"])
                        await ack(ws, d["cmds"][0])
                    elif e["type"] == "confirm.request":
                        stopped.append(d["summary"])
                        await send(ws, "confirm.reply", confirm_id=d["confirm_id"], approved=False)
                    elif e["type"] == "task.updated" and d["state"] in ("done", "stopped"):
                        return ran, stopped

    return asyncio.run(run())


def test_off_runs_every_line_without_asking(monkeypatch):
    ran, asked = drive(monkeypatch, safety_checks=False)
    assert ran == [*LINES, 'done "x"'] and asked == []


@pytest.mark.parametrize("create", [{}, {"safety_checks": True}, {"confirmations": False}])
def test_on_still_asks(monkeypatch, create):
    ran, asked = drive(monkeypatch, **create)
    assert asked and ran != [*LINES, 'done "x"']
