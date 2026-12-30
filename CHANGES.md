# Changes in this branch

What was changed in Freefall for running it on our own vLLM model, why, and how to undo each one. Newest first.
"Undo" names the commit to `git revert`, or the code to change back.

## 2026-12-30

### Talking to Freefall on Linux (`7c87d7f`)
- **What:** hold Ctrl+Space on GNOME, say it, let go. Speech is turned into text on the computer with the same model as on the Mac (Parakeet), so it needs no key. The AppImage now has the speech engine; the model is a separate download (`freefall speech-model install parakeet:v3`).
- **Differs from the Mac:** the shortcut does nothing while a run is going, so a task cannot be corrected by voice yet.
- **The model loads in its own process on Linux too.** Loading it kept the brain from answering, and the run gave up after 5 s.
- **Undo:** remove `talk` and the `TALK` lines in `gnome-extension/extension.js`. For the rest: `voice.rs` and `listen` in `clients/core`, `wants_worker` in `audio/local_speech.py`, and `[local-stt]` in `build-appimage.sh`.

### A little window on Linux (`7c87d7f`)
- **What:** at the bottom left, during a run: what Freefall heard, whether it is thinking or working, and how it ended. It replaces the notification at the end.
- **Side effect:** GNOME cannot leave it out of the model's screenshots. Clicks go through it.
- **Undo:** remove the `Window` class in `gnome-extension/extension.js`.

### The second model gets the whole run (`7c87d7f`)
- **What:** with "is it done?" it now gets every action and how it went, up to three screenshots, the app in front with your notes for it, and the full item list. It also says why, and that goes back to the main model when the task is not finished.
- **Why:** it got the claim and one picture, so it could only check the claim, not the task.
- **Measured on drawn calculators, DeepSeek v4.1 Flash, 8 cases, 5 tries each:** 28 of 40 right before, 40 of 40 now, at about the same speed (median 1.1 s and 0.8 s). It used to accept a result after the user had corrected the task, and a task whose last step was missing.
- **Only for `structured:` checkers.** The offline check matches words in the text, so it keeps the short form.
- **Undo:** remove `full_context` in `decide/structured.py`.

## 2026-12-29

### Linux without a terminal, and without questions (`5567056`)
- **What:** the GNOME add-on has a top bar button: type a request, press Enter. The same menu has Stop and a Safety checks switch, on by default. In the terminal the switch is `--no-safety-checks`, with `--mode drive` only.
- **Why:** full control needed a terminal inside the desktop, and asked on nearly every click.
- **Off means off:** sends, deletes and payments are not asked about either.
- **Undo:** remove the `Button` class in `gnome-extension/extension.js`. For the switch: `safety_checks` in `clients/protocol/src/lib.rs` and `core/src/session.rs`, `no_safety_checks` in `core/src/runner.rs`.

### Clicks land in the right place on a scaled Linux display (`5567056`)
- **What:** at 150% every click landed at two thirds of its place. Positions now go out in pixels, and places the desktop refuses are reached with a relative move.
- **Why it asked so often:** the click hit the desktop, no app came to the front, and Freefall asks before a click on something it cannot name.
- **Undo:** make `pointer_scale` in `clients/linux/src/monitor.rs` return 1.0.

### Freefall's pointer shows in screen shares (`5567056`)
- **What:** on the Mac, people you share your screen with see the buddy and its pills. The model still does not, unless "Let the model see Freefall" is on. On GNOME a blue pointer follows the mouse during a run.
- **Side effects:** the pills show what you said and what Freefall asks, so people on the call see that too. On GNOME the blue pointer is also in the model's screenshots.
- **Undo:** on the Mac, `sharingType = .none` in `OverlayPanel` (`UI/Overlay.swift`). On Linux, remove `shell::follow` in `clients/linux/src/lib.rs`.

### Small model servers, and opening apps on Linux (`5567056`)
- **What:** two settings for a model server with a small context or one image per request. `max_elements` (150) caps the element lines per turn; `max_images` (0 = no limit) refuses a zoom that would add an image too many. With `max_elements = 40`, `max_images = 1`, `max_tokens = 400` and `reasoning_effort = "none"` a turn fits in 4,096 tokens.
- **Linux full control now tells the model about `open "Name"`.** Before, only the Mac did, so the model used the app search, which asks before Return.
- **`open` gives the keyboard to the app's window**, not to a tooltip it still had open.
- **Undo:** remove the settings from the config file; the defaults change nothing. The Linux wording is `_LINUX_OPEN` in `brain/prompt.py`.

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
