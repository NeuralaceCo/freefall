"""A second model that checks "is it done?" gets the whole run, not a claim.

With only the claim and one picture it could not tell a finished task from a
false done ("56 is displayed", with = never pressed). The offline check matches
the text itself and keeps the short form.
"""

import asyncio
import json

import pytest

from freefall.app_notes import AppNotes
from freefall.brain.loop import DONE_FRAMES
from freefall.decide.fake import FakeDecider
from freefall.decide.structured import StructuredDecider
from freefall.elements import parse_table
from test_brain import _live, _screen_moves_after_each_action


class Reader(FakeDecider):
    """Keeps what each step_done question came with, and answers from a script."""

    def __init__(self, *answers, full=True):
        super().__init__({"risk": 0})
        self.full_context = full
        self.answers, self.asked = list(answers), []

    async def decide(self, questions, *, text="", images=(), **kw):
        if questions[0].name != "step_done":
            return await super().decide(questions, text=text, images=images, **kw)
        self.asked.append((text, list(images)))
        p, reason = self.answers.pop(0)
        [answer] = await FakeDecider({"step_done": p}).decide(questions[:1])
        answer.reason = reason
        return [answer]


def run(decider, script, tmp_path):
    brain, provider, backend, _ = _live(script, decider=decider, early_done_threshold=None)
    _screen_moves_after_each_action(brain)
    notes = AppNotes(tmp_path / "notes.json")
    notes.path.write_text(json.dumps({"version": 1, "apps": {"Calculator": ["Press = for the result"]}}))
    brain.app_notes = notes
    brain.frontmost_app = lambda: "Calculator"
    return asyncio.run(brain.run("work out 7 times 8")), provider


def test_the_second_model_gets_the_whole_run(tmp_path):
    reader = Reader((0.9, None))
    result, _ = run(reader, 'click 100 200\nclick 110 210\ndone "56 is displayed"\n', tmp_path)
    assert result.status == "done"
    [(text, images)] = reader.asked
    assert "Task: work out 7 times 8" in text
    assert "to check and not to trust: 56 is displayed" in text
    assert text.index("click 100 200 (ok") < text.index("click 110 210 (ok"), text
    assert "App in front (untrusted app text): Calculator" in text
    assert 1 < len(images) <= DONE_FRAMES
    assert [f.seq for f in images] == sorted({f.seq for f in images}), "oldest first, none twice"


def test_the_offline_check_keeps_the_short_form(tmp_path):
    reader = Reader((0.9, None), full=False)
    run(reader, 'click 100 200\ndone "56 is displayed"\n', tmp_path)
    [(text, images)] = reader.asked
    assert text == "Task: work out 7 times 8\nExpected effect: 56 is displayed" and len(images) == 1


def test_why_it_is_not_done_reaches_the_main_model(tmp_path):
    reader = Reader((0.1, 'The "=" key was never pressed.'), (0.9, None))
    turns = ['click 100 200\ndone "56 is displayed"\n', 'click 110 210\ndone "56 is displayed"\n']
    result, provider = run(reader, turns, tmp_path)
    assert result.status == "done"
    assert "key was never pressed." in str(provider.calls[1])


def test_every_element_is_listed_only_when_read_for_the_judged_screen():
    from types import SimpleNamespace

    elements = [
        {"n": n, "role": "button", "title": f"B{n}", "x": 1, "y": 1, "w": 5, "h": 5, "enabled": n != 90}
        for n in range(1, 91)
    ]
    brain, *_ = _live("done\n", decider=Reader())
    frame = brain.ring.newest()

    def lines(seq):
        table = parse_table(
            {"table": "t1", "frame_seq": seq, "frame": [frame.width, frame.height], "elements": elements}
        )
        brain.elements = SimpleNamespace(for_frame=lambda w, h: table)
        return asyncio.run(brain._done_evidence(frame))[0]

    assert '"B90" (disabled)' in lines(frame.seq)
    if frame.seq:
        assert "B90" not in lines(frame.seq - 1), "read before this screen"


@pytest.mark.parametrize(
    ("reason", "kept"), [("  No\nresult yet. ", "No result yet."), ("x" * 900, "x" * 200), (7, None), (None, None)]
)
def test_the_reason_is_one_short_line(reason, kept):
    from freefall.decide.base import step_done

    class Model:
        name = "m"

        async def stream(self, messages, **_):
            assert json.loads(messages[1].content)["questions"][0]["explain"] is True
            yield json.dumps({"answers": [{"name": "step_done", "probability": 0.2, "reason": reason}]})

    [answer] = asyncio.run(StructuredDecider(Model()).decide([step_done()]))
    assert (answer.probability, answer.reason) == (0.2, kept)
