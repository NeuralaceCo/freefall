"""Qwen-style `computer_use` calls in reply text (vLLM without a tool parser)."""

import asyncio
import json

import httpx
import pytest

from freefall.commands import Command, parse_all
from freefall.config import Config
from freefall.providers import _http, get_provider
from freefall.providers.base import Frame, Message, ProviderError
from freefall.providers.computer_use_calls import ComputerUseCalls


def call(action, **params):
    body = "".join(f"<parameter={k}>\n{v}\n</parameter>\n" for k, v in {"action": action, **params}.items())
    return f"<tool_call>\n<function=computer_use>\n{body}</function>\n</tool_call>"


def read(text, step=7, space="pixels", size=(1600, 900)):
    c = ComputerUseCalls()
    c.begin(size, space)
    return "".join(c.feed(text[i : i + step]) for i in range(0, len(text), step)) + c.finish()


@pytest.mark.parametrize("step", [1, 7, 10_000])
def test_a_click_lands_on_the_button_the_model_saw(step):
    # Measured on a live server: the button's centre was at 1360,720.
    text = read(call("left_click", coordinate="[849, 800]"), step)
    (cmd,) = parse_all(text, width=1600, height=900)
    assert cmd.verb == "click" and abs(cmd.args["x"] - 1360) <= 2 and abs(cmd.args["y"] - 720) <= 2


def test_every_action_is_a_valid_line():
    text = "\n".join(
        [
            call("mouse_move", coordinate="[0, 999]"),
            call("left_click_drag", coordinate="[999, 0]"),
            call("right_click", coordinate="[0, 0]"),
            call("double_click", coordinate="[0, 0]"),
            call("triple_click", coordinate="[0, 0]"),
            call("scroll", pixels="-5"),
            call("scroll", pixels="400"),
            call("type", text='say "hi"\nclick 1 2'),
            call("key", keys='["ctrl", "s"]'),
            call("key", keys='["enter"]'),
            call("wait", time="2"),
            call("terminate", status="success"),
        ]
    )
    cmds = parse_all(read(text), width=1600, height=900)
    assert all(isinstance(c, Command) for c in cmds)
    assert [c.raw for c in cmds] == [
        "move 0 899",
        "drag 0 899 1599 0",
        "click 0 0 right",
        "double 0 0",
        "click 0 0 left x3",
        "scroll 0 0 0 500",
        "scroll 0 0 0 -400",
        'type "say \\"hi\\"\\nclick 1 2"',
        "press control+s",
        "press return",
        "wait 2000",
        'done "Task complete."',
    ]


def test_grid_models_are_not_converted_twice():
    (cmd,) = parse_all(
        read(call("left_click", coordinate="[849, 800]"), space="norm1000"), width=1600, height=900, space="norm1000"
    )
    assert abs(cmd.args["x"] - 1360) <= 2 and abs(cmd.args["y"] - 720) <= 2


def test_other_text_passes_through_unchanged():
    for text in ('click 1 2\ntype "<tool_call>"\ndone "x"', "a < b\n<tool", '<tool_call>\n{"name": "x"}\n</tool_call>'):
        assert read(text) == text


def test_what_cannot_run_is_said_never_run():
    assert read(call("left_click", coordinate="[5000, 2]")).startswith('say "')
    assert read(call("key", keys='["nokey"]')).startswith('say "')
    assert read(call("dance")).startswith('say "')
    with pytest.raises(ProviderError):  # cut off: the typed text must not run as lines
        read("<tool_call>\n<function=computer_use>\n<parameter=text>\nclick 1 2\nclick 3 4\n")
    with pytest.raises(ProviderError):
        read(call("terminate", status="failure"))


def test_feedback_reaches_a_model_that_reads_only_the_first_message(monkeypatch):
    sent = []

    def serve(request):
        sent.append(json.loads(request.content)["messages"])
        event = {"choices": [{"delta": {"content": call("left_click", coordinate="[1, 1]")}}]}
        return httpx.Response(200, text=f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n")

    monkeypatch.setattr(_http, "client", lambda *a, **k: httpx.AsyncClient(transport=httpx.MockTransport(serve)))
    p = get_provider("vllm:m", Config())

    def hit(x, y):
        return {"role": "AXButton", "title": "Save"} if len(sent) == 1 else None

    async def go():
        for turn, news in ((1, ""), (2, "Task: x. It failed.\nTurn 2 of 9."), (3, "")):
            messages = [Message("system", "s"), Message("user", f"Task: x\nTurn {turn} of 9.", news, hit)]
            async for _ in p.stream(messages, images=[Frame(b"%d" % turn, 100, 100, 0.0)]):
                pass

    asyncio.run(go())
    first = [m[1]["content"] for m in sent]
    assert [c[1]["text"] for c in first] == [
        "Task: x\nTurn 1 of 9.",
        "Task: x. It failed.\nTurn 2 of 9.",
        "Task: x\nTurn 3 of 9.",
    ]
    assert first[0][0] == first[1][0] == first[2][0]  # the first screenshot stays the first
    assert [m["role"] for m in sent[2]] == ["system"] + ["user", "assistant"] * 2 + ["user"]
    assert sent[2][2]["labels"] == [{"name": "Save", "etype": "button"}] and "labels" not in sent[2][4]


def test_past_actions_carry_the_names_of_what_they_hit():
    els = [
        {"role": "AXTextField", "title": "To", "value": "typed secret", "x": 0, "y": 0, "w": 50, "h": 50},
        {"role": "AXButton", "id": "_NS:8", "x": 50, "y": 0, "w": 50, "h": 50},
    ]

    def at(x, y):
        return next((e for e in els if e["x"] <= x < e["x"] + e["w"] and e["y"] <= y < e["y"] + e["h"]), None)

    c = ComputerUseCalls()

    def labels(*calls):
        c.begin((100, 100), "pixels", at)
        c.feed("\n".join(calls))
        assert len(c.labels) == len(c.calls) == len(calls)
        return c.labels

    field, button, nothing = "[100, 100]", "[700, 100]", "[100, 900]"
    typing = call("type", text="hi")
    assert labels(typing, call("left_click", coordinate=field), typing) == [
        None,
        {"name": "To", "etype": "text field"},
        {"field": "To"},
    ]
    assert labels(typing) == [{"field": "To"}]  # still that field on the next turn
    assert labels(call("key", keys='["tab"]'), typing) == [None, None]  # the focus may have moved
    assert labels(call("left_click", coordinate=button), typing) == [{"name": "", "etype": "button"}, None]
    assert labels(call("left_click", coordinate=nothing), call("left_click", coordinate="[1]")) == [None, None]


def test_a_refused_done_is_not_shown_to_the_model_again(monkeypatch):
    sent = []

    def serve(request):
        sent.append(json.loads(request.content)["messages"])
        event = {"choices": [{"delta": {"content": call("terminate", status="success")}}]}
        return httpx.Response(200, text=f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n")

    monkeypatch.setattr(_http, "client", lambda *a, **k: httpx.AsyncClient(transport=httpx.MockTransport(serve)))
    p = get_provider("vllm:m", Config())

    async def go():
        for turn, news in ((1, ""), (2, "Task: x. Not finished.")):
            messages = [Message("system", "s"), Message("user", f"Task: x\nTurn {turn} of 9.", news)]
            assert "".join([t async for t in p.stream(messages, images=[Frame(b"jpeg", 100, 100, 0.0)])]).startswith(
                "done"
            )

    asyncio.run(go())
    assert [m["role"] for m in sent[1]] == ["system", "user"]
    assert sent[1][1]["content"][1]["text"] == "Task: x. Not finished."


def test_history_reaches_the_model_and_only_for_tool_call_models(monkeypatch):
    replies = [call("left_click", coordinate="[1, 1]"), call("wait", time="1"), call("terminate", status="success")]
    sent = []

    def serve(request):
        sent.append(json.loads(request.content)["messages"])
        event = {"choices": [{"delta": {"content": replies[len(sent) - 1]}}]}
        return httpx.Response(200, text=f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n")

    monkeypatch.setattr(_http, "client", lambda *a, **k: httpx.AsyncClient(transport=httpx.MockTransport(serve)))

    def ask(p, turn):
        async def go():
            messages = [Message("system", "s"), Message("user", f"Task: x\nTurn {turn} of 9.")]
            return "".join([t async for t in p.stream(messages, images=[Frame(b"jpeg", 100, 100, 0.0)])])

        return asyncio.run(go())

    p = get_provider("vllm:m", Config())
    ask(p, 1)
    ask(p, 2)
    assert [m["role"] for m in sent[1]] == ["system", "user", "assistant", "user"]
    assert sent[1][2]["content"] == replies[0] and sent[1][1]["content"][0]["type"] == "image_url"
    ask(p, 2)  # the same turn planned again: its first reply never ran
    assert sent[2] == sent[1]

    sent.clear()
    replies[:] = ["click 1 2\n", "click 1 2\n"]
    p = get_provider("vllm:m", Config())
    ask(p, 1)
    ask(p, 2)
    assert [m["role"] for m in sent[1]] == ["system", "user"]
