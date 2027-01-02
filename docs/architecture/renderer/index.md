# Renderer

## State

* [Stores](stores.md) - The page's stores: how a store holds state and redraws what reads it, what is read again after another core, board store open board, optimistic moves, move generations, lane pins and the move-confirm queue, session store dialog_session_ids terminal ownership and project-switch cleanup, config store theme and agent inventory, and the project, backlog and toast stores.

## Windows and marks

* [Command Terminal](command-terminal.md) - Why the Command Terminal is one auto-tiled panel over a second window-manager layer with slots the core owns, why it ends when its agent exits, why no pause reaches it, how ended conversations are recorded and resumed, expand and swap, its own window, naming in the core, phone starts, leftover reaping, per-project branch and geometry, each terminal's Browser pane, why opening the panel starts no agent, the shell that is ready for the next one, the toolbar button and app rail item that open it, and the sidebar indicator.
* [Activity marks](activity-marks.md) - Why the fifteen activity glyphs live upstream in @kangentic/branding, how a question, an approval, a finished turn and a stopped card each get their own mark, why motion must be composited, the cascade and swallowed-click incidents, why the OS reduced-motion preference never stops motion, mark sizing, color, and what stays lucide.
