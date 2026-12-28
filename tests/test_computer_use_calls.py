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
