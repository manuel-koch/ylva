# Styleguide

Authoritative UX/UI rules for the TUI and, where stated, the CLI. New or changed
dialogs, pages and widgets follow this guide so that equal things look and behave equally.

If a change needs a deviation, update this guide in the same commit and say why.

Colors are named functions in `src/theme.rs` (resolved per theme at draw time).

Never hard-code a color or cache one across a theme change. The only exemption is the colors
of syntax-highlighted code, which come from the highlighter theme.

## Colors

This table lists the colors that carry UX/UI meaning in dialogs and pages; it is not exhaustive.
`src/theme.rs` defines every color and is authoritative for the values.

| Meaning | Theme function | Use |
| --- | --- | --- |
| Primary text | `content_color` | Text the user acts on; the focused row |
| Secondary text | `muted_text_color` | Hints, legends, explanations, unfocused rows of a form page, footnotes |
| Heading | `popup_heading_color` | Section headings inside dialogs (bold) |
| Problem or warning | `warning_color` | Validation errors, failures, anything the user must fix or know |
| Tool name | `tool_bubble_foreground_color` | The name of a tool, wherever it is shown as text |
| Tool bubble frame | `tool_bubble_border_color` | Borders of tool bubbles |
| Dialog frame | `popup_border_color` | Border of dialogs |
| Positive/negative buttons | `approve_background_color`, `deny_background_color` | Confirm and Deny buttons |
| Navigation buttons | `navigation_background_color`, `navigation_hover_background_color` | Buttons that only move to another view (`[ ← Back ]`, `[ ⇢ Go to agent ]`) |
| Chat error line | `error_color` | Errors that are part of the conversation transcript |

Rules:

- Color never carries meaning alone; a glyph or wording repeats it.
- Problems inside dialogs and pickers use `warning_color`, not `error_color`.
- In dialogs and pickers secondary text is muted, not dimmed or underlined. Transcript elements
  (thinking and tool bubbles, chat) may use `Modifier::DIM`, and tool bubbles underline their
  section labels (`Arguments:`, `Result:`, `User answered:`). Underline marks labels only, never
  values or interactive text.
- A collapsed `bash` bubble shows its optional label below the title, using the same
  text color as the expanded `Label` section. Long labels wrap at word boundaries,
  splitting only words that exceed the available width; errors follow the label.
- The clarify banner is a transcript element, not a dialog: it may use `Modifier::DIM`.
  Numbered choices wrap to the available width, with continuation rows indented when space permits.
  Clicking choice text on any row selects the complete choice. Overflow scrolls vertically; the
  rightmost column is reserved for scroll indicators.

## Tool and subagent durations

- Completed tool bubbles and Agents popup rows omit unavailable durations,
  including never-started runs, rather than displaying zero. A measured zero is
  displayed. Running rows retain live elapsed estimates.
- Completed durations keep the existing UI rounding; the model-facing value is
  truncated to whole milliseconds and can differ by one millisecond.

## Message bubbles

- A message from another agent is a bubble with a left border in `notice_color`. Its title is a
  bold `Message from parent:` or `Message from subagent:` in `notice_color`, followed by the bold
  white `<label> (<short run id>)` (no subject for the parent). The body is rendered as Markdown,
  indented two columns past the title like an expanded tool bubble's body.
- A received message the model has not seen yet is shown below the conversation content as a dimmed
  bubble titled `▶ Message from <sender>: <label> · queued`. Clicking its title or left border
  toggles it to `▼` and reveals the same Markdown body as a committed message, with dimmed styling
  and the `· queued` suffix retained. At injection time it becomes the regular bubble at the
  transcript tail, preserving its identity and expansion state and losing only the queued styling.
- The sending `steer_subagent` / `message_parent` bubble uses the same layout in
  `tool_bubble_border_color`: `Message to subagent: <label> (<short run id>)` or
  `Message to parent: waiting up to Ns for a reply`, without the generic tool chrome and without a
  duration marker (the call only hands the message over, so its run time says nothing about when the
  recipient handles it).
- Sent and received inter-agent messages start collapsed (`▶`) by default; so do sent messages on
  replay. Clicking the title or left border toggles them. Expanded (`▼`), they show the Markdown
  body. Sending failures, denials and no-reply outcomes remain visible when collapsed.
  `[tui] auto_expand_inter_agent_messages = true` starts messages expanded instead.
- The `<label> (<short run id>)` form (label plus the first eight characters of the run id) is also
  the title argument of `steer_subagent` / `get_subagent_status`; an id that is not a tracked
  subagent stays the raw UUID.
- A board change by a subagent or the harness is a regular tool bubble in the root transcript, one
  per change; a root-authored change gets none, since its `board_write` tool bubble already shows
  it. The expanded `board_write` tool bubble lists multiline arguments such as `text` only as body
  sections, not again under `Arguments:`; that `text` section renders as markdown (soft breaks
  join). The `board_write` title shows `<key> · <status>` for a non-open status or `· deleted` (no
  revision, which is only known from the result), built like the Board Update title. The board
  update bubble follows the tool-bubble styling, focus and expand/collapse (keys and mouse).
  Collapsed it is only the title row, e.g.
  `▶ Board Update (subagent a9bd70d7) result.count_docs r2 · done`; the author is `harness` or
  `subagent <short run id>`, a deletion adds `· deleted` and a non-open status `· <status>`.
  Expanded (`▼`) it also shows the full entry text as markdown and the `status` pair. It starts
  collapsed, also when replayed.
- The `/board` popup is modal and uses the Agents popup's rect: the input box's left edge and
  width, its bottom edge directly above the input, as tall as its text needs (plus border and
  one-cell padding) up to the shared cap of two thirds of the space above the input, with a
  scrollbar when it overflows.
  Its header reads `Revision N · n/<entry cap> entries · b/<byte cap> bytes`, using the current
  board limits. Entries are listed in descending revision order, the most recently updated first.
  Each entry shows
  `<key> · <status>[ (<claimant>)]`, a muted `<author> · r<revision> · <timestamp>` line and the
  entry text rendered as Markdown. An empty board shows `The board is empty.`. Dragging with the
  left button selects popup text like the Status popup (selection background `chat_selection_bg`);
  release copies a non-empty selection to the clipboard.

## Conversation layout and rendering

- The TUI has a scrollable conversation, a variable-height input capped at one third of the
  terminal height, a `─` separator and a dynamic footer; there is no sidebar. The input looks like
  a sent user message: a colored left border, no full frame or `Input` title, with word wrapping.
- Tool approval displays a title and action-button row above the input, with the denial reason
  entered below the buttons. Its regular footer remains below the input. A prompt waiting for a
  typing pause is indicated in the footer as `⏳ N prompt(s) waiting (finish typing)`.
- An empty conversation shows a centered Ylva wordmark, version and git commit on one line, and
  profile on the next. A compaction divider reads `── compaction · N messages summarized ──`.
- Assistant and user messages, clarify questions, context and answers render Markdown. Fenced
  code is dim, syntax-highlighted when tagged, and does not reflow; tabs use four-column stops.
  Nested lists are indented, and tables fit the bubble width, character-wrapping unbroken cells
  when needed. Display widths respect wide Unicode. Unsupported links, images and HTML degrade
  to plain text rather than dropping content.
- Thinking uses a dim-blue bordered Markdown bubble before the reply and starts expanded. Its
  title shows elapsed time while streaming and the final duration on completion. Interleaved
  thinking, reply and tool calls remain separate bubbles in order.
- A collapsed tool bubble shows its title, main argument and optional label, with duration
  right-aligned; truncate the left side with `…` before the duration. While an abortable tool
  (`bash` or `board_wait`) runs, its title row also shows a `[ ⊘ ]` icon button immediately
  left of the right-aligned duration (`… {args} [ ⊘ ] 12s`), in both collapsed and expanded
  form. Reserve the button and one gap column before truncating the argument; the duration
  remains rightmost. Normal button text uses `deny_background_color`; hover uses
  `button_text_color` on `deny_hover_background_color`. An expanded bubble shows
  the main argument, underlined `Arguments:` and `Result:` sections, call-specific sections,
  and finally `Output:` or `Partial output:` when truncated. Expansion first displays
  `Expanding…` on the title. TUI path labels use `~` for the home directory.
- Clicking `[ ⊘ ]` opens a confirmation prompt titled `Abort {tool}` in the lower TUI region,
  directly above the input like a tool-approval prompt. It reserves two rows there rather than
  covering the conversation, including the running tool being cancelled. It offers `[ ✗ Abort ]`
  (discard/abort role) and `[ ← Back ]` (navigation role), with compact labels when space is
  constrained. The input accepts an optional abort reason and shows `Optional reason, used only by
  Abort…` when empty. Opening moves any existing draft into the prompt and clears the input;
  closing without confirming restores that draft. The prompt is bound to the call it opened for
  and closes when that call reaches a terminal state.

## Inline completion

- The candidate popup is non-modal: the draft remains active. It spans the input width with its
  bottom edge directly above the input. Its frame title names the generic feature, always
  `Completion`, never one candidate source. Each source instead contributes a non-selectable section
  heading above its rows — bold `popup_heading_color`, indented one column like the `/models` group
  headings; the skill-reference heading is `Skills`. Candidate rows show the candidate name only,
  without approval labels; when the name cannot fit, elide it with `…` while retaining its full name
  for selection and insertion. A separate lower section shows the selected candidate's
  terminal-safe muted description, up to three lines, and updates with the selection. A divider
  separates it from the candidate list. When available height permits, reserve at least two
  candidate and two description rows; if the shared panel cap would otherwise hide the description,
  this non-modal popup may use all rows above the input. In more constrained space, prioritize
  candidate rows and reduce the description or omit it and the divider together. Use the available
  description width before truncating at a grapheme boundary with `…` rather than cutting a glyph.
  Left-drag selects visible description text; release copies a non-empty selection to the clipboard,
  as in other popups.
- Selection is foreground-only: a bold `content_color` row and `▸` marker, with no row background
  or reverse video. Overflow scrolls with a scrollbar and the selected row stays visible.
- A popup with no visible candidate row shows resize guidance and the footer warns to widen the
  terminal, prioritizing the warning over selection hints at narrow widths; an invisible row cannot
  be accepted. `esc` still dismisses completion, while plain `enter` retains normal send/steer
  behavior when the selected row is unusable.
- With a usable selection, `↑`/`↓` select without wrapping, `tab` or plain `enter` inserts the
  selected text without sending, a single click selects, and a double-click accepts. `esc` dismisses
  without clearing the draft, unlike slash suggestions. Higher-priority dialogs and prompts retain
  their controls; see [completion keys](./keybindings.md#inline-completion).

## Model and session pickers

- The `/models` list uses the space above the input. `Engines`, `Favorites` and `Models` are
  non-selectable bold headings in `popup_heading_color`; favorites carry `⚑` without shifting
  model-name alignment. Model names are bold; the active model's identity is bold green. The title
  shows the row count, or `(visible/total)` when filtering hides rows.
- When any visible model label does not fit on one line, all visible models use an elided identity
  row and an indented detail row. Context counts use decimal `K`/`M`, rounded to one decimal
  without a trailing `.0`; advertised image/file input uses `[I]`, `[F]` or `[IF]`. Unknown or
  text-only modalities have no marker. The scrollable info area shows the full selected identity
  and parameters, plus the compaction preview. Catalog-setting warnings and a compaction window
  mismatch use warning color and explanatory text, not color alone.
- The parameter popup shows labelled values and directional glyphs only where a value can move.
  Named-engine rows include a `[ Reset ]` action, disabled when the draft matches its baseline.
  The save page gives controls their rows first and uses the remaining scrollable info area (at
  least three rows) for the file, table preview and re-trust guidance.
- The session picker is titled `Sessions`. It shows local date and UTC offset before the sanitized
  title, using `Untitled` for an empty title. Below the buttons, a muted detail area shows the full
  session ID, turns, board and tool counts when space permits; wrapped tool counts are indented and
  end in `…` if they do not fit. Resume and Clone use confirm styling; Delete uses discard styling.
  Controls appear only in the TUI footer, while the popup shows status or errors as needed.

## Agents popup

- Show a modal tree, one row per agent, ordered root, running oldest first, queued, then finished
  newest first (replayed runs last). Each row has the focus marker, viewed-agent marker, elided
  label, status glyph, tool count and elapsed time; the last three are flush right, three spaces
  apart. The root uses its title or `Root (main conversation)`; subagents use their label and short
  run ID. Queued rows are not selectable. The glyph vocabulary is in [Glyphs](#glyphs).

## Status popup

`/status` (`ctrl-x s`) opens a modal popup for the viewed agent; keys are in
[keybindings](./keybindings.md#status-popup), the content in [features](./features.md).

- Frame: a full single-line border in `popup_border_color`, titled ` Status `, with one cell of
  padding. Its width is the terminal width minus three columns on each side, centered; it takes
  the conversation list's full height (80% of the terminal, at least 8 rows, before the list is
  laid out). Nothing is drawn below 30 columns or 8 rows. The footer hints are `↑/↓ scroll` and
  `esc close`.
- Sections: `Current setup`, `History` and `Context usage (…)` are bold headings in
  `popup_heading_color`, separated by one blank row.
- Setup rows are `label value` pairs: the label muted and padded to 16 columns, the value in
  `content_color`. Rows, in order: `Agent type`, `Engine` (only when set), `Provider`, `Model`,
  `Reasoning`, `Temperature` and `Max output` (each only when set), `Context window`, then
  `Tools (n)` and `Board (n)`.
- `Tools (n)` and `Board (n)` list their items comma-separated and word-wrapped at item
  boundaries; continuation rows leave the label blank so the values stay in one column. When
  either heading is wider than 15 characters, both labels widen to fit it. An empty list shows a
  `none` value. Tools are sorted by call count, then name, with the count in parentheses once
  used. Board entries read `<key> (<status>)` in descending revision order like the `/board`
  popup; the row is absent without a board.
- `History` rows are `YYYY-MM-DD HH:MMZ  <event>` text lines in `content_color`; wrapped rows
  hang under the event text. An `Average reduction` pair follows when there are two or more
  compactions.
- Context usage shows two bars of `█` segments, one per origin in the status segment palette and
  the free share as a dim `░` tail, each under a muted caption (`Relative to avail context size`,
  `Relative to used context size`). The table below has a bold header and one row per origin: a
  `■` marker in the segment color, the muted right-aligned `% window`, `% used` and `Tokens`
  columns; `% window` is dropped below 48 content columns. The free row shows `-` as used share.
  A finished subagent adds a muted note that its system prompt and tool schemas were not
  recorded.
- Overflowing content scrolls with the scrollbar from [Scroll indicators](#scroll-indicators),
  separated from the text by one blank column.
- Left-drag selects text with `chat_selection_bg`; release copies a non-empty selection to the
  clipboard, as in [Toasts, footer and selection](#toasts-footer-and-selection).

## Glyphs

| Glyph | Meaning |
| --- | --- |
| `▸` | Focused or selected row in a list, form page or dialog |
| `◂` `▸` around a value | The value cycles with `←`/`→` (`SMALLER_VALUE_GLYPH`, `GREATER_VALUE_GLYPH`) |
| `✎` | The text next to it is editable (`enter` or double-click starts editing) |
| `✗` | A problem line or hint (validation error, failure, warning, rejected action), in `warning_color` or, in the transcript, `error_color`; also the label glyph of a negative action button (`[ ✗ Cancel ]`) and a failed subagent run in the agents popup |
| `•` | A note (muted) |
| ` · ` | Separator between entries on one line (footer hints and status, e.g. `tokens · cost · usage`) |
| `↑` `↓` | Input and output token totals in the footer (`↑12.3K (66%) ↓2.4K`); the percentage after `↑` is the cached share of the input |
| `✓` | Confirming action label (`[ ✓ Grant ]`, `[ ✓ Apply ]`); a successful subagent run in the agents popup |
| `⟳` | Reload action label that refreshes from external state (`[ ⟳ Reload ]`) |
| `←` | Back or leaving action label (`[ ← Back ]`) |
| `⇢` | Action label that moves to another conversation (`[ ⇢ Go to agent ]`) |
| `≡` | A queued subagent run (tool bubble title, agents popup status) |
| Braille spinner | A running item (footer, tool bubble title, agents popup status) |
| `?` | An agent run waiting for user input (agents popup status, highlighted) |
| `⊘` | A cancelled subagent run (agents popup status); also the icon-only abort button on a running abortable tool bubble |
| `●` | The current or active item, in `active_model_color` (the viewed agent in the agents popup) |

## Focus and highlight

- Every slash overlay (command suggestions, `/session`, `/models` list, parameter popup and save
  page), the agents popup and every dialog highlight the focused row by foreground only: bold
  `content_color`, unfocused rows in their normal or `muted_text_color` text. They never use a
  background or reverse video for the focus highlight of a row. Hover feedback of buttons and
  value-cycle glyphs is a separate state and does use a background.
- Exactly one element has the focus. The focused row carries the marker glyph.
- Hover and focus are two separate states, and the most recent input wins: a pointer move onto a
  widget shows its hover style and a `tab` / `shift-tab` moves the focus and clears the hover, even
  while the pointer rests unmoved over the previous widget. Hover shows again only after the
  pointer moves. A hovered button therefore loses its highlight when `tab` moves the focus away.
- A control that is disabled stays visible and says why next to it or in the notes.

## Keyboard

| Key | Behavior |
| --- | --- |
| `↑` `↓` | Move over the rows only; never reach the buttons; no wrapping |
| `tab` / `shift-tab` | Cycle first row → primary button → further buttons when offered → secondary button |
| `←` `→` | Cycle the value of the focused row (`◂ value ▸`), wrapping |
| `space` | Toggle or cycle the focused row's value |
| `enter` | On a row: start editing its text, or activate it; on a button: activate it |
| `esc` | Leave the innermost layer; while editing, restore the previous value |
| `ctrl-c` | Same as `esc` in dialogs; never quits from inside one |
| `pgup` `pgdn` `home` `end`, mouse wheel | Scroll content that does not fit |

Rules:

- No single-letter shortcut for something a value cycle or `enter` already does; shortcuts are
  not discoverable. Every action is reachable with the keys above.
- While text is edited, typing, `←` `→` `home` `end` (move the caret), `delete`, `backspace`,
  `ctrl-u` (clear), `enter` (keep) and `esc` (restore) apply; `↑` `↓` `tab` and the other
  navigation keys are inactive. `←` `→` move the caret, never cycle a value.
- Mouse: a click on a row focuses it and, for cyclable values, cycles it; a double-click on text
  marked with `✎` starts editing it; a click on a button activates it. Everything on the keyboard is
  reachable with the pointer and vice versa.
- Exception: the approval and clarify prompts. There `esc` only removes button focus (clarify also
  clears the input) and never decides; `ctrl-c` denies the tool or aborts the clarify. A stray `esc`
  must not approve, deny or abort pending work.
- Every key is listed in [keybindings](./keybindings.md) in the same commit.

## Dialogs and pages

- Dialogs are framed with a full single-line border in `popup_border_color` and
  titled with a short noun phrase padded by one space (` Grant similar calls `). The grant
  dialog, like the slash-command panel, spans the input's width and its bottom edge sits
  directly above it; only the space above the input is available to it.
- Padding: one blank column between the border and the content on the left and on the right; the
  right one carries the scroll indicator. No blank rows inside the frame except between sections
  and items.
- Sections use a bold heading in `popup_heading_color`, then indented muted or primary text.
  Typical order: items, explanation of choices, notes, buttons.
- Rows of editable items are separated by one blank line. Multi-line values hang under the first
  line, indented past the marker.
- Long text is word-wrapped to the dialog width, never cut; wrap to the dialog, not the terminal.
- Avoid resizing a dialog while the user works, because it flickers. Prefer to reserve the room
  that a choice or editing hint adds (see the grant dialog) so the layout stays still; resize
  only when reserving would waste a lot of space or the content itself changes.
- Content that does not fit scrolls (see [Scroll indicators](#scroll-indicators)); the buttons
  stay pinned below it.
- Too small a terminal shows a one-line hint in footer instead of a broken dialog; `esc` still
  works.
- Hints appear where they apply and only while they apply (for example the `*`/`?` wildcard hint
  while a `bash` rule is edited), muted, one sentence.
- Pages (such as the `/models` save page) follow the same rules inside the picker's frame: the
  focus uses the foreground-only highlight and the buttons sit in the last rows.
- Agent-triggered prompts (tool approval, clarify) take focus from an open user-opened popup
  (such as the agents popup) without asking. Once the last outstanding prompt is resolved,
  denied or cancelled, the popup returns with its selection and scroll preserved. It does not
  return if the user closed it, another popup is open by then, or the run was aborted; a prompt
  that arrives while the user is typing waits and leaves the popup open. A dynamic dialog that
  displaces a popup must follow this rule rather than dropping the popup silently.

## Buttons

- Written ` [ label ] `, with a leading `✓` for the confirming action, `⟳` for the reload action
  (`[ ⟳ Reload ]`, the grant dialog) and `←` for going back
  (`[ ← Back ]`); the label is a verb or a short verb phrase. One intentional deviation is the
  running tool bubble's `[ ⊘ ]` icon-only abort button: the glyph alone keeps the title row
  compact and reuses the established cancelled-run symbol, so it has no verb label.
- Normal: `approve_background_color` as foreground; hovered: `button_text_color` on the hover
  background; focused: `button_text_color` on the normal background, bold (`button_style`).
- Primary action first, secondary after it, separated by one space; buttons share a row and wrap
  to the next row on narrow dialogs rather than being cut.
- A disabled button is muted and not clickable; the reason is visible in the notes or problem
  lines.
- `tab` reaches buttons, `enter` or a click activates them, `esc` is the back action.
- A button that denies or discards something with consequences (such as cancelling a question,
  which gives no answer, or deleting a session) is labelled with `✗` and uses
  `deny_background_color`; `←` is only for leaving without consequence.
- A button that only navigates (back to the previous view, to another conversation) is neither
  confirm nor discard: it uses `navigation_background_color` and
  `navigation_hover_background_color` instead of the approve or deny colors, with the same hover and
  focus styles.
- Roles by color: approve = confirm, deny = discard or abort, navigation = move.

## Multi-value cycle input

- Shown as `◂ value ▸`; the value is a short lowercase noun and is padded to the longest value so
  neighbouring text does not move when it changes.
- `←` `→` and `space` on the focused row cycle it, wrapping; a click on the row or on a glyph
  steps it (the glyph steps in its direction). Hovering a glyph highlights it.
- The current value is always visible; all values are explained in the dialog (for example
  *Scope*) when their meaning is not obvious.
- The value does not change the row's color, so an unfocused row keeps the same look.
- A single-valued row shows the plain value without glyphs.

## Single-line text input

- Marked by `✎` before the text; the text is not underlined or boxed.
- Editing starts with `enter` or a double-click on the text; typing inserts at the caret, `←` `→`
  `home` `end` move it, `backspace` and `delete` remove, `ctrl-u` clears, `enter` keeps, `esc`
  restores the previous value. Pages with a permanent field (the engine name) edit as soon as it has
  the focus.
- The caret is the terminal's own cursor placed at the insertion point; no glyph is inserted, so
  the text never shifts. While a value is not edited the cursor is hidden.
- The input is validated live; an invalid value gets a `✗` problem line and blocks the confirming
  button. Show a hint (muted, one sentence) while editing when the syntax is not obvious.
- Text wider than the dialog wraps (dialogs) or is truncated with `…` (pickers); it is never cut
  mid-glyph.

## Scroll indicators

- Content taller than its area scrolls, and a scrollbar occupies the rightmost content column:
  arrows at both ends and a thumb in `chat_scrollbar_color` (the track is dimmed).
- The thumb size and position follow the share of visible content; no scrollbar is drawn when
  everything fits.
- Wheel, `pgup`, `pgdn`, `home` and `end` scroll.
- Pinned parts (buttons, headers) never scroll away.

## Toasts, footer and selection

- A toast is a one-line framed message at the bottom right in `toast_fg_color` on
  `toast_bg_color`; this background is the exception to the foreground-only rule. A confirmation
  starts with `✓`, a rejected action with `✗` (`✗ Paste rejected: …`).
- The footer shows keybinding hints, separated by ` · `. Hints are shown whole: when the row is too
  narrow, trailing hints are dropped instead of being cut mid-word (only the first hint may be
  clipped). An alert hint (such as a terminal that is too small for a dialog) starts with `✗` and is
  bold in `deny_background_color`.
- The footer uses two rows, or three (status with the engine label right-aligned; readout
  right-aligned; hints) when the terminal is below 70 columns or the full readout does not fit
  beside the widest hints of the current state (the readout is shortened only after the switch); the
  choice does not depend on the current hints, so the height stays stable while typing.
- The status row right-aligns the viewed conversation's engine and model, with explicit reasoning
  effort when it fits. If the label is too wide, omit the provider first, then elide the beginning
  of the model if needed. The root view also shows running and queued subagent counts, omitting
  zero categories; the subagent view hides them.
- Costs use two decimals, join currencies with ` + ` and show a nonzero amount below 0.01 as
  `<0.01 USD`. No cost is shown before one is reported.
- The footer readout reads `↑12.3K (66%) ↓2.4K · 0.12 USD · 64.2K (45%)` (tokens, cost, context
  usage). Parts without a reported value are omitted. As the width shrinks the cached
  percentage is dropped first, then the tokens, then the cost; the context usage stays. At least
  three blank columns separate the hints from the readout; a readout variant that would leave less
  is dropped.
- Text selection (chat, clarify banner) is drawn with a background (`chat_selection_bg`, the
  banner's own selection color); selected text keeps its foreground. Selection is not a focus
  highlight.
- Every error or warning hint, in dialogs, the transcript, the footer and toasts, carries `✗`
  and states what is wrong and what to do.

## Wording

- Labels are short lowercase nouns for values (e.g. `one-time`, `temporary`, `persistent`) and
  sentence-case phrases for explanations, ending in a period when they are sentences.
- Count lines name what is counted (`2 more commands are already allowed …`).
- A problem line states what is wrong and what to do, in one sentence.
- The same concept keeps the same word in the dialog, the docs and the code
  (see [CONTEXT](../CONTEXT.md)).

## Recovery

- A failed action keeps the dialog open, shows the reason as a `✗` problem line and offers the
  next step; nothing the user typed is lost.
- Pending work (such as a tool approval) stays pending until the user decides.

## CLI

The CLI follows the TUI's vocabulary and problem style:

- A board change is one line: `[board] <author> <key> r<revision>[ <status>][: <excerpt>]`, or
  `[board] <author> <key> r<revision> deleted`; the excerpt is the entry text on a single line.
- Use the same words for the same concepts (grant scopes, engine, profile).
- A problem states what is wrong and what to do, in one sentence.
- Never rely on color alone, and keep output readable when piped.
- Problem lines on stderr start with `error:` or `warning:` instead of `✗`, so they stay greppable
  when piped.
