# Changes in this branch

What was changed in Freefall for running it on our own vLLM model, why, and how to undo each one. Newest first.
"Undo" names the commit to `git revert`, or the code to change back.

## 2026-12-29

### Full control on Linux
- **What:** `freefall-linux --mode drive` moves the mouse and types in any app, on X11 and on GNOME with Wayland. It asks for a typed yes on every run. Questions during a task are desktop notifications.
- **GNOME add-on:** `freefall-linux setup-gnome` installs it; log out and in once. It says which app is in front, where its windows are and where the mouse is, and opens apps by name. Wayland gives an app no other way to learn these.
- **Stopping:** move the mouse, Ctrl+Super+Escape, or `freefall stop`. Super+Escape, the old stop shortcut, never worked on GNOME because GNOME uses it itself.
- **Faster and fuller element list:** elements are read eight at a time (0.4 s down to 0.12 s for a calculator). GTK 4's own role names and labels are understood, so text areas and menu items are listed with their names.
- **The brain waits up to 0.8 s for a Linux element list** instead of 0.3 s, so the model does not decide on an old one.
- **Text a keyboard may lack (é, 日本) is refused with a hint**, where GNOME dropped it and still said ok.
- **Undo:** in `runner.rs`, make `parse_args_with` refuse drive again. To remove the add-on, delete `~/.local/share/gnome-shell/extensions/freefall-windows@freefall` and `~/.local/share/applications/ai.freefall.app.desktop`. The wait is `wait_s` in `server/session.py`; the hints are in `DRIVE_HINTS` in `server/dispatch.py`.

### Saving a key no longer freezes Freefall (`fe5ac4e`)
- **What:** Freefall reads the focus in its own windows on the main thread.
- **Why:** a background check was reading the password field in Settings while Save closed the session. Each waited for a lock the other held, and the app froze for good. The bug was there before this branch.
- **Undo:** in `SecureFieldMask.swift`, make `probeFocused` call `focusedField(scope, liveAX)` again.

### A second model checks the work (`012212f`)
- **What:** Settings > Models > "Check the work with a second model", off by default. It looks at the screen after each action and before a task ends, through OpenRouter. The model is a text field: `deepseek/deepseek-v4.1-flash-1214` unless changed. While Safety checks is on, it also scores how risky an action is.
- **Why:** with our own server as the model, the check was the offline `local` one, which cannot see the screen and always answers "unsure".
- **Measured on drawn screens:** DeepSeek v4.1 Flash with a little thinking 93 of 96 right, about 1 s; without thinking 37 of 48; Gemini 3.8 Flash 46 of 48, about 3 s and 41 times the price per token. All 3 DeepSeek misses were finished tasks it was unsure about, never an unfinished one it called done.
- **Side effect:** every `structured:openrouter:` checker now thinks a little, also one set in the config file.
- **Undo:** turn the setting off. In code: `verifierOn`, `verifierModel` and `verifierSpec` in `AppState.swift`, "Second model" in `SettingsView.swift`, and `reasoning_required` in `decide/structured.py`.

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

- **Qwen4 as the second model:** later, on our own server. Beside the current model there are about 24 GiB free on the GPU, and the 35B FP8 build needs more.
