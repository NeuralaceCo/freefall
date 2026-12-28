"""What the user says while a task runs: a correction changes that task, any
other request is queued after it, and feedback is restated in the task line."""

import asyncio
import json

import pytest

from brain_host import as_brain_host
from freefall.tasks import queue
from test_background_recovery import planner
from test_server import ack, client, send


@pytest.mark.parametrize(
    "text",
    [
        "No, the other one",
        "actually, use Safari",
        "I meant AirDrop",
        "Turn on AirDrop instead.",
        "not that one, the left one",
    ],
)
def test_these_correct_the_running_task(text):
    assert queue.CORRECTION.search(text)


@pytest.mark.parametrize(
    "text",
    [
        "Open Safari",
        "Notes: add milk",
        "Then turn on Wi-Fi",
        "Write a note instead of an email",
        "No",
        "Nominate Sam",
        "Do not stop",
    ],
)
def test_these_are_requests_of_their_own(text):
    assert not queue.CORRECTION.search(text)


def test_a_correction_changes_the_task_and_drops_the_done_it_overtook(monkeypatch):
    as_brain_host(monkeypatch, "macos")
    seen = []
    planner(monkeypatch, [["scroll 60 60 0 300", 'done "x"'], ["scroll 60 60 0 90", 'done "y"']], seen)

    async def run():
        async with client("drive", platform="macos", drive_consent=True) as (ws, s):
            s.cfg.provider = "openrouter:test/planner"
            await send(ws, "input.text.append", text="Scroll the list")
            tasks = set()
            async with asyncio.timeout(8):
                while True:
                    e = json.loads(await ws.recv())
                    d = e["data"]
                    if e["type"] == "computer.commands":
                        if len(seen) == 1 and s.planning and not s.planning._corrected:
                            await s.start("No, the other list", user=True)
                        await ack(ws, d["cmds"][0])
                    elif e["type"] == "task.updated":
                        tasks.add(d["task_id"])
                        if d["state"] in ("done", "stopped"):
                            return d["state"], tasks

    state, tasks = asyncio.run(run())
    assert state == "done" and len(tasks) == 1 and len(seen) == 2  # not queued, and the first done did not end it
    assert 'Task: Scroll the list. The user then said: "No, the other list"' in seen[1][1]
