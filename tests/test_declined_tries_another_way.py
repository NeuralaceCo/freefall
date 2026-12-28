"""A line the user did not approve is feedback, not the end of the task.

A no (or a countdown that ran out) used to stop the task as "command failed
or denied", and nothing told the app which line it was. Now the planner gets
another turn, at most MAX_RECOVERIES times in a row. A hard rule, a no to the
named risk (a delete, a send) and a task list still stop at once, and every line asks as before.

No TCP, model or OS input: real WebSocket frames against a fake planner.
"""

import asyncio
import json

import pytest

from brain_host import as_brain_host
from test_background_recovery import planner
from test_server import ack, client, send

CLICK = "click 60 60"


def drive(monkeypatch, turns, text="Collapse the snoozed bar", answers=(), capabilities=("refused.line",)):
    """Run `text` in Drive. Returns (lines sent, asks, refused events, last note, what the planner was sent)."""
    as_brain_host(monkeypatch, "macos")
    seen, sent, asks, refused = [], [], [], []
    planner(monkeypatch, turns, seen)
    answers = list(answers)

    async def run():
        async with client("drive", platform="macos", drive_consent=True, capabilities=list(capabilities)) as (ws, s):
            s.cfg.provider = "openrouter:test/planner"
            await send(ws, "input.text.append", text=text)
            async with asyncio.timeout(8):
                while True:
                    e = json.loads(await ws.recv())
                    d = e["data"]
                    if e["type"] == "computer.commands":
                        sent.append(d["cmds"][0]["line"])
                        await ack(ws, d["cmds"][0])
                    elif e["type"] == "confirm.request":
                        asks.append(d["summary"])
                        ok = answers.pop(0) if answers else False
                        await send(ws, "confirm.reply", confirm_id=d["confirm_id"], approved=ok)
                    elif e["type"] == "computer.safety.finished" and "line" in d:
                        refused.append((d["line"], d["reason"], d["withdrawn"]))
                    elif e["type"] == "task.updated" and d["state"] in ("done", "stopped"):
                        return d["state"], d["notes"][-1]

    return (*asyncio.run(run()), sent, asks, refused, seen)


def test_a_no_lets_the_planner_try_another_way(monkeypatch):
    state, _, sent, asks, refused, seen = drive(monkeypatch, [[CLICK, 'type "a"'], ["scroll 60 60 0 300", 'done "x"']])
    assert state == "done" and sent == ["scroll 60 60 0 300", 'done "x"']  # the rest of the refused turn is dropped
    assert len(asks) == 1
    assert f"The user did not allow your last action ({CLICK} did not run)" in seen[1][1]
    ((line, reason, withdrawn),) = refused
    assert line == CLICK and reason.endswith("(not confirmed)") and withdrawn is True


def test_a_yes_is_as_before(monkeypatch):
    state, _, sent, _, refused, _ = drive(monkeypatch, [[CLICK], ['done "x"']], answers=[True])
    assert state == "done" and sent[0] == CLICK and not refused


def test_the_third_no_in_a_row_stops_the_task_and_says_why(monkeypatch):
    turns = [[CLICK], ["click 90 90"], ["press return"], ['done "x"']]
    state, note, sent, asks, refused, seen = drive(monkeypatch, turns)
    assert state == "stopped" and not sent and len(asks) == len(refused) == len(seen) == 3
    assert note == "Task stopped: you did not approve pressing return"


def test_the_same_line_again_stops_without_a_new_prompt(monkeypatch):
    state, note, sent, asks, _, _ = drive(monkeypatch, [[CLICK], [CLICK, 'done "x"']])
    assert (state, sent) == ("stopped", [])
    assert len(asks) == 1 and note == "Task stopped: you did not approve a click"


def test_the_stop_never_quotes_typed_text(monkeypatch):
    turns = [['type "secret one"'], ['type "secret two"'], ['type "secret three"']]
    state, note, *_ = drive(monkeypatch, turns)
    assert state == "stopped" and note == "Task stopped: you did not approve typing"


def test_a_key_held_before_the_no_is_still_let_go(monkeypatch):
    turns = [["hold shift", CLICK], ["scroll 60 60 0 300", 'done "x"']]
    state, _, sent, *_ = drive(monkeypatch, turns)
    assert state == "done" and sent[:3] == ["hold shift", "release shift", "scroll 60 60 0 300"]


@pytest.mark.parametrize(
    "text, turns",
    [
        ("open a terminal", [['type "rm -rf /"'], ['done "x"']]),  # a hard rule: never asked
        ("delete the selected file", [["press cmd+delete"], ['done "deleted"']]),  # a no to the result
        ("close the tab", [["press cmd+w"], ["click 90 90", 'done "x"']]),
        ("1. collapse the bar\n2. scroll down a page of it", [[CLICK], ["scroll 60 60 0 300", 'done "x"']]),
    ],
)
def test_these_still_stop_at_once(monkeypatch, text, turns):
    state, _, sent, _, refused, seen = drive(monkeypatch, turns, text=text)
    assert state == "stopped" and not sent
    assert len(refused) == len(seen) == 1


def test_a_client_that_did_not_ask_never_gets_the_line(monkeypatch):
    # Shipped Windows and Linux clients refuse a field they do not know.
    *_, refused, _ = drive(monkeypatch, [[CLICK], ['done "x"']], capabilities=())
    assert not refused
