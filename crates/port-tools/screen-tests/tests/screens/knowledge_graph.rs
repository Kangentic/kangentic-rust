//! The Knowledge Graph: a map of all conversations with a box to ask about them. These tests look at its panels and numbers, at the
//! chat, and at how the camera and the mouse move the titles on the map. They never look at the picture of the map itself, because
//! that differs from computer to computer. `asking` has the index and the questions, `map` the filters and the camera, and `projects`
//! the picker of projects.
use crate::runner::File;

mod asking;
mod common;
mod map;
mod projects;

pub const FILE: File = File::free(&[
    (
        "knowledge graph > the Index panel: collapsed by default, then reconciled counts, a searchable deleted transcript, and its flyout side",
        asking::index_panel,
    ),
    (
        "knowledge graph > says the local model does not run on an Intel Mac, instead of a map or an Off card",
        asking::intel_mac,
    ),
    (
        "knowledge graph > explains a missing semantic layer with an Off card instead of an empty map",
        asking::off_card,
    ),
    (
        "knowledge graph > shows the first build in one centred card: its progress, what the index holds, and Settings",
        asking::first_build,
    ),
    (
        "knowledge graph > at the 964 x 600 floor the building card clears the Projects picker and fits",
        asking::first_build_at_the_floor,
    ),
    (
        "knowledge graph > a first build shows its building card straight from main's answer, never \"No map yet\" first",
        asking::first_build_at_once,
    ),
    (
        "knowledge graph > moves the bar on a progress push, and turns a screen with no map into the building card",
        asking::progress_without_map,
    ),
    (
        "knowledge graph > the building card's bar carries the build's figure, and a progress push moves it",
        asking::progress_bar,
    ),
    (
        "knowledge graph > a switch between two projects that both have no map remounts the building card, so the new figure paints flat",
        asking::progress_of_another_project,
    ),
    (
        "knowledge graph > renders the canvas and states that links are exact but position is not",
        asking::exact_links,
    ),
    (
        "knowledge graph > the Index reads as the Settings Index card, without its switches",
        asking::index_like_settings,
    ),
    (
        "knowledge graph > the Index shows task summaries the way Settings does, and names a missing agent (412 tasks)",
        asking::summaries_off,
    ),
    (
        "knowledge graph > the Index shows task summaries the way Settings does, and names a missing agent (Needs an agent)",
        asking::summaries_without_agent,
    ),
    (
        "knowledge graph > the Index shows task summaries the way Settings does, and names a missing agent (72%)",
        asking::summaries_being_written,
    ),
    (
        "knowledge graph > the Index shows task summaries the way Settings does, and names a missing agent (300 of 412, 1 skipped)",
        asking::summaries_at_rest,
    ),
    (
        "knowledge graph > the Index reads the Knowledge Graph as off when it is switched off under a map still drawn",
        asking::index_while_off,
    ),
    (
        "knowledge graph > re-reads the snapshot when settings change, without being reopened",
        asking::settings_change,
    ),
    (
        "knowledge graph > pressing a conversation selects it and offers to open it",
        asking::press_selects,
    ),
    (
        "knowledge graph > dates follow the app's language, not the system's",
        asking::german_dates,
    ),
    (
        "knowledge graph > the selected conversation shows its task's summary under its title, and nothing without one",
        asking::summary_of_the_task,
    ),
    (
        "knowledge graph > typing runs nothing, and Enter asks",
        asking::enter_asks,
    ),
    (
        "knowledge graph > the box offers code only when source code is indexed, and the Index shows how far it is",
        asking::offers_code,
    ),
    (
        "knowledge graph > says who answers, before it runs",
        asking::says_who_answers,
    ),
    (
        "knowledge graph > the ask glyph's tip opens on keyboard focus and closes when focus leaves",
        asking::tip_by_keyboard,
    ),
    (
        "knowledge graph > asking moves the question into a chat, and the related set lands before the answer",
        asking::related_first,
    ),
    (
        "knowledge graph > an answer is prose with ticket marks, then rows of one kind",
        asking::marks_and_rows,
    ),
    (
        "knowledge graph > a row opens that task's conversation over the map, at the passage the answer used",
        asking::row_opens_at_the_passage,
    ),
    (
        "knowledge graph > an answer narrows the map to the tasks it is about",
        asking::narrows_the_map,
    ),
    (
        "knowledge graph > a task with no recorded conversation opens on the board, or shows as unopenable detached",
        asking::task_without_conversation,
    ),
    (
        "knowledge graph > a follow-up carries the chat, and the earlier rows collapse",
        asking::follow_up,
    ),
    (
        "knowledge graph > an answer about one conversation shows just that one",
        asking::one_conversation,
    ),
    (
        "knowledge graph > an answer that names no tasks lights nothing",
        asking::names_no_tasks,
    ),
    (
        "knowledge graph > the detached window asks and answers the same way",
        asking::detached,
    ),
    (
        "knowledge graph > the detached window names where the answering agent is chosen, instead of opening a panel it lacks",
        asking::detached_without_agent,
    ),
    (
        "knowledge graph > X ends the chat and brings the box back",
        asking::ends_the_chat,
    ),
    (
        "knowledge graph > warms the answering agent for the chat, and lets it go when the chat or the graph ends",
        asking::warm_agent,
    ),
    (
        "knowledge graph > shows why an answer failed, verbatim, and tries again in place",
        asking::failed_answer,
    ),
    (
        "knowledge graph > the map's filters are the scope of the question",
        asking::filters_are_the_scope,
    ),
    (
        "knowledge graph > sends a question to Settings > Knowledge Graph when no answering agent is chosen, and keeps it",
        asking::no_agent,
    ),
    (
        "knowledge graph > Quick Find's Ask row opens the graph with the question asked",
        asking::quick_find,
    ),
    (
        "knowledge graph > Quick Find's Ask row sends the question to Settings when no answering agent is chosen, and keeps it",
        asking::quick_find_without_agent,
    ),
    (
        "knowledge graph > a question queued from Quick Find while an answer is running is asked when that answer lands",
        asking::queued_question,
    ),
    (
        "knowledge graph > treats a chosen agent that cannot answer as not chosen",
        asking::agent_that_cannot_answer,
    ),
    (
        "knowledge graph > offers an answering effort that starts at the recommended level and clears with the agent",
        asking::effort_of_the_agent,
    ),
    (
        "knowledge graph > offers the chosen model's own effort levels for an agent that reports them per model",
        asking::effort_of_the_model,
    ),
    (
        "knowledge graph > the Knowledge Graph tab keeps one status read in flight, and reads again once it lands",
        asking::one_status_read,
    ),
    (
        "knowledge graph > offers region, time and outcome filters",
        map::filters,
    ),
    (
        "knowledge graph > the Regions and Filter cards: region names, the status and time columns, and no filter field over a short list",
        map::regions_and_filters,
    ),
    (
        "knowledge graph > a region filter hides the regions it scoped out",
        map::region_filter,
    ),
    (
        "knowledge graph > renames regions in place when a push brings new names for the same map",
        map::renames_regions,
    ),
    (
        "knowledge graph > drops a region label the filter has left a single conversation of",
        map::thinned_region,
    ),
    (
        "knowledge graph > regions are all on by default, toggle independently, and the count says how many are showing",
        map::regions_toggle,
    ),
    (
        "knowledge graph > offers select all and deselect all",
        map::all_and_none,
    ),
    (
        "knowledge graph > a long region list gets a filter field, a short one does not",
        map::long_region_list,
    ),
    (
        "knowledge graph > keeps a filter row that could only ever do nothing, each choice disabled with its reason",
        map::idle_filter_row,
    ),
    (
        "knowledge graph > keeps the time row when everything is recent, its windows disabled with the reason",
        map::all_recent,
    ),
    (
        "knowledge graph > offers a detail control that recuts the map without a rebuild",
        map::detail_control,
    ),
    (
        "knowledge graph > hides the detail control when every setting is the same map",
        map::no_detail_control,
    ),
    (
        "knowledge graph > a click on the map selects, and a small hand tremor does not undo it",
        map::hand_tremor,
    ),
    (
        "knowledge graph > the 60-node map's labels never overlap and stay inside the canvas",
        map::labels_apart,
    ),
    (
        "knowledge graph > shows one label per distinct title",
        map::distinct_titles,
    ),
    (
        "knowledge graph > titles are on by default and can be turned off",
        map::titles_off,
    ),
    (
        "knowledge graph > closes via Projects on the rail and via Escape, and the keybinding toggles it",
        map::closes,
    ),
    (
        "knowledge graph > Escape closes a conversation over the map before the graph",
        map::escape_closes_the_conversation,
    ),
    (
        "knowledge graph > opens a conversation on the graph's own layer, not under the board",
        map::own_layer,
    ),
    (
        "knowledge graph > \"Open task\" closes the graph and opens the task on the board",
        map::open_task,
    ),
    (
        "knowledge graph > \"Open task\" reaches a finished task the board has not loaded yet",
        map::open_finished_task,
    ),
    (
        "knowledge graph > re-opening the same conversation focuses it instead of stacking a copy",
        map::same_conversation_again,
    ),
    (
        "knowledge graph > is spatial-only: no view toggle to get lost in",
        map::only_spatial,
    ),
    (
        "knowledge graph > prints the camera controls as a key legend",
        map::key_legend,
    ),
    (
        "knowledge graph > keeps showing the same conversation, and the way back to the one before, when a rebuild reorders the map",
        map::rebuild_keeps_the_selection,
    ),
    (
        "knowledge graph > keeps exploring the same neighbourhood when a rebuild reorders the map",
        map::rebuild_keeps_the_neighborhood,
    ),
    (
        "knowledge graph > drops the selection when its conversation has left the map",
        map::conversation_gone,
    ),
    (
        "knowledge graph > a smaller map swapped in under a resting cursor leaves the graph standing",
        map::smaller_map,
    ),
    (
        "knowledge graph > a rebuild clears the hover, so a resting pointer does not show another conversation's card",
        map::rebuild_clears_the_hover,
    ),
    (
        "knowledge graph > a drag orbits about the selected conversation after a rebuild moved it",
        map::orbit_after_a_rebuild,
    ),
    (
        "knowledge graph > a rebuilt map retitles the chips when the same node index carries new words",
        map::rebuild_retitles,
    ),
    (
        "knowledge graph > the camera toolbar holds its place when the chat opens",
        map::toolbar_beside_the_chat,
    ),
    (
        "knowledge graph > the camera toolbar stays clear of both panels at the smallest window",
        map::toolbar_at_the_floor,
    ),
    (
        "knowledge graph > the camera toolbar keeps its clearance as its own width changes with the window",
        map::toolbar_width,
    ),
    (
        "knowledge graph > offers a reset back to the default view",
        map::reset_is_there,
    ),
    (
        "knowledge graph > Reset view with no chat open clears the selection and centres the whole map",
        map::reset_clears_the_selection,
    ),
    (
        "knowledge graph > Reset view keeps the selection while a chat is open",
        map::reset_keeps_the_selection,
    ),
    (
        "knowledge graph > lists closest conversations without a similarity percentage",
        map::closest_conversations,
    ),
    (
        "knowledge graph > explores a neighbourhood and offers a way back",
        map::explores_a_neighborhood,
    ),
    (
        "knowledge graph > goes back to the chat after selecting a conversation",
        map::back_to_the_chat,
    ),
    (
        "knowledge graph > keeps a typed follow-up while a conversation is open, and drops it when the chat ends",
        map::typed_follow_up,
    ),
    (
        "knowledge graph > Back retraces one hop per click along a two-hop trail",
        map::back_along_the_trail,
    ),
    (
        "knowledge graph > Escape closes the Index flyout and leaves the graph open",
        map::escape_closes_the_index,
    ),
    (
        "knowledge graph > a long region list scrolls inside its card, and the panel fits with Index at the bottom",
        map::region_list_scrolls,
    ),
    (
        "knowledge graph > the panel scrolls at the smallest window, and Index still opens in full",
        map::panel_at_the_floor,
    ),
    (
        "knowledge graph > with every card open and Index at the bottom, the flyout stays on screen and is reachable",
        map::flyout_stays_on_screen,
    ),
    (
        "knowledge graph > offers the Projects filter with one project indexed, the rest listed but not pickable",
        projects::one_project,
    ),
    (
        "knowledge graph > a second project joins the map as its own labelled island, and the Projects row and regions say so",
        projects::second_project,
    ),
    (
        "knowledge graph > the picker finds a project by name, and All and None set the scope",
        projects::project_picker,
    ),
    (
        "knowledge graph > clearing a filter flies back to the whole map, and a resize still refits at once",
        map::flies_back,
    ),
    (
        "knowledge graph > a scope whose map is still building keeps the picker, so the scope can be changed back",
        projects::scope_that_is_building,
    ),
    (
        "knowledge graph > an answer across projects names each task's project and opens its conversation there",
        projects::answer_across_projects,
    ),
]);
