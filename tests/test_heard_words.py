"""The words so far while the user talks: `live.transcript` during push to talk."""

import asyncio
import json

import pytest

from freefall.server import session as session_module
from test_server import HEADER, client

SECOND = b"\x00\x10\x00\xf0" * 12000  # one second at 24 kHz, not silence


class STT:
    name = "fake:words"

    def __init__(self):
        self.calls = []

    async def transcribe(self, pcm, rate):
        self.calls.append(len(pcm))
        return "[BLANK_AUDIO]" if len(self.calls) == 1 else f"words {len(self.calls)}"


async def events(ws, wait=0.2):
    out = []
    while True:
        try:
            out.append(json.loads(await asyncio.wait_for(ws.recv(), wait)))
        except TimeoutError:
            return out


@pytest.mark.parametrize("local", [True, False])
def test_words_show_while_talking_only_with_speech_on_this_computer(monkeypatch, local):
    stt = STT()
    monkeypatch.setattr(session_module, "make_stt", lambda *a, **kw: stt)
    monkeypatch.setattr(session_module, "voice_stays_local", lambda cfg: local)

    async def run():
        async with client() as (ws, s):
            s.cfg.stt_early = "off"
            heard = []
            for seq in range(1, 13):
                await ws.send(HEADER.pack(2, 0, seq) + SECOND)
                heard += [e["data"] for e in await events(ws, 0.05) if e["type"] == "live.transcript"]
            return heard

    heard = asyncio.run(run())
    if not local:
        assert heard == [] and stt.calls == []  # a cloud service never gets the unfinished recording
        return
    # The first reading was only a noise tag: not shown.
    assert heard[0] == {"role": "user", "text": "words 2", "final": False}
    assert len(heard) == 11 and max(stt.calls) == session_module.HEARD_WINDOW
