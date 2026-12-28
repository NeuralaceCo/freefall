# Changes in this branch

What was changed in Freefall for running it on our own vLLM model, why, and how to undo each one. Newest first.
"Undo" names the commit to `git revert`, or the code to change back.

## 2026-12-29

### The model gets the names of what it acted on (`c1e014b`)
- **What:** each past click or typed text goes back to the model with the element's name and type from the accessibility table, as `labels`.
- **Why:** the model was trained on "Clicked 'Save' (button)." and only saw "Executed left_click.".
- **Measured:** no gain in the made-up tests, which it already passed without names. Kept because it is the trained format.
- **Undo:** remove `_label` and `labels` in `providers/computer_use_calls.py`, `reply["labels"]` in `providers/openai_compatible.py`, and `element_at` in `types.py` and `brain/loop.py`.

### Feedback reaches the model (`c1e014b`)
- **What:** the first message now carries the newest turn's text, with feedback added to the task line. A `done` that Freefall refused is left out of the model's history.
- **Why:** this model's server reads the text of the first message only, so "the user said no" or "not finished yet" never arrived.
- **Measured on the real server, 12 tries each:** a refusal 0 to 12, not finished 0 to 12, a correction 0 to 12. Cost: the server re-reads the conversation each turn, about 0.2 s more on average over 12 turns.
- **Undo:** remove `restated` in `types.py`, `brain/loop.py` and `providers/openai_compatible.py`, and `ended` in `providers/computer_use_calls.py`.

### New wording for "the user said no" and "not finished yet" (`c1e014b`)
- **What:** plainer sentences, for every model, not only this one.
- **Why:** the model ignored the old ones even when they reached it.
- **Undo:** `NOT_APPROVED` in `server/dispatch.py` and "This is not finished yet" in `brain/loop.py`.

### "No, the other one" corrects the running task (`c1e014b`)
- **What:** a request that starts like a correction ("no, ...", "actually ...", "I meant ...") or ends in "instead" changes the running task. Any other request still waits its turn. English only.
- **Why:** everything said during a task was queued as the next task.
- **Undo:** remove `CORRECTION` in `tasks/queue.py`, its use in `server/session.py` (`start`), and `correct` in `brain/loop.py`.

## 2026-12-28

| Commit | What | Why |
|---|---|---|
| `e5d5656` | Settings > Safety > Safety checks turns every check off (on by default) | Too many prompts during tests |
| `f5972ff` | Confirmations count down 10 s, refused lines show in History, one more try another way after a no | A no ended the task without saying why |
| `5176cbf` | Wait for a closing window or a sliding space before the next picture | The model acted on a picture taken too early and clicked again |
| `8be1280` | Show the words so far instead of "Listening" | |
| `bd1bbe0` | Read `computer_use` tool calls written as text, and send earlier steps back | Every turn ran nothing |
| `c0e0cad` | Choose your own vLLM server in Settings or onboarding | |

## Decided, not built

- **Verifier:** start with Gemini 3.8 Flash. Qwen4 later, once checking works: beside the current model there are about 24 GiB free on the GPU, and the 35B FP8 build needs more.
