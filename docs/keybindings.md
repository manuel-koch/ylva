# Ylva agent-harness keybindings

Reference for Ylva's TUI keybindings. Dialog and picker key behavior follows the
[styleguide](./styleguide.md#keyboard).

Footer hints render each keybinding in bold and its action in normal text.
Multiple hints are separated by ` · `, for example:
`enter send · esc cancel · ctrl-c cancel & quit · F1 help`.

The footer layout is dynamic and adapts to the terminal width.

While a bounded continuation waits for an existing context summary, normal
interrupt controls and `/clear` remain responsive. `Compacting…` is scoped to
the displayed root/subagent conversation; successful summaries keep it active until
safe application, while failure, timeout, stop, and clear remove it.

While the main conversation is shown, the footer also reports separate
running and queued subagent counts in a compact label such as
`Subagents: 2 running, 1 queued`; finished subagents are not included.

When root and subagent tool approvals overlap, approving or denying one
restores the controls for another outstanding approval in its owning
conversation. The original draft returns after all approvals are resolved.

## TUI keybindings

| Key | Context | Action |
|---|---|---|
| `enter` | Root input focused, normal mode, no usable completion | Send message; queue steer if busy |
| `shift-enter` / `alt-enter` | Input focused | Insert newline |
| `home` / `fn-left` | Input focused | Move to start of line; if already at column 0, move to end of previous line |
| `end` / `fn-right` | Input focused | Move to end of line; if already at line end, move to start of next line |
| `esc` (×1) | Pending / Streaming, normal root input empty | Show `"Press again to cancel"` hint |
| `esc` (×2, same key, ≤ 2 s) | Pending / Streaming, normal root input empty | Interrupt conversation; TUI stays open |
| `ctrl-c` (×1) | Pending / Streaming, normal root input empty | Show `"Press again to cancel & quit"` hint |
| `ctrl-c` (×2, same key, ≤ 2 s) | Pending / Streaming, normal root input empty | Interrupt conversation, then quit TUI |
| `ctrl-c` or `esc` | Pending / Streaming, normal root input non-empty, no completion owner or higher-priority owner | Clear input field and exit history browsing (no interrupt); active completion handles `esc` first |
| `ctrl-c` (×1) | Idle, input empty | Show `"Press again to quit"` hint |
| `ctrl-c` (×2, same key, ≤ 2 s) | Idle, input empty | Quit TUI |
| `ctrl-c` (×1) | Idle, input non-empty | Show `"Press again to quit"` hint (draft is *not* cleared) |
| `ctrl-c` (×2, same key, ≤ 2 s) | Idle, input non-empty | Quit TUI, discarding the draft |
| `esc` | Idle, no completion or other higher-priority owner | Clear input field (no quit); also dismisses a pending `ctrl-c` quit confirm |
| `esc` | Help popup open | Close popup |
| `ctrl-c` (×1) | Help popup open | Show the quit/cancel hint |
| `ctrl-c` (×2, same key, ≤ 2 s) | Help popup open | Quit when idle; interrupt and quit while busy |
| Left-click inside popup | Help popup open | No effect (stays open) |
| Left-click outside popup | Help popup open | Close popup |
| `tab` / `shift-tab` | Approval sub-mode | Move focus between the Approve, Deny and Grant… buttons, plus the *Go to agent* button when the approval belongs to another conversation than the viewed one (none focused initially) |
| `enter` / left-click *Grant…* | Approval sub-mode | Open the grant dialog for similar calls |
| `↑` `↓` | Grant dialog | Move focus over the rows only |
| `tab` / `shift-tab` | Grant dialog | Cycle focus: first row → *Grant* → *Reload* (only while a save was refused because `grants.toml` changed on disk and not yet accepted) → *Back* |
| `←` `→` / `space` / click a row | Grant dialog | Cycle the focused row's selector (`one-time`, `temporary`, `persistent`) |
| `enter` on a row / double-click its rule (✎) | Grant dialog | Edit the row's rule: type at the caret, `←` `→` `home` `end` move it, `backspace` / `delete` remove, `ctrl-u` clears, `enter` keeps, `esc` restores; a single click on the rule only focuses the row |
| `pgup` `pgdn` `home` `end` / mouse wheel | Grant dialog | Scroll the dialog body when it does not fit the space above the input |
| `enter` / left-click *Grant* | Grant dialog | Approve the tool and create the selected grants; disabled (with a visible reason in the notes) while a rule edit is open, an answer is pending, nothing is selected, or a selected rule fails validation |
| `enter` / left-click *Reload* | Grant dialog | After a save refused because `grants.toml` changed on disk: accept the file as it is now (✓ toast); muted after use, a further failure re-offers it; nothing is saved and the approval stays pending; inert while a rule edit is open |
| `esc` / `ctrl-c` / left-click *Back* or outside | Grant dialog | Return to the approval prompt; while a rule edit is open, `esc`/`ctrl-c`/`Back` first end the edit restoring the previous rule instead of leaving the dialog |
| `enter` | Approval sub-mode, Approve focused | Approve the tool; text in the input field is left untouched |
| `enter` | Approval sub-mode, Deny focused | Deny the tool with the input text as the reason, then clear the field |
| `enter` | Approval sub-mode, no button focused | No effect (typed text never changes what a bare `enter` does) |
| `esc` | Approval sub-mode | Remove button focus; never approves or denies |
| `ctrl-c` | Approval sub-mode | Deny tool immediately without a reason, even with non-empty input; no confirmation, conversation interrupt, or quit |
| Left-click Approve / Deny | Approval sub-mode | Approve / deny (Deny uses the input text as the reason and clears the field) |
| `enter` / left-click *Go to agent* | Approval or clarify sub-mode, prompt belongs to another conversation | Switch to the conversation owning the prompt; the prompt stays pending and the draft is untouched |
| click choice text | Clarify sub-mode with choices | Copy the complete choice into the input field, including when clicking a wrapped row |
| `↑` / `↓`, `page-up` / `page-down`, mouse wheel over banner | Clarify sub-mode | Scroll the clarify banner |
| `tab` / `shift-tab` | Clarify sub-mode | Move focus between the OK and Cancel buttons, plus the *Go to agent* button when the clarify belongs to another conversation than the viewed one (none focused initially) |
| `enter` | Clarify sub-mode, OK focused | Send the current input as the clarify answer, then clear the field |
| `enter` | Clarify sub-mode, Cancel focused | Abort the clarify prompt; sends a tool error to the model |
| `enter` | Clarify sub-mode, no button focused | No effect |
| Left-click OK / Cancel | Clarify sub-mode | Answer with the input text / abort the clarify prompt |
| `ctrl-c` | Clarify sub-mode | Abort the clarify prompt; sends a tool error to the model |
| `esc` | Clarify sub-mode | Remove button focus and clear the input field (never aborts) |
| `F1` | Any | Toggle Help popup |
| `ctrl-x a` | Any (including approval, clarify and Help popup) | Toggle the Agents popup (from the Status popup it switches to the Agents popup); the draft is untouched |
| `ctrl-x s` | Any (including busy, approval, clarify and other popups) | Toggle the Status popup for the viewed conversation (same as `/status`); the draft is untouched |
| `↑` / `↓`, `page-up` / `page-down` | Agents popup open | Move the highlight (queued rows are skipped) |
| `enter` | Agents popup open | Switch to the highlighted conversation |
| `esc` / `ctrl-x a` | Agents popup open | Close popup |
| `F1` | Agents popup open | Switch to the Help popup |
| Left-click row | Agents popup open | Highlight; a second click within 250 ms switches |
| Mouse wheel | Agents popup open | Scroll popup |
| Left-click outside popup | Agents popup open | Close popup |
| `↑` (cursor on first rendered line) | Input focused, no completion owner or higher-priority owner | Load previous user message; save draft; cursor on the recalled message's first rendered line |
| `↓` (cursor on last rendered line) | Input focused, no completion owner or higher-priority owner | Load next user message; restore draft at newest; cursor on the recalled message's last rendered line |
| Any edit key while browsing | Input focused, no completion owner or higher-priority owner | Copy browsed entry to draft; exit browsing mode |
| `↑` / `↓` | Help popup open | Scroll help popup up / down one line |
| `←` / `→` | Help popup open | Scroll help popup left / right by 4 columns |
| `page-up` / `fn-up` | Any | Scroll chat up; when help popup is open, scroll popup up |
| `page-down` / `fn-down` | Any | Scroll chat down; when help popup is open, scroll popup down |
| Mouse wheel | Over input/chat; outside completion popup and higher-priority modal owners | Scroll input when over the input field, otherwise chat; when help popup is open, scroll popup (no focus needed) |
| Left-click on conversation scrollbar | Root or subagent conversation | Jump to the clicked position; top/bottom arrows jump to start/end; reaching the end re-enables auto-scroll |
| Left-click | Input focused | Move the cursor to the visible clicked character (input scrolling, word-wrapping, tabs, and Unicode display widths honored) |
| Left-drag | Input focused | Select text; click (no drag) just places the cursor |
| Left-click | Subagent-view header bubble | Toggle the header bubble expand/collapse state |
| Left-drag | Chat or subagent-view header bubble | Select visible text; release copies a non-empty selection to the clipboard |
| Left-click on tool bubble title / border | Any | Toggle tool bubble expand (`▼`) / collapse (`▶`); expansion shows `Expanding…` before body layout |
| Left-click `[ ⊘ ]` | Running `bash` or `board_wait` bubble | Open the `Abort {tool}` confirmation prompt above the input without emitting an abort; any existing draft moves into the prompt and the input is cleared |
| `enter` / left-click *Abort* | Abort prompt, Abort focused | Abort only the call the prompt was opened for; input text is sent as its optional reason, then the field is cleared. If that call already finished, close without sending anything |
| `tab` / `shift-tab` | Abort prompt | Move focus between *Abort* and *Back* |
| `enter` / left-click *Back* | Abort prompt, Back focused | Close without aborting and restore the draft moved out on open |
| `esc` / `ctrl-c` | Abort prompt | Close without aborting and restore the draft moved out on open; never stops the whole turn or quits |
| Other keys | Abort prompt | Edit the input field as the optional abort reason; they are not submitted as a prompt |
| Left-click on inter-agent message bubble title / border | Any | Toggle committed or queued message expand (`▼`) / collapse (`▶`); expansion shows `Expanding…` before body layout |
| Double-click on a `spawn_subagent` tool bubble's title | Any | Drill in to the subagent's conversation view (manual navigation; does not auto-return; still works after the subagent has finished) |
| `ctrl-x p` | Subagent drill-in view | Go back to the root conversation (does not cancel/interrupt the root agent's turn); restores the scroll position from before drilling in |
| Left-click `← Back` | Subagent drill-in view | Same as `ctrl-x p` |
| `ctrl-p` | Any other view | Forwarded to the input field (cursor up) |
| `esc` (input non-empty) | Subagent drill-in view | Clear the input field (same as elsewhere; does not navigate back) |
| `enter` | Subagent drill-in view | No-op; the subagent conversation doesn't accept input and Enter no longer steers the root agent from here (footer omits `enter send`) |

## Inline completion

Completion is available only for a freshly typed eligible `@` in the root draft, including while
busy. The input remains active; approval, clarify, pickers and other modal owners take precedence.
See [inline completion](./features.md#inline-completion) for trigger and matching rules and the
candidate sources.

| Key | Context | Action |
|---|---|---|
| `↑` / `↓` | Usable completion candidates shown | Move the highlight without wrapping |
| `tab` / unmodified `enter` | Highlighted candidate visible and usable | Replace the query with the candidate's insertion text; do not submit or steer |
| `esc` | Completion active, including when too small to display | Dismiss without changing the draft or caret; takes precedence over normal idle/busy Escape handling |
| Left-click / double-click | Visible candidate row | Select / accept the clicked candidate |
| Left-drag | Visible completion description | Select visible description text; release copies a non-empty selection to the clipboard |
| Mouse wheel | Over completion popup | Scroll candidates; keep the highlighted candidate visible |

An empty, dismissed, parked or unusable popup does not capture Enter. `shift-enter` and `alt-enter`
insert a newline, and `shift-tab` does not accept a candidate. Paste, history and subagent views do
not start completion.

## Status popup

| Key | Context | Action |
|---|---|---|
| `↑` / `↓`, `page-up` / `page-down`, `home` / `end` | Status popup open (`/status`) | Scroll the popup |
| Mouse wheel | Status popup open | Scroll the popup |
| `esc` / left-click outside popup | Status popup open | Close popup |
| Left-drag | Status popup open | Select popup text; release copies a non-empty selection to the clipboard |

## Board popup

| Key | Context | Action |
|---|---|---|
| `↑` / `↓`, `page-up` / `page-down`, `home` / `end` | Board popup open (`/board`) | Scroll the popup |
| Mouse wheel | Board popup open | Scroll the popup |
| `esc` / left-click outside popup | Board popup open | Close popup |
| Left-drag | Board popup open | Select popup text; release copies a non-empty selection to the clipboard |

## Slash-command overlay

| Key | Context | Action |
|---|---|---|
| `/` as the first character | Input focused | Open the command overlay; it narrows as more of the command is typed |
| `↑` / `↓` | Command overlay open | Move the highlighted command |
| `tab` | Command overlay open | Complete the highlighted command spelling, including aliases such as `/reset` |
| `enter` | Input holds a recognized command or a highlighted command suggestion | Run the selected command instead of sending the draft to the model (see [features](./features.md#slash-commands)) |
| double-click on a suggestion | Command suggestions shown | Same as `enter` on that suggestion |
| `esc` | Command overlay open | Close the overlay and clear the input (otherwise the still-matching draft would immediately reopen it) |
| `↑` / `↓` | `/models` picker open | Move the highlighted provider-connection/model |
| `page-up` / `fn-up` | `/models` picker open | Move the highlighted provider-connection/model up by a page |
| `page-down` / `fn-down` | `/models` picker open | Move the highlighted provider-connection/model down by a page |
| `Mouse wheel` | `/models` picker open | Move the highlighted provider-connection/model up / down |
| `left-click` on an entry | `/models` picker open | Highlight the provider-connection/model; does not switch until `enter` |
| double-click on an entry | `/models` picker open | Same as `enter`: open the parameter popup |
| `left-click` on a row / on its `◂` or `▸` / on `[ Reset ]`, `[ Save… ]` or `[ ✓ Apply ]` | `/models` parameter popup | Highlight the row / step that parameter smaller or greater / activate the button like `enter` |
| `left-drag` | Slash-command overlay open | Select visible popup text; release copies it to the clipboard. A drag stays within its region: the list rows or the footer text (e.g. the compaction preview) |
| any character / backspace | `/models` picker open | Insert into the draft (`/models <filter>`) and live-narrow the picker's already-fetched choices by engine name, provider connection, or model ID; no re-query |
| `ctrl-x f` | `/models` picker list or parameter popup | Save the highlighted provider-connection/model as a favorite, or remove it if already marked; does not switch models or edit parameter drafts. |
| `←` / `→` | `/models` picker list | Move the cursor in the filter draft (`/models <filter>`); only the parameter popup uses them to adjust values |
| `enter` | `/models` picker open | Open the parameter popup for the highlighted model; nothing switches yet |
| `esc` | `/models` picker open | Cancel without switching and clear the input |
| `↑` / `↓` | `/models` parameter popup open | Move between the parameter rows (context length, reasoning effort, output limit) |
| `←` / `→` | `/models` parameter popup open | Adjust the highlighted parameter: context length and output limit along the base-10 token ladder 1K…32K doubling, then 32K and 64K steps (capped at the catalog limit; see [model parameters](features.md#slash-commands)); reasoning effort through advertised values or separately labelled EdenAI unverified gateway overrides and the provider default, stopping at the ends. `◂`/`▸` beside a value mark the directions that can still move |
| `enter` | `/models` parameter popup open | On `[ Reset ]`: reload the draft from the engine's configured baseline and stay in the popup. On `[ ✓ Apply ]`: confirm the model and the edited parameters, activate the highlighted selection, and clear the input. On `[ Save… ]`: open the save page. On a value row: nothing |
| `tab` / `shift-tab` | `/models` parameter popup open | Cycle focus: value rows → `[ ✓ Apply ]` → `[ Save… ]` → `[ Reset ]` (named-engine rows only; skipped while the draft equals the configured baseline) |
| `esc` | `/models` parameter popup open | Return to the model list and discard the parameter edits |
| typing / backspace | `/models` parameter popup open | Ignored; the filter stays as it was |
| `tab` / `shift-tab` | engine save page | Move focus between mode, name, `[ Save ]` and `[ Save & apply ]` |
| `↑` / `↓` | engine save page | Move focus over the mode and name rows (no wrapping; never onto the buttons) |
| `←` / `→`, `space` | engine save page, mode focused | Switch between creating a new engine and updating the origin engine (when it is explicit) |
| typing / backspace / delete | engine save page, name focused | Edit the new engine's name at the caret |
| `left` / `right` / `home` / `end` | engine save page, name focused | Move the caret within the name |
| `enter` | engine save page | Commit only on a focused `[ Save ]` / `[ Save & apply ]` button; never from the mode or name fields |
| `esc` | engine save page | Return to the parameters page with the draft kept |
| `left-click` on a control | engine save page | Focus the name field; switch the mode (`◂ value ▸`); activate `[ Save ]` / `[ Save & apply ]` |
| `↑` / `↓`, page keys, mouse wheel | `/session` picker ready | Move the highlighted session |
| `tab` / `shift-tab` | `/session` picker ready | Move button focus between Resume, Clone and Delete (wraps; overrides mouse hover); every new open focuses Resume |
| `left-click` on button | `/session` picker ready | Activate Resume, Clone or Delete on the highlighted row |
| `left-click` on row | `/session` picker ready | Highlight only; `enter` confirms |
| double-click on row | `/session` picker ready | Same as `enter` with the focused button |
| `enter` | `/session` picker ready | Activate the focused button: resume the highlighted root, activate a new clone (rejected while root/subagent/compaction work remains), or delete it from disk |
| `esc` | `/session` loading or preparing | Cancel before activation and clear the draft; a durable clone is retained with an ID-bearing notice |
| ordinary typing/paste | `/session` picker open | Ignored, never submitted as a prompt |
| `/compact`, then `enter` | Root view | Snapshot a useful older completed prefix; retain the latest explicit task and following tail |
| `/compact`, then `enter` | Subagent view | Show an explicit root-only refusal; do not compact the hidden root |

During session preparation, rendering, help, interrupt, and quit remain
available; prompt submission and `/models`, `/clear`, `/compact` are blocked.
Session-picker presentation is specified in the
[styleguide](styleguide.md#model-and-session-pickers). Approval/clarify UI temporarily owns input
over an open picker, then restores the picker. Cancelled preparation cannot publish late. A clone
already created is kept and its ID is shown, including after terminal restoration on quit.

Only a second press of the *same* key confirms a pending double-press action.
Pressing the other key instead starts that key's own fresh confirm window
(and dismisses the one it replaced) — e.g. `esc` then `ctrl-c` never quits on
that `ctrl-c`, and `ctrl-c` then `esc` never quits on that `esc`; each key's
first press must be repeated to confirm its own action.

`shift-enter` / `alt-enter` rely on terminal-specific modified-key encodings.
The TUI enables the kitty keyboard protocol's `DISAMBIGUATE_ESCAPE_CODES` on
startup (pushed with the alternate screen and popped on exit) so terminals
that support it (iTerm2, kitty, WezTerm, …) send distinguishable CSI-u
sequences. Terminals that encode `shift-enter` as a line feed (such as Zed's
terminal) are normalized to the same newline action. Other unsupported
terminals may fall back to a plain `enter` and send the message.

## Process signals

An external SIGINT or SIGTERM (for example `kill -INT <pid>`) skips the
double-press rules above, whatever the focus:

| TUI state | Action |
| --- | --- |
| Idle | Quit at once |
| Pending, Streaming, ToolPending, clarify | Stop the agent; quit when it reports idle |
| Root idle, subagent still running | Stop the agent and its subagents; quit when idle |

Every signal quit prints the resume hint after the terminal is restored. A second
signal has no special handling. SIGHUP restores the terminal and exits
immediately, without the graceful stop path. See
[chat exit codes](cli-options.md#chat-exit-codes).

## Build info

The Help popup (`F1`) renders the `BuildInfo` values: version, git commit,
build timestamp, and build profile.
