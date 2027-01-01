---
paths:
  - "crates/app/src/screen/**"
  - "crates/renderer/app/**"
  - "crates/renderer/components/**"
  - "crates/renderer/hooks/**"
  - "crates/renderer/pop-out/**"
  - "crates/renderer/stores/**"
  - "crates/renderer/window-manager/**"
  - "crates/shared/content/src/keybindings/**"
---
# Rule: one control for one job on every screen

The app has one part for each kind of control. A screen that builds its own looks right on the day it lands. What it lacks shows
later: a menu that is cut off, a shortcut nobody can change, a card that sticks to the pointer. The tests hold the shared parts and the
screens that use them today. Nothing sees a new screen that does without. How a screen crate is built is in `rust-screens.md`.

## The rule

Paths without a folder are in `crates/renderer/components/common/src/`.

**Menus and dialogs.**

- **A menu is drawn over the page.** Its `OverlayPopover` has `portal: true`, and its place comes from `PopoverOptions::FIXED`
  (`overlays/popover_position.rs`). Without these two, the defaults keep the menu inside its parent, where a scrolling list cuts it off. `KebabMenu` sets both itself.
- **A dialog is a `BaseDialog`** and a question is a `ConfirmDialog` (`dialogs/`). Whatever else covers the page calls
  `use_register_open_overlay` (`overlays/overlay_entry.rs`). Otherwise the card and the button of a toast over it take the clicks. Its X and Copy
  work over every dialog and picture.
- **A backdrop that closes on a click gets it from `use_backdrop_press`** (`backdrop_press.rs`), and any other listener for a click outside asks
  `is_press_on_toast` first. A toast lets the press through to what is under it, so without these a click on its text closes that. A menu needs neither.
- **Escape closes the innermost thing alone,** so a menu takes the key before the dialog around it hears it.

**Hints.**

- **Hover text is a `Tooltip`** (`overlays/tooltip.rs`), and no element of the page has a `title` attribute, but for the board's overlay for developers.
  The system's own hint comes late, and nobody who uses the keyboard sees it.
- It says what the control does not say already: no copy of a label, and no "Click to". A shortcut in it comes from the list of
  shortcuts and is not typed in, because people change them.

**Keys.**

- **A shortcut is an entry of `crates/shared/content/src/keybindings/registry.rs`,** and a screen hears it through
  `use_keybinding` (`crates/renderer/hooks`). A listener of its own is in no list, so nobody can see, change or compare its keys.
- **The id has to be one of the list.** `effective_combo` answers an unknown one with an empty text, so a typing mistake is a dead
  shortcut without an error.
- **The keyboard picks a card up only after Tab reached it.** `provide_drag_help` sees to that, and each page's root calls it, as
  `crates/app/src/screen/app.rs` does. Without it `DragArea` lets Enter pick up whatever has the focus.

**What moves.**

- **A mark of an agent's state is `ActivityMark`,** and `agent_activity_mark` (`crates/renderer/components/board/src/activity/agent_wait.rs`)
  picks it. Never draw a second one or sort the states again.
- **An icon that turns into another element stands in an `IconSlot`** (`badges/icon_slot.rs`). Without it a click that began on the old one is lost.
- **Coming back is no entrance.** A window or a list that a project switch brings back uses `skip_enter_animation` or `skip_enter`, and a number that
  switches to another task or project gets a new `reset_key`.

**The board while a task goes to Done.** Tasks enter the store through `apply_task_list` (`crates/renderer/stores/board/src/board/lane_pins.rs`),
and lanes are drawn from `lanes_of` of the board. A second way in shows the moving card in its old column for a moment.

**Toasts** (`crates/renderer/stores/app/src/toasts.rs`).

- One tells what the user cannot see on the screen. A success that shows needs none.
- A button belongs to a toast that stays. The type sees to that when a toast is made. `update_toast` can still give one to a toast that closes by itself. Never do that.
- A question to the core that failed is told with `ipc_failure_toast_fields` (`crates/renderer/hooks/src/ipc_error.rs`), which adds that the error was reported.

**Settings** (`crates/renderer/components/settings/panel/src/settings/`).

- **A tab is built from `settings_card.rs`:** `SettingsCard` with tiles and rows such as `CardToggleRow` in it. Two to four short choices
  are a `CardChoiceRow`, and a longer list is a `Select`. A description is one sentence on one line.
- **A control saves in the scope of its tab.** You choose it by hand with `use_scoped_update`. `setting_props!` gives only the texts of the tile and the id its
  search goes by. A setting of a project on a tab that works without one is saved nowhere.
- **A text is saved when it is left or Enter is pressed** (`SettingTextInput`), not with each key. A save writes the settings file.
- **A new notification gets its row** on the Notifications tab, or nobody can turn it off.

**The smallest window is 964 by 600.** A row that is always there has to fit into it. Nothing can be reached by hovering alone, and a hovered row
never looks like the chosen one.

## Enforcement (self-maintaining)

- **Test:** `crates/port-tools/screen-tests/` holds the behavior of the shared parts and of the screens that use them: `tooltip.rs`,
  `combobox_portal_clipping.rs`, `board_keyboard_drag_intent.rs`, `toast_behavior.rs`, `toggle_card.rs`, `activity_marks.rs`.
- **Test:** `each_setting_stands_on_a_tab_of_its_scope` of the settings panel compares each registered setting with its tab.
- **Compiler:** a toast needs a title and a message, `use_value_pulse` a `reset_key`, and `setting_props!` an id that exists.
- **Gap:** nothing fails on a new part that goes around these. `/code-review` looks for `title:` on an element, `add_event_listener` for a key,
  a menu without `portal`, a tab with rows of its own, and a `use_scoped_update` with another scope than the registry gives the setting.

## Scope

Screens under `crates/renderer/` and the page in `crates/app`. The parts in `crates/libraries/` know nothing of the app and need none of this. The original's rules have
the history: `ui-conventions.md`, `one-tooltip.md`, `popover-escapes-clipping.md`, `keybindings-registry.md`, `keyboard-drag-intent.md`,
`activity-marks.md`, `restore-no-animation-replay.md`, `board-completing-task-chokepoint.md`, `toast-shape.md`, `settings-card-design.md` and
`settings-tab-scope.md`.
