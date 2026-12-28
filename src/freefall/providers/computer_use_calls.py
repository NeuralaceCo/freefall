"""Qwen-style `computer_use` tool calls written as reply text -> command lines.

Models fine-tuned for computer use (served by vLLM without a tool parser)
answer in their own format whatever the prompt says:

    <tool_call>
    <function=computer_use>
    <parameter=action>
    left_click
    </parameter>
    <parameter=coordinate>
    [849, 800]
    </parameter>
    </function>
    </tool_call>

Points are on a 0-999 grid over the screenshot. Any other text passes
through unchanged.
"""

from __future__ import annotations

import json
import math
import re

from ..commands import GRID, MAX_TYPE_CHARS, MAX_WAIT_MS, NORM1000, element_role, quote
from .base import ProviderError
from .gemini_computer_use import format_say, normalize_gemini_key

START = "<tool_call><function=computer_use>"
_END = re.compile(r"</function>\s*</tool_call>")
_PARAM = re.compile(r"<parameter=(\w+)>\n?(.*?)\n?</parameter>", re.S)
MAX_POINT = 999
# shortcut: small scroll values are wheel notches (what the models seen so far
# write), larger ones pixels; replace when a server states its unit reliably.
MAX_NOTCHES = 30
NOTCH_PX = 100
CLICKS = {
    "left_click": "click {} {}",
    "right_click": "click {} {} right",
    "middle_click": "click {} {} middle",
    "double_click": "double {} {}",
    "triple_click": "click {} {} left x3",
    "mouse_move": "move {} {}",
}
# Element roles (elements.py, without "AX") -> the types these models were trained on.
TYPES = {
    **dict.fromkeys(
        ("textfield", "textarea", "searchfield", "securetextfield", "field", "password", "password text"), "text field"
    ),
    **dict.fromkeys(("popupbutton", "combobox"), "combo box"),
    **dict.fromkeys(("button", "menubutton", "disclosuretriangle"), "button"),
    **dict.fromkeys(("menuitem", "menubaritem"), "menu item"),
    **dict.fromkeys(("radiobutton", "radio"), "radio"),
    **{t: t for t in ("link", "checkbox", "tab", "cell", "image", "slider", "heading")},
    "row": "list item",
    "statictext": "label",
}


class ComputerUseCalls:
    """One task's calls: `feed` streamed text, get text the command parser reads."""

    def __init__(self) -> None:
        self.pointer = (MAX_POINT / 2, MAX_POINT / 2)  # on the grid; scroll and drag start here
        self.field = ""  # the text field clicked last: what is typed goes there
        self.begin(None, "")

    def begin(self, size: tuple[int, int] | None, space: str, element_at=None) -> None:
        """A new reply, about a screenshot of `size`, read by a parser in
        `space`. `element_at`: types.Message."""
        self.size, self.space, self.element_at = size, space, element_at
        self.labels: list[dict | None] = []  # what each of `calls` acted on
        self.buffer = ""
        self.line_start = True
        self.calls: list[str] = []  # as the model wrote them, for the history
        self.ended = False  # it said the task is done

    def feed(self, text: str) -> str:
        self.buffer += text
        out = ""
        pos = 0 if self.line_start else self.buffer.find("\n") + 1 or len(self.buffer)
        while pos < len(self.buffer):
            head = "".join(self.buffer[pos:].split())
            if head and START.startswith(head):
                break  # may become a call: wait for more
            if head.startswith(START):
                end = _END.search(self.buffer, pos)
                if end is None:
                    break
                call = self.buffer[pos : end.end()].strip()
                self.calls.append(call)
                self.labels.append(self._label(call))
                out += self.buffer[:pos] + "\n".join(self._lines(call)) + "\n"
                self.buffer, pos = self.buffer[end.end() :], 0
                continue
            pos = self.buffer.find("\n", pos) + 1 or len(self.buffer)
        out += self.buffer[:pos]
        if out:
            self.line_start = out.endswith("\n")
        self.buffer = self.buffer[pos:]
        return out

    def finish(self) -> str:
        """What is left at the end of the reply. A cut-off call never reaches
        the parser: its typed text could read as command lines."""
        rest, self.buffer = self.buffer, ""
        if "".join(rest.split()).startswith(START):
            raise ProviderError("the model's reply ended in the middle of an action")
        return rest

    def _place(self, point: tuple[float, float]) -> tuple[int, int]:
        if self.space == NORM1000:
            return tuple(round(v * GRID / MAX_POINT) for v in point)
        return tuple(min(n - 1, round(v * n / MAX_POINT)) for v, n in zip(point, self.size))

    def _label(self, call: str) -> dict | None:
        """What a call acts on, by its name on screen: the model's history then
        reads "Clicked 'Save' (button)." instead of "Executed left_click."."""
        args = dict(_PARAM.findall(call))
        action, point = args.get("action", "").strip(), _point(args.get("coordinate"))
        if action == "type":
            return {"field": self.field} if self.field else None
        if action not in CLICKS or point is None or self.size is None or self.element_at is None:
            if action not in ("wait", "mouse_move"):
                self.field = ""  # a key or a drag may have moved the focus
            return None
        x, y = (min(n - 1, round(v * n / MAX_POINT)) for v, n in zip(point, self.size))
        el = self.element_at(x, y) or {}
        name = next((el[k] for k in ("title", "label", "placeholder", "help") if el.get(k)), "")
        etype = TYPES.get(element_role(el), "") if el else ""
        if action != "mouse_move":
            self.field = name if etype in ("text field", "combo box") else ""
        return {"name": name, "etype": etype} if name or etype else None

    def _lines(self, call: str) -> list[str]:
        args = dict(_PARAM.findall(call))
        action = args.get("action", "").strip()
        point = _point(args.get("coordinate"))
        if self.size is None or (point is None and (action in CLICKS or action == "left_click_drag")):
            return [_unsupported(action, "no usable coordinate")]
        if action in CLICKS:
            self.pointer = point
            return [CLICKS[action].format(*self._place(point))]
        if action == "left_click_drag":
            start = _point(args.get("start_coordinate")) or self.pointer
            self.pointer = point
            return ["drag {} {} {} {}".format(*self._place(start), *self._place(point))]
        if action == "scroll":
            amount = _number(args.get("pixels"))
            if amount is None:
                return [_unsupported(action, "no amount")]
            self.pointer = point or self.pointer
            if abs(amount) <= MAX_NOTCHES:
                amount *= NOTCH_PX
            return ["scroll {} {} 0 {}".format(*self._place(self.pointer), round(-amount))]  # theirs: positive is up
        if action == "type":
            text = args.get("text", "")
            chunks = [text[i : i + MAX_TYPE_CHARS] for i in range(0, len(text), MAX_TYPE_CHARS)]
            return [f"type {quote(c)}" for c in chunks] or [_unsupported(action, "no text")]
        if action == "key":
            keys = [normalize_gemini_key(k) for k in _keys(args.get("keys", ""))]
            if not keys or None in keys:
                return [_unsupported(action, args.get("keys", ""))]
            return [f"press {'+'.join(keys)}"]
        if action == "wait":
            seconds = _number(args.get("time"))
            return [f"wait {max(0, min(MAX_WAIT_MS, round((1 if seconds is None else seconds) * 1000)))}"]
        if action == "terminate":
            if args.get("status", "").strip() != "success":
                raise ProviderError("the model gave up: it reported that it could not finish the task")
            self.ended = True
            return ['done "Task complete."']
        return [_unsupported(action, args.get("text", ""))]


def _unsupported(action: str, detail: str) -> str:
    return format_say(f"The model asked for an action Freefall cannot run: {action or 'unnamed'} {detail}"[:300])


def _json(value: str | None):
    try:
        return json.loads(value or "")
    except ValueError:
        return None


def _number(value: str | None) -> float | None:
    n = _json(value)
    return n if type(n) in (int, float) and math.isfinite(n) else None


def _point(value: str | None) -> tuple[float, float] | None:
    p = _json(value)
    if not (isinstance(p, list) and len(p) == 2 and all(type(v) in (int, float) and 0 <= v <= MAX_POINT for v in p)):
        return None
    return p[0], p[1]


def _keys(value: str) -> list[str]:
    keys = _json(value)
    return [str(k) for k in keys] if isinstance(keys, list) else [k for k in value.strip().split("+") if k]
