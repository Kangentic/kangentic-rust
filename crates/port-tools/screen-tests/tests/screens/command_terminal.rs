//! The Command Terminal: one panel for each project, with up to four terminals in it. What opens and hides it, how its terminals share the
//! room, what comes back after a restart, and what happens when a terminal starts, ends or is refused.
//!
//! `opening` has the button, the projects and the restart, `layout` the place and the tiles, `panels` all that lies in and around the panel.
use crate::runner::File;

mod common;
mod layout;
mod opening;
mod own_window;
mod panels;

pub const FILE: File = File::free(&[
    (
        "Command Terminal > Toolbar button > Command Terminal button is visible when a project is open",
        opening::button_with_a_project,
    ),
    (
        "Command Terminal > Toolbar button > Command Terminal button is hidden when no project is open",
        opening::no_button_without_a_project,
    ),
    (
        "Command Terminal > Transient Session - shared browser group > Background Session Indicator > icon shows idle activity while transient session is alive (bar closed)",
        opening::icon_shows_an_idle_terminal,
    ),
    (
        "Command Terminal > Transient Session - shared browser group > Overlay Header Controls > kebab menu renders with expected items",
        opening::menu_items,
    ),
    (
        "Command Terminal > Transient Session - shared browser group > Overlay Header Controls > the panel maximize button and Ctrl+Shift+M/W hotkeys toggle and hide the panel",
        opening::maximize_and_hide_keys,
    ),
    (
        "Command Terminal > Transient Session - shared browser group > Overlay Header Controls > a clean backdrop click hides the layer without killing the session",
        opening::click_beside_the_panel,
    ),
    (
        "Command Terminal > Cross-Project Transient Session Persistence > transient session survives project switch and reattaches on return",
        opening::survives_a_project_switch,
    ),
    (
        "Command Terminal > Cross-Project Transient Session Persistence > command bar overlay closes automatically on project switch",
        opening::closes_on_a_project_switch,
    ),
    (
        "Command Terminal > Cross-Project Transient Session Persistence > each project gets its own independent transient session",
        opening::each_project_has_its_own,
    ),
    (
        "Command Terminal > Cross-Project Transient Session Persistence > deleting a project kills its transient session",
        opening::deleting_a_project,
    ),
    (
        "Command Terminal > Multiple terminals > the toolbar button opens the panel and the app rail hides it; Add terminal lives at the head of the rail",
        opening::toolbar_opens_and_rail_hides,
    ),
    (
        "Command Terminal > Multiple terminals > a window titles itself from its own terminal's name once main pushes one",
        opening::titles,
    ),
    (
        "Command Terminal > Multiple terminals > stopping one of two terminals leaves the other visible and the layer open",
        opening::stopping_one_of_two,
    ),
    (
        "Command Terminal > Multiple terminals > stopping the last terminal hides the whole layer",
        opening::stopping_the_last,
    ),
    (
        "Command Terminal > Multiple terminals > a terminal main ends (a phone's Stop, its agent exiting) closes just its own window",
        opening::ended_by_the_core,
    ),
    (
        "Command Terminal > Multiple terminals > a terminal main ends to start again in its slot keeps its window and adopts the next terminal",
        opening::ended_to_start_again,
    ),
    (
        "Command Terminal > Multiple terminals > a respawn whose next terminal never arrives closes its window after the adopt timeout",
        opening::next_terminal_never_comes,
    ),
    (
        "Command Terminal > Multiple terminals > a respawn whose next terminal arrives before the adopt timeout keeps its window and shows it",
        opening::next_terminal_comes_in_time,
    ),
    (
        "Command Terminal > Multiple terminals > when main ends the last terminal, the layer hides as it does after Stop",
        opening::last_one_ended_by_the_core,
    ),
    (
        "Command Terminal > Multiple terminals > a terminal whose agent exits keeps its window until main announces the removal",
        opening::exit_before_the_removal,
    ),
    (
        "Command Terminal > Multiple terminals > a removal push for another project's terminal closes none of this project's windows",
        opening::removal_in_another_project,
    ),
    (
        "Command Terminal > Multiple terminals > a desktop Stop closes exactly its own window, even with main's removal push arriving mid-kill",
        opening::removal_while_stopping,
    ),
    (
        "Command Terminal > Multiple terminals > New terminal skips a slot a phone-started terminal already holds",
        opening::skips_a_held_slot,
    ),
    (
        "Command Terminal > Multiple terminals > New terminal disables when phone-started terminals fill the slots, with one window open",
        opening::slots_filled_from_a_phone,
    ),
    (
        "Command Terminal > Multiple terminals > New terminal disables at the cap (MAX_COMMAND_TERMINALS = 4) and says why",
        opening::four_are_the_most,
    ),
    (
        "Command Terminal > Window population reconciliation (per project) > the panel's place is global per terminal count: project B with two terminals opens at the two-terminal place set in project A",
        opening::place_holds_for_all_projects,
    ),
    (
        "Command Terminal > Window population reconciliation (per project) > returning to a project reopens a window per live session and reattaches without spawning",
        opening::returning_to_a_project,
    ),
    (
        "Command Terminal > Window population reconciliation (per project) > Changes shown in one project's slot-1 stays closed in another project's slot-1",
        opening::changes_of_one_project,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a persisted multi-window layout is trimmed to one window on first open",
        opening::saved_layout_without_terminals,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a hard reload with surviving PTYs restores a window per survivor and reattaches",
        opening::reload_with_running_terminals,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a layout saved before the panel (floating windows) opens tiled in the panel and reattaches",
        opening::saved_floating_windows,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > survivors are paired to their own slots, not to a position in a sorted list",
        opening::survivors_keep_their_slots,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a survivor is still recovered when a fresh spawn already tracked the project",
        opening::survivor_beside_a_new_terminal,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a window mounting with no pairing adopts the live PTY for its slot instead of spawning",
        opening::window_takes_the_running_terminal,
    ),
    (
        "Command Terminal > Window population reconciliation (restart and hard reload) > a background project keeps its surviving terminal",
        opening::survivor_in_another_project,
    ),
    (
        "Command Terminal > Restart restore > a panel opened during the restore waits, then attaches and starts nothing",
        opening::opened_during_the_restore,
    ),
    (
        "Command Terminal > Restart restore > an ordinary open shows no spinner",
        opening::no_spinner,
    ),
    (
        "Command Terminal > Restart restore > a terminal queued at the session cap keeps its window, under the launch overlay",
        opening::queued_terminal,
    ),
    (
        "Command Terminal > Restart restore > a terminal a restart just resumed shows the overlay, not its shell",
        opening::resumed_terminal_is_covered,
    ),
    (
        "Command Terminal > Restart restore > the panel reopens if it was showing at quit, flat, over what came back",
        opening::reopens_after_a_restart,
    ),
    (
        "Command Terminal > Restart restore > nothing came back: the panel stays hidden, starts nothing, and forgets it was showing",
        opening::nothing_came_back,
    ),
    (
        "Command Terminal > Restart restore > the panel records where it is showing as it opens and hides",
        opening::records_where_it_shows,
    ),
    (
        "Command Terminal > Restart restore > an open hidden while it waits on the restore is dropped, and the late answer shows nothing",
        opening::hidden_while_it_waits,
    ),
    (
        "Command Terminal > Restart restore > an open waiting on the restore is dropped by a project switch, and the late answer opens nothing",
        opening::project_switch_while_it_waits,
    ),
    (
        "Command Terminal > Restart restore > an open dropped by leaving its project is not revived by coming back before the answer",
        opening::back_before_the_answer,
    ),
    (
        "Command Terminal > Restart restore > pressing again after a hide starts a fresh wait, and the answer opens the panel exactly once",
        opening::pressed_again_while_it_waits,
    ),
    (
        "Command Terminal > Restart restore > a detached window opening while an open waits on the restore drops the open, and the answer shows no panel",
        opening::own_window_opens_while_it_waits,
    ),
    (
        "Command Terminal > Restart restore > a reopen dropped before the panel mounts leaves the next open to fade in",
        opening::dropped_reopen,
    ),
    (
        "Command Terminal > Restart restore > a resumed terminal whose agent is already on screen shows no overlay, and stays ready",
        opening::resumed_agent_on_screen,
    ),
    (
        "Command Terminal > Restart restore > a reopen that only focused the detached window leaves the next open fading in",
        opening::reopen_with_its_own_window,
    ),
    (
        "Command Terminal > Panel layout > terminals tile in the preset for their count, and re-tile when one stops",
        layout::tiles_for_each_count,
    ),
    (
        "Command Terminal > Panel layout > a terminal has no window controls, a panel never moved opens centered, and its text sits 8px in",
        layout::centered_with_its_text_inside,
    ),
    (
        "Command Terminal > Panel layout > the panel sits on whole pixels, so no terminal border is cut by its clip",
        layout::whole_pixels,
    ),
    (
        "Command Terminal > Panel layout > the panel moves by its header, and keeps and saves its place across a hide",
        layout::moves_by_its_header,
    ),
    (
        "Command Terminal > Panel layout > an edge drag resizes the panel and its terminal live, and the PTY resizes once, on release",
        layout::edge_drag,
    ),
    (
        "Command Terminal > Panel layout > a panel edge drag whose release went unseen ends where it stood: the gate frees, the box is kept and saved, and the terminal refits",
        layout::edge_drag_without_its_release,
    ),
    (
        "Command Terminal > Panel layout > Escape mid-resize puts the panel back where it started, saves nothing, frees the gate and leaves the panel open",
        layout::escape_while_resizing,
    ),
    (
        "Command Terminal > Panel layout > Escape mid-move puts the panel back where it started, saves nothing and leaves the panel open",
        layout::escape_while_moving,
    ),
    (
        "Command Terminal > Panel layout > each terminal count keeps its own place: a second terminal grows the panel around its center, and Stop brings the one-terminal place back",
        layout::place_for_each_count,
    ),
    (
        "Command Terminal > Panel layout > hiding the panel with its Hide button mid-resize frees the gate, so a later refit lands",
        layout::hidden_by_its_button_while_resizing,
    ),
    (
        "Command Terminal > Panel layout > hiding the panel with its panel.close shortcut mid-resize frees the gate, so a later refit lands",
        layout::hidden_by_its_keys_while_resizing,
    ),
    (
        "Command Terminal > Expand > Expand shows only beside another terminal, fills the panel, and Restore brings the grid back",
        layout::tiles::expand_and_restore,
    ),
    (
        "Command Terminal > Expand > two terminals tile at 1920, and the panel edge stops where they still fit side by side",
        layout::tiles::edge_stops_for_two,
    ),
    (
        "Command Terminal > Expand > expanded, the panel may shrink to one terminal; Restore grows it back to fit the grid and keeps that size",
        layout::tiles::shrunk_while_expanded,
    ),
    (
        "Command Terminal > Expand > Add terminal grows a panel too small for the next grid: wider for two, taller for three",
        layout::tiles::add_grows_the_panel,
    ),
    (
        "Command Terminal > Expand > a window too small for the grid keeps every terminal tiled, under the floor",
        layout::tiles::window_too_small,
    ),
    (
        "Command Terminal > Expand > a terminal the user expanded stays expanded when the panel grows",
        layout::tiles::stays_expanded,
    ),
    (
        "Command Terminal > Expand > a Running row expands its terminal, and its Stop ends it while the expanded one stays",
        layout::tiles::running_row,
    ),
    (
        "Command Terminal > Expand > a press on the seam that never moves leaves both terminals where they were",
        layout::tiles::seam_pressed_only,
    ),
    (
        "Command Terminal > Expand > a double-click on a dragged seam evens the two terminals, 50/50",
        layout::tiles::seam_double_click,
    ),
    (
        "Command Terminal > Expand > after a double-click evens the seam, a panel grown from its west edge fills with the terminals and the seam still drags its full range",
        layout::tiles::grown_after_a_double_click,
    ),
    (
        "Command Terminal > Expand > a panel grown from the minimum, where the floor evened the terminals, grows them evenly whatever the seam held before",
        layout::tiles::grown_from_the_minimum,
    ),
    (
        "Command Terminal > Expand > at the panel minimum the seam has no room, so it shows no resize cursor or line and takes no drag; with room it does again",
        layout::tiles::seam_without_room,
    ),
    (
        "Command Terminal > Expand > maximizing a panel the floor holds even grows its terminals evenly",
        layout::tiles::maximized_from_the_minimum,
    ),
    (
        "Command Terminal > Expand > a panel grown back from its minimum gives the seam its full range again, both ways",
        layout::tiles::seam_range_after_growing,
    ),
    (
        "Command Terminal > Expand > shrinking a panel with an uneven seam refits each terminal once on release, holds no frame mid-drag, and keeps the terminals filling it",
        layout::tiles::shrinking_with_an_uneven_seam,
    ),
    (
        "Command Terminal > Expand > growing a panel back keeps the terminals filling it and refits each once on release",
        layout::tiles::growing_back,
    ),
    (
        "Command Terminal > Expand > a seam drag whose release went unseen ends where it stood, and the seam takes the next drag",
        layout::tiles::seam_drag_without_its_release,
    ),
    (
        "Command Terminal > Expand > switching which terminal is expanded resizes nothing and holds no frame",
        layout::tiles::expanding_the_other,
    ),
    (
        "Command Terminal > Expand > Expand and Restore hold a terminal's output with its frame until it goes quiet, then draw it",
        layout::tiles::output_waits_with_its_frame,
    ),
    (
        "Command Terminal > Expand > a click right after Expand reaches the layout on screen: nothing holds the pointer",
        layout::tiles::click_right_after_expand,
    ),
    (
        "Command Terminal > Expand > Expand and Restore show at once, each terminal holding its frame, then the new one, with one PTY resize each",
        layout::tiles::expand_shows_at_once,
    ),
    (
        "Command Terminal > Expand > maximizing the panel shows at once, its terminals holding their frames, then the new ones, with one PTY resize each",
        layout::tiles::maximize_shows_at_once,
    ),
    (
        "Command Terminal > Panel place per shape > a terminal ended from outside the panel returns it to the one-terminal place saved earlier",
        layout::ended_from_outside_goes_back,
    ),
    (
        "Command Terminal > Panel place per shape > a terminal ended from outside the panel re-tiles the others as a layout change, each holding its frame",
        layout::ended_from_outside_holds_frames,
    ),
    (
        "Command Terminal > Panel place per shape > a config from before places per shape opens at the old single place, and saves it for the one-terminal shape",
        layout::old_single_place,
    ),
    (
        "Command Terminal > Panel place per shape > going from three terminals to four neither moves nor resizes the panel, and saves no new shape",
        layout::three_to_four,
    ),
    (
        "Command Terminal > Panel place per shape > Expand with two terminals keeps the two-terminal place, saves no other shape, and Restore leaves it as it was",
        layout::expand_keeps_the_place,
    ),
    (
        "Command Terminal > Panel place per shape > a rail edge drag with two terminals saves the two-terminal place and leaves the one-terminal place alone",
        layout::rail_edge_drag,
    ),
    (
        "Command Terminal > Swap > dragging a header onto another tile previews the swap with the real terminals, and the release swaps them",
        layout::tiles::swap,
    ),
    (
        "Command Terminal > Swap > a taller terminal floats at the smallest tile's size, cut from its top at its own scale",
        layout::tiles::tall_terminal_floats,
    ),
    (
        "Command Terminal > Swap > without a picture the float shows the terminal's title, never an empty box",
        layout::tiles::float_without_a_picture,
    ),
    (
        "Command Terminal > Swap > after a swap, one terminal stopped and one added keep the order, with the new one last",
        layout::tiles::order_after_a_swap,
    ),
    (
        "Command Terminal > Swap > Escape mid-drag puts everything back, refit, and swaps nothing",
        layout::tiles::escape_while_swapping,
    ),
    (
        "Command Terminal > Swap > a terminal's menu offers no swap: the header drag is the one way",
        layout::tiles::no_swap_in_the_menu,
    ),
    (
        "Command Terminal > Earlier conversations > shows no heading and no hint while nothing has ended, and the first end brings the heading back",
        panels::earlier_heading,
    ),
    (
        "Command Terminal > Earlier conversations > lists conversations newest first and scrolls to the oldest, with the field and heading staying put",
        panels::earlier_order_and_scroll,
    ),
    (
        "Command Terminal > Earlier conversations > a row's menu is Resume, Rename and Remove, and Resume starts the conversation",
        panels::earlier_menu,
    ),
    (
        "Command Terminal > Earlier conversations > Rename edits the row in place and the saved name replaces it at once",
        panels::earlier_rename,
    ),
    (
        "Command Terminal > Earlier conversations > Escape leaves a row's name as it was, and Enter on an unchanged name sends nothing",
        panels::earlier_rename_given_up,
    ),
    (
        "Command Terminal > Earlier conversations > Remove confirms first, and Cancel keeps the row",
        panels::earlier_remove,
    ),
    (
        "Command Terminal > Earlier conversations > search matches the name and first prompt at once, then adds text matches below without moving a row",
        panels::search_adds_text_matches,
    ),
    (
        "Command Terminal > Earlier conversations > a different query drops the last answer's text rows and searches again; typing on keeps them",
        panels::search_for_something_else,
    ),
    (
        "Command Terminal > Earlier conversations > a search with no match says so once the text answer is in, and Escape clears it",
        panels::search_without_a_match,
    ),
    (
        "Command Terminal > Earlier conversations > says when conversation text was not searched because indexing is off",
        panels::search_without_an_index,
    ),
    (
        "Command Terminal > Earlier conversations > says that indexing is off also when no name matches, beside the empty state",
        panels::search_without_an_index_or_a_match,
    ),
    (
        "Command Terminal > Earlier conversations > a row resumes in place of the unused terminal",
        panels::resumes_in_an_unused_terminal,
    ),
    (
        "Command Terminal > Earlier conversations > a row opens beside a terminal someone has used, never over it",
        panels::resumes_beside_a_used_terminal,
    ),
    (
        "Command Terminal > Earlier conversations > a resume main refuses starts a fresh terminal in the same slot and says why",
        panels::refused_resume,
    ),
    (
        "Command Terminal > Earlier conversations > a refused resume whose fresh start fails too closes the window",
        panels::refused_resume_and_start,
    ),
    (
        "Command Terminal > Earlier conversations > at the cap the rows are off and say why",
        panels::earlier_with_four_terminals,
    ),
    (
        "Command Terminal > Opening with nothing running > an open starts nothing and offers New conversation, and a click starts one",
        panels::open_offers_a_start,
    ),
    (
        "Command Terminal > Opening with nothing running > Enter right after the shortcut starts one",
        panels::enter_starts_one,
    ),
    (
        "Command Terminal > Opening with nothing running > Enter held on the toolbar button opens the panel and starts nothing",
        panels::held_enter_starts_nothing,
    ),
    (
        "Command Terminal > Opening with nothing running > an Earlier row resumes that conversation and starts no other",
        panels::earlier_row_in_an_empty_panel,
    ),
    (
        "Command Terminal > Opening with nothing running > running terminals come back with no New conversation target in between",
        panels::no_offer_with_running_terminals,
    ),
    (
        "Command Terminal > Opening with nothing running > a terminal that goes live while the panel is empty takes its window",
        panels::terminal_comes_to_an_empty_panel,
    ),
    (
        "Command Terminal > Opening with nothing running > a New conversation whose slot another start holds begins in the next one, with no error",
        panels::start_with_a_held_slot,
    ),
    (
        "Command Terminal > Opening with nothing running > an Earlier row keeps its conversation past several held slots",
        panels::earlier_row_with_held_slots,
    ),
    (
        "Command Terminal > Opening with nothing running > a start with every slot held tries each once and says why it failed",
        panels::start_with_all_slots_held,
    ),
    (
        "Command Terminal > Opening with nothing running > a start that lands after a reopen takes a window beside the terminal started since",
        panels::start_lands_after_a_reopen,
    ),
    (
        "Command Terminal > Opening with nothing running > a terminal a phone started waits for the next open while another has its window",
        panels::phone_terminal_waits,
    ),
    (
        "Command Terminal > Opening with nothing running > a refused start keeps the Earlier row clicked while it was in flight",
        panels::refused_start_keeps_the_row,
    ),
    (
        "Command Terminal > Opening with nothing running > a refusal that lands after the panel was hidden starts nothing and says so once",
        panels::refusal_after_a_hide,
    ),
    (
        "Command Terminal > Opening with nothing running > a start that lands after the user switched project gives the other project no window",
        panels::start_lands_after_a_project_switch,
    ),
    (
        "Command Terminal > Open in new window > the header button hides the panel and opens the project's window",
        own_window::opens_its_own_window,
    ),
    (
        "Command Terminal > Open in new window > the header button stays off while a terminal is still starting",
        own_window::no_window_while_starting,
    ),
    (
        "Command Terminal > Open in new window > while the window is open, Ctrl+Shift+P and the toolbar button bring it forward",
        own_window::own_window_comes_forward,
    ),
    (
        "Command Terminal > Open in new window > closing the window brings the panel back with the running terminal, and starts nothing",
        own_window::own_window_closes,
    ),
    (
        "Command Terminal > Open in new window > the window shows its project's running terminal once the sessions have synced, and starts no second one",
        own_window::own_window_shows_its_terminal,
    ),
    (
        "Command Terminal > Open in new window > a window with nothing running offers New conversation and starts nothing until it is clicked",
        own_window::own_window_with_nothing_running,
    ),
    (
        "Command Terminal > Open in new window > the window waits on main's restore before it mounts, then attaches to the restored terminal",
        own_window::own_window_waits_for_the_restore,
    ),
    (
        "Command Terminal > Open in new window > stopping the window's last terminal closes the window",
        own_window::own_window_without_a_terminal,
    ),
    (
        "Command Terminal > Open in new window > a window whose project has since been removed says so, and starts no terminal",
        own_window::own_window_without_its_project,
    ),
    (
        "Command Terminal > Open in new window > a window that cannot read the project list says so, and starts no terminal",
        own_window::own_window_without_the_projects,
    ),
    (
        "Command Terminal > Open in new window > a window that cannot read the config says so, and starts no terminal",
        own_window::own_window_without_the_config,
    ),
    (
        "Command Terminal > Open in new window > a window that cannot read the agent list says so, and starts no terminal",
        own_window::own_window_without_the_agents,
    ),
    (
        "Command Terminal > Open in new window > a window that cannot read the session list says so, and starts no terminal",
        own_window::own_window_without_the_sessions,
    ),
    (
        "Command Terminal > Open in new window > when main refuses the window, the panel comes back with its terminal, and a toast says so",
        own_window::own_window_is_refused,
    ),
    (
        "Command Terminal > Open in new window > when main fails the window, the panel comes back with its terminal, and a toast says so",
        own_window::own_window_fails,
    ),
    (
        "Command Terminal > Per-window Changes panel isolation > toggling Changes on one window does not open it on another window",
        panels::changes_of_one_window,
    ),
    (
        "Command Terminal > ContextBar in overlay > ContextBar is absent while spawnTransient is pending",
        panels::no_context_bar_while_starting,
    ),
    (
        "Command Terminal > ContextBar in overlay > ContextBar mounts inside overlay once session is spawned",
        panels::context_bar_of_a_terminal,
    ),
    (
        "Command Terminal > ContextBar in overlay > transient ContextBar picker injects model/effort via session-keyed IPC (no task override)",
        panels::context_bar_picker,
    ),
    (
        "Command Terminal > Maximize focus restore > the panel maximize button and Ctrl+Shift+M leave focus in the terminal",
        panels::maximize_keeps_the_focus,
    ),
    (
        "Command Terminal > Stop activity ring > thinking activity shows the rotating active stop ring",
        panels::ring_while_thinking,
    ),
    (
        "Command Terminal > Stop activity ring > idle activity shows the static attention stop ring",
        panels::ring_while_idle,
    ),
    (
        "Command Terminal > Stop activity ring > Stop still fires when the icon changes ELEMENT TYPE mid-press",
        panels::stop_while_its_icon_changes,
    ),
    (
        "Command Terminal > Stop activity ring > Stop still fires when the activity mark changes mid-press",
        panels::stop_while_its_mark_changes,
    ),
    (
        "Command Terminal > Stop activity ring > Stop shows a pending state while the kill is in flight, then closes",
        panels::stop_takes_a_while,
    ),
    (
        "Command Terminal > Stop activity ring > Stop shows an error toast when the kill fails, but still closes the window",
        panels::stop_fails,
    ),
    (
        "Command Terminal > setFocused IPC contract > transient session enters focused set when command bar opens from Backlog view",
        panels::focused_from_the_backlog,
    ),
    (
        "Command Terminal > setFocused IPC contract > panel session leaves focused set when switching to Backlog with no dialog",
        panels::not_focused_behind_the_backlog,
    ),
    (
        "Command Terminal > Container-only pane resize refit > footer ContextBar growth refits the terminal via the ResizeObserver path",
        panels::refit_when_the_footer_grows,
    ),
    (
        "Command Terminal > Container-only pane resize refit > Changes panel toggle refits via the observer (pane width change)",
        panels::refit_when_changes_open,
    ),
    (
        "Command Terminal > Branch switch > typing after a branch switch reaches the NEW session, not the killed one",
        panels::typing_after_a_branch_switch,
    ),
    (
        "Command Terminal > Branch switch > a branch switch keeps its window when main's removal push for the old terminal arrives mid-kill",
        panels::removal_while_switching_branch,
    ),
    (
        "Command Terminal > Branch switch > the pill keeps the pre-switch branch while the respawn is pending, not the project default",
        panels::branch_while_switching,
    ),
    (
        "Command Terminal > Refused spawn toasts > a refused cold start toasts main's sentence without the IPC decoration and closes the window",
        panels::refused_start,
    ),
    (
        "Command Terminal > Refused spawn toasts > a refused branch-switch respawn toasts main's sentence without the IPC decoration",
        panels::refused_start_after_a_branch_switch,
    ),
]);
