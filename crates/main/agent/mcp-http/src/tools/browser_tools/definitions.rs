//! What an agent reads of each browser tool: its description and its arguments.

use kangentic_browser_sessions::drive::throttle::{
    MAX_CPU_SLOWDOWN, MAX_NETWORK_KBPS, MAX_NETWORK_LATENCY_MS, MAX_REQUEST_HOLD_MS,
    MAX_REQUEST_HOLD_RULES, NETWORK_PRESETS, NetworkPreset,
};
use kangentic_browser_sessions::drive::viewport::{
    MAX_VIEWPORT_DIMENSION, MIN_VIEWPORT_DIMENSION, WINDOW_ANCHORS, WindowAnchor,
};
use kangentic_mcp_server::schema::{
    ObjectSchema, SchemaExt, array, boolean, number, object, one_of, string,
};
use kangentic_mcp_server::{Access, Definition, ToolCall};
use kangentic_shared_types::BROWSER_PANE_REASON_MAX_LENGTH;

use super::{BrowserTools, WAIT_MAX_TIMEOUT_MS};
use crate::js::limit;
use crate::request::tool_result::with_driver_note;
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::browser_capture_file::CAPTURE_COPY_DESCRIPTION;

/// Ends the description of a tool that keeps the user out of the page while it runs.
pub const PANE_LOCK_NOTE: &str = " Locks the pane: while this runs and for about 5 s after, the user's clicks and keys do not reach the \
    page.";

/// Ends the description of a tool that leaves the page to the user.
pub const PANE_FREE_NOTE: &str =
    " Does not lock the pane: the user's clicks and keys keep reaching the page while this runs.";

const PASSKEY_NOTE: &str = "Passkeys: while you drive a surface, its passkey (WebAuthn) requests go to an empty virtual \
    authenticator, so no OS passkey dialog opens and a passkey sign-in fails at once with NotAllowedError \
    or OperationError. Sign in another way, or ask the user to sign in in the pane and then make only \
    calls that do not lock it (kangentic_browser_wait notices when they are done) until they say they are \
    finished. A passkey a page creates while you drive works when the page asks for it by credential id, \
    until the user takes the pane back.";

const SAVE_TO_FILE: &str = "Write the result to a file in a Kangentic captures folder inside your working directory and return \
    its path and size instead of the inline result. Use it for large output you will read, copy or build \
    on, such as page HTML or a full-quality screenshot for an artifact.";

const OPEN_PANE_PURPOSE_REQUIRED: &str = "Say why you are opening the Browser pane: pass purpose \"for-user\" if the user should look at the \
    page, or \"own-work\" if you are using it for your own work. Nothing was opened.";

fn open_pane_reason_required() -> String {
    format!(
        "Pass reason: one line up to {BROWSER_PANE_REASON_MAX_LENGTH} characters that follows \"Agent is\", for \
        example \"measuring canvas board heights\". Nothing was opened."
    )
}

/// The page a call is for.
fn target_fields(fields: ObjectSchema) -> ObjectSchema {
    fields
        .field(
            "sessionId",
            string().optional().describe(
                "Surface handle (pane_… or lane_…) from kangentic_browser_open_pane or \
                kangentic_browser_list_panes, in your own project. It names one tab; a gone tab fails \
                with surface-gone. Omit to use your own surface. Not an agent session id.",
            ),
        )
        .field(
            "taskId",
            string().optional().describe(
                "A taskId in your own project whose Browser surface to target, instead of sessionId. \
                Omit both for your own surface.",
            ),
        )
}

/// Whether a selector must name one element.
fn strict_field(fields: ObjectSchema) -> ObjectSchema {
    fields.field(
        "strict",
        boolean().optional().describe(
            "Default true: when the selector matches more than one visible element, nothing is \
            done and the call fails with ambiguous-selector, listing the matches with a unique \
            selector for each. Hidden matches do not count. Pass false to act on the first match \
            in document order.",
        ),
    )
}

fn list_panes() -> Definition {
    Definition::new("kangentic_browser_list_panes")
        .description(format!(
            "List the embedded Browser surfaces open in your project - at most one per task, and a \
            Design agent's own hidden page is listed only to that Design agent: each entry carries its \
            surface handle (`sessionId`, pass it back as sessionId), `ownerSessionId` (the agent \
            session it serves), taskId, kind (`pane` = a visible pane, `lane` = the offscreen form of \
            the same surface, used when no pane can mount, and the only form a Design agent's page \
            takes), `visibility` (showing = the user can see it; hidden = the user hid it behind the \
            terminal; parked = its task window is closed; offscreen = a lane; every value is still \
            driveable), current URL, and whether it is alive / debugger-attached. A pane the user \
            CLOSED is not listed: its handle answers `surface-gone` saying the user closed the \
            browser, and kangentic_browser_open_pane opens a fresh one. Use this to discover a handle \
            or taskId to pass to the other kangentic_browser_* tools, or to confirm the user has a dev \
            server loaded. Panes in other projects are excluded by default and cannot be driven from \
            this connection; pass includeOtherProjects to see them too. Returns an empty list when no \
            pane is open. `engine` names the pane's Chromium version, which can trail Chrome stable, \
            and `engine.note` says what to do when a result depends on recent browser \
            behavior.{PANE_FREE_NOTE}"
        ))
        .arguments(object().field(
            "includeOtherProjects",
            boolean().optional().describe(
                "Also list Browser panes in other projects. They are listed for visibility \
                only and cannot be driven from this connection. Default false.",
            ),
        ))
        .access(Access::ReadOnly)
}

fn open_pane() -> Definition {
    Definition::new("kangentic_browser_open_pane")
        .description(format!(
            "Open the embedded Browser pane for YOUR OWN task and load a URL, so you can drive it with \
            the other kangentic_browser_* tools. Say why with `purpose` and `reason`. \"for-user\": a \
            page the user should look at; the pane opens beside the terminal, and a pane the user hid \
            is shown again. \"own-work\": a page you use yourself; the pane opens behind the terminal, \
            where the user can open it to watch, and a pane already showing stays as it is. While you \
            drive the page, its label reads \"Agent is <reason>\". It never opens, raises or focuses a \
            window: with the task's window closed the pane runs out of sight, fully driveable, and \
            `pane.visibility` says so. Returns the surface once it is registered and driveable; \
            `pane.sessionId` is its handle, and `engine` names the pane's Chromium version, which can \
            trail Chrome stable; `engine.note` says what to do when a result depends on recent browser \
            behavior. A task has exactly ONE browser surface: calling again with a different url \
            navigates it, and there is no way to open one for another task or project. If your project \
            is not the one open in Kangentic, the surface comes up OFFSCREEN (`offscreen: true`), \
            fully driveable, and becomes a visible pane by itself once one can mount. A Design agent's \
            browser is always a hidden page of its own. {PASSKEY_NOTE}{PANE_LOCK_NOTE}"
        ))
        .arguments(
            object()
                .field(
                    "url",
                    string().optional().describe(
                        "Absolute http(s) URL to load, e.g. http://localhost:5173. Omit to reuse the \
                        task's saved Browser URL, or the project default. If neither exists, pass one \
                        - a pane with no URL registers nothing and cannot be driven.",
                    ),
                )
                .field(
                    "purpose",
                    one_of(["for-user", "own-work"])
                        .message(OPEN_PANE_PURPOSE_REQUIRED)
                        .describe(
                            "\"for-user\" if the user should look at the page (it opens beside the \
                            terminal); \"own-work\" if you are using it yourself, to measure, capture or \
                            check your own files (it opens behind the terminal).",
                        ),
                )
                .field(
                    "reason",
                    string()
                        .message(open_pane_reason_required())
                        .trim()
                        .min(1)
                        .message(open_pane_reason_required())
                        .max(limit(BROWSER_PANE_REASON_MAX_LENGTH))
                        .message(open_pane_reason_required())
                        .describe(format!(
                            "What you are doing, one line up to {BROWSER_PANE_REASON_MAX_LENGTH} \
                            characters, written to follow \"Agent is\". For example \"measuring canvas \
                            board heights\" or \"showing you the Priority column in the Backlog list\"."
                        )),
                ),
        )
        .access(Access::Mutating)
}

fn close_pane() -> Definition {
    Definition::new("kangentic_browser_close_pane")
        .description(format!(
            "Close embedded Browser panes, putting them away exactly as the user's Browser pill does. \
            The task's detail window stays open. With no arguments this closes your own task's pane, \
            and your own detached Browser window (from kangentic_browser_pop_out) if one is open, even \
            when no pane is registered in it; pass all to close every pane in your project; a lane \
            named by its handle is destroyed. A Design agent closes only its own hidden page, whatever \
            it passes. A pane in a detached window is closed by closing that window. A pane you close \
            this way is not handed off to a lane. Panes in other projects are left alone and reported \
            as a count unless you pass includeOtherProjects. The response lists the surfaces actually \
            closed and, as closedWindows, the detached windows it closed, so a partial close is never \
            reported as complete.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "all",
                    boolean().optional().describe(
                        "Close every pane in scope instead of a single target. Use this for \"close \
                        all browsers\". Takes precedence over sessionId and taskId, which are ignored \
                        when this is set.",
                    ),
                )
                .field(
                    "includeOtherProjects",
                    boolean().optional().describe(
                        "Also close Browser panes belonging to other projects. Off by default, because \
                        another project may have an agent mid-verification in its pane. Only pass this \
                        when the user asked for every browser everywhere.",
                    ),
                ),
        )
        .access(Access::Mutating)
}

fn navigate() -> Definition {
    Definition::new("kangentic_browser_navigate")
        .description(format!(
            "Point the task's embedded Browser pane at a URL (e.g. http://localhost:4200) so you can \
            drive and verify a dev server. This navigates the in-app pane the user has open, not a \
            general web browser. The pane's URL bar and per-task saved URL update automatically. \
            http(s) only. {PASSKEY_NOTE}{PANE_LOCK_NOTE}"
        ))
        .arguments(target_fields(object()).field(
            "url",
            string().describe("Absolute http(s) URL to load, e.g. http://localhost:4200."),
        ))
        .access(Access::Mutating)
}

fn screenshot() -> Definition {
    Definition::new("kangentic_browser_screenshot")
        .description(format!(
            "Capture a screenshot of the task's Browser pane (the loaded dev server). Returns an \
            inline image. Defaults to JPEG; the response includes viewport + scale metadata for \
            mapping image coordinates back to the page: divide an image coordinate by \
            `pixelsPerCssPixel` for the CSS one. A pane's screenshot can hold no more pixels than the \
            pane itself, so a viewport wider than the pane comes back scaled down to fit, and `note` \
            says so.{CAPTURE_COPY_DESCRIPTION}{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "fullPage",
                    boolean().optional().describe(
                        "Capture the full scrollable page instead of just the viewport. On a pane this \
                        is scaled down to fit the pane's own pixels, so a long page comes back small; \
                        scroll and take viewport screenshots for detail.",
                    ),
                )
                .field(
                    "format",
                    one_of(["png", "jpeg"])
                        .optional()
                        .describe("Image format. Default jpeg."),
                )
                .field(
                    "quality",
                    number()
                        .int()
                        .min(1)
                        .max(100)
                        .optional()
                        .describe("JPEG quality 1-100 (ignored for png)."),
                )
                .field(
                    "maxBytes",
                    number().int().positive().optional().describe(
                        "Soft cap on decoded image bytes; the capture downscales/recompresses to fit. \
                        Ignored with saveToFile.",
                    ),
                )
                .field("saveToFile", boolean().optional().describe(SAVE_TO_FILE)),
        )
        .access(Access::ReadOnly)
}

fn screenshot_element() -> Definition {
    Definition::new("kangentic_browser_screenshot_element")
        .description(format!(
            "Capture a screenshot clipped to a single element in the task's Browser pane, at up to 1:1 \
            (one image pixel per CSS pixel, or the page's own devicePixelRatio if higher) even when \
            the page is zoomed out to fit a wide viewport. The right tool for reading detail in a \
            desktop-width layout. An element too large for the pane at 1:1 comes back scaled to fit, \
            and `note` says so.{CAPTURE_COPY_DESCRIPTION}{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "selector",
                    string().describe("CSS selector (or text=/aria= form) of the element to capture."),
                )
                .field(
                    "format",
                    one_of(["png", "jpeg"])
                        .optional()
                        .describe("Image format. Default png."),
                )
                .field("quality", number().int().min(1).max(100).optional())
                .field(
                    "maxBytes",
                    number()
                        .int()
                        .positive()
                        .optional()
                        .describe("Soft cap on decoded image bytes. Ignored with saveToFile."),
                )
                .field("saveToFile", boolean().optional().describe(SAVE_TO_FILE)),
        )
        .access(Access::ReadOnly)
}

fn query_dom() -> Definition {
    Definition::new("kangentic_browser_query_dom")
        .description(format!(
            "Get the outerHTML (and optionally bounding box) of the first element matching a selector \
            in the task's Browser pane.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "selector",
                    string()
                        .describe("CSS selector (or text=/aria= form). Defaults to \"html\".")
                        .default_to("html"),
                )
                .field(
                    "includeBox",
                    boolean()
                        .optional()
                        .describe("Also return the element's {x,y,width,height} viewport box."),
                )
                .field(
                    "saveToFile",
                    boolean().optional().describe(format!(
                        "{SAVE_TO_FILE} The outerHTML is written as an .html file."
                    )),
                ),
        )
        .access(Access::ReadOnly)
}

fn query_all() -> Definition {
    Definition::new("kangentic_browser_query_all")
        .description(format!(
            "Measure every element matching a selector in the task's Browser pane in one round-trip \
            (tag, box, optionally attributes/outerHTML).{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "selector",
                    string().describe("CSS selector (or text=/aria= form)."),
                )
                .field(
                    "includeHtml",
                    boolean()
                        .optional()
                        .describe("Include each element's outerHTML (clipped)."),
                )
                .field(
                    "limit",
                    number()
                        .int()
                        .positive()
                        .max(1000)
                        .optional()
                        .describe("Max elements to return (default 100)."),
                ),
        )
        .access(Access::ReadOnly)
}

fn bounding_box() -> Definition {
    Definition::new("kangentic_browser_bounding_box")
        .description(format!(
            "Get the raw CDP box-model (content/padding/border/margin quads) of an element in the \
            task's Browser pane. Coordinates are PAGE space and do not account for scroll, so do not \
            pass them to kangentic_browser_click as x/y - click by selector instead, which scrolls the \
            element into view and measures it there.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object()).field("selector", string().describe("CSS selector of the element.")),
        )
        .access(Access::ReadOnly)
}

fn console() -> Definition {
    Definition::new("kangentic_browser_console")
        .description(format!(
            "Read the recent console messages (log/warn/error/info) captured from the task's Browser \
            pane.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "since",
                    string()
                        .optional()
                        .describe("ISO timestamp; only return entries at or after this time."),
                )
                .field(
                    "level",
                    one_of(["log", "warn", "error", "info", "debug", "verbose", "all"])
                        .optional()
                        .describe("Filter by level. Default all."),
                )
                .field(
                    "limit",
                    number()
                        .int()
                        .positive()
                        .max(500)
                        .optional()
                        .describe("Max entries (default 100, newest last)."),
                ),
        )
        .access(Access::ReadOnly)
}

fn wait() -> Definition {
    Definition::new("kangentic_browser_wait")
        .description(format!(
            "Wait until an element appears (and optionally contains text) in the task's Browser pane, \
            or a string appears anywhere in the body. Polls until the timeout, at most 45 s per call: \
            call it again to keep waiting. This is the way to notice the user finishing something you \
            asked them to do in the pane, such as signing in.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "selector",
                    string().optional().describe("CSS selector to wait for."),
                )
                .field(
                    "domText",
                    string()
                        .optional()
                        .describe("Text to wait for (within the selector if given, else anywhere in body)."),
                )
                .field(
                    "timeoutMs",
                    number()
                        .int()
                        .positive()
                        .max(WAIT_MAX_TIMEOUT_MS)
                        .optional()
                        .describe("Max wait in ms (default 30000, at most 45000)."),
                )
                .field(
                    "intervalMs",
                    number()
                        .int()
                        .positive()
                        .max(5000)
                        .optional()
                        .describe("Poll interval in ms (default 250)."),
                ),
        )
        .access(Access::ReadOnly)
}

fn click() -> Definition {
    Definition::new("kangentic_browser_click")
        .description(format!(
            "Click an element (by selector) or a point (by x/y) in the task's Browser pane. A selector \
            must name exactly one visible element unless strict is false. Pass coordSpace with x/y: a \
            point read off a screenshot is in image pixels, not viewport pixels. Pass button: \
            \"right\" to open the page's own context menu.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field(
                    "selector",
                    string().optional().describe(
                        "CSS selector (or text=/aria= form, or CSS ending in :has-text(\"...\")) \
                        to click at its center.",
                    ),
                )
                .field(
                    "x",
                    number().optional().describe(
                        "X, in viewport CSS pixels unless coordSpace is \"image\". Use with y \
                        instead of selector.",
                    ),
                )
                .field(
                    "y",
                    number()
                        .optional()
                        .describe("Y, in viewport CSS pixels unless coordSpace is \"image\"."),
                )
                .field(
                    "coordSpace",
                    one_of(["viewport", "image"]).optional().describe(
                        "Coordinate space for x/y. Read as viewport when omitted, with a warning \
                        in the result. \"image\" maps pixels of a full-viewport \
                        kangentic_browser_screenshot back to the page, through the \
                        `pixelsPerCssPixel` that screenshot reported when its `scale` is 1. If the \
                        screenshot shrank to fit maxBytes (`scale` below 1), divide by its \
                        `pixelsPerCssPixel` yourself and pass viewport coordinates.",
                    ),
                )
                .field(
                    "button",
                    one_of(["left", "right", "middle"]).optional().describe(
                        "Mouse button to press, default left. A right press fires the page's own \
                        contextmenu event; the pane shows no native menu. A middle press on a link \
                        opens no window.",
                    ),
                ),
        ))
        .access(Access::Mutating)
}

fn type_text() -> Definition {
    Definition::new("kangentic_browser_type")
        .description(format!(
            "Type text into the task's Browser pane. With a selector, the element is focused (clicked) \
            first; clearFirst selects-all and deletes before typing. Without a selector the text goes \
            to whatever the page has focused, and the call fails with pane-not-focused unless the pane \
            itself holds keyboard focus. It usually does not, because the user's focus returns to \
            their terminal between calls. Pass a selector.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field("text", string().describe("Text to type."))
                .field(
                    "selector",
                    string()
                        .optional()
                        .describe("CSS selector to focus before typing."),
                )
                .field(
                    "clearFirst",
                    boolean()
                        .optional()
                        .describe("Select-all + delete before typing."),
                ),
        ))
        .access(Access::Mutating)
}

fn keypress() -> Definition {
    Definition::new("kangentic_browser_keypress")
        .description(format!(
            "Send ONE key or chord to the task's Browser pane. Single printable characters are typed. \
            Named keys: Enter, Escape, Tab, Backspace, Delete, Space, Home, End, PageUp, PageDown, \
            ArrowUp, ArrowDown, ArrowLeft, ArrowRight - anything else named is refused with \
            unknown-key rather than guessed. Modifiers are joined with +, e.g. Ctrl+a or Ctrl+Shift+P. \
            This takes a SINGLE combo, not a sequence: \"ArrowDown ArrowDown\" is not valid, so call \
            it again for each press. Pass selector to click the element that should receive the key \
            first, in the same call; an <iframe> selector works too, since the click lands inside the \
            frame. Without a selector the call fails with pane-not-focused unless the pane already \
            holds keyboard focus, which it usually does not, because the user's focus returns to their \
            terminal between calls. Enter carries its text, so it submits a form or starts a new line \
            the way a real Enter does. The navigation keys are DELIVERED to the page without the \
            browser default action: PageDown and End reach a page that handles them itself and do NOT \
            scroll the document. Use kangentic_browser_scroll to scroll.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field(
                    "keys",
                    string().describe(
                        "One key or chord, e.g. \"Enter\", \"PageDown\", \"Ctrl+Shift+P\". Not a \
                        sequence - one press per call.",
                    ),
                )
                .field(
                    "selector",
                    string().optional().describe(
                        "CSS selector of the element to click before pressing, so it holds \
                        keyboard focus.",
                    ),
                ),
        ))
        .access(Access::Mutating)
}

fn drag() -> Definition {
    Definition::new("kangentic_browser_drag")
        .description(format!(
            "Drag from one element to another in the task's Browser pane (mouse press, move in steps, \
            release).{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field(
                    "fromSelector",
                    string().describe("CSS selector of the drag source."),
                )
                .field(
                    "toSelector",
                    string().describe("CSS selector of the drop target."),
                )
                .field(
                    "steps",
                    number()
                        .int()
                        .positive()
                        .max(60)
                        .optional()
                        .describe("Intermediate move steps (default 10)."),
                ),
        ))
        .access(Access::Mutating)
}

fn hover() -> Definition {
    Definition::new("kangentic_browser_hover")
        .description(format!(
            "Move the pointer over an element in the task's Browser pane, without clicking. Use this \
            to open a hover menu, show a tooltip, or reveal a control that only appears on hover, then \
            screenshot or query what appeared. kangentic_browser_click already hovers before it \
            presses, so this is for VERIFYING hover state rather than a step before \
            clicking.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(target_fields(object()).field(
            "selector",
            string().describe("CSS selector of the element to hover. Scrolled into view first."),
        )))
        .access(Access::Mutating)
}

fn scroll() -> Definition {
    Definition::new("kangentic_browser_scroll")
        .description(format!(
            "Scroll the page in the task's Browser pane by a wheel delta, the way a real scroll wheel \
            does. Positive deltaY scrolls DOWN. Pass a selector to scroll a specific scrollable \
            element (a panel, a list) instead of the page behind it. This is the way to reach content \
            below the fold: keypress only moves a line at a time, and kangentic_browser_eval is \
            usually turned off.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field(
                    "deltaY",
                    number()
                        .int()
                        .min(-50000)
                        .max(50_000)
                        .optional()
                        .describe("Vertical scroll in CSS pixels. Positive scrolls down. Default 0."),
                )
                .field(
                    "deltaX",
                    number()
                        .int()
                        .min(-50000)
                        .max(50_000)
                        .optional()
                        .describe("Horizontal scroll in CSS pixels. Positive scrolls right. Default 0."),
                )
                .field(
                    "selector",
                    string()
                        .optional()
                        .describe("CSS selector of a scrollable element to scroll. Omit to scroll the page."),
                ),
        ))
        .access(Access::Mutating)
}

fn select_option() -> Definition {
    Definition::new("kangentic_browser_select_option")
        .description(format!(
            "Choose an option in a native <select> dropdown in the task's Browser pane. Clicking \
            cannot do this: the list a <select> opens is drawn by the operating system outside the \
            page, so a synthesized click reaches the control and has nothing to aim at. Identify the \
            option by value, by its visible label, or by index. Fires input and change, so framework \
            bindings react exactly as they do for a real choice.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field(
                    "selector",
                    string().describe("CSS selector of the <select> element."),
                )
                .field(
                    "value",
                    string().optional().describe("The option's value attribute."),
                )
                .field(
                    "label",
                    string()
                        .optional()
                        .describe("The option's visible text, matched after trimming."),
                )
                .field(
                    "index",
                    number()
                        .int()
                        .min(0)
                        .optional()
                        .describe("Zero-based option index."),
                ),
        ))
        .access(Access::Mutating)
}

fn drop_files() -> Definition {
    Definition::new("kangentic_browser_drop_files")
        .description(format!(
            "Drop real files onto an element in the task's Browser pane, exactly as dragging them out \
            of the file manager would. The paths are absolute paths where you run, and the page \
            receives genuine File objects through dataTransfer.files. On a remote project they are \
            paths on the host, under your home folder, and Kangentic carries them to the pane on the \
            user's computer. This is the one thing page script cannot fake, so it is the only way to \
            test a drop zone or a file input end to end.{PANE_LOCK_NOTE}"
        ))
        .arguments(strict_field(
            target_fields(object())
                .field("selector", string().describe("CSS selector of the drop target."))
                .field(
                    "paths",
                    array(string())
                        .min(1)
                        .max(20)
                        .describe("Absolute file paths where you run."),
                ),
        ))
        .access(Access::Mutating)
}

fn history() -> Definition {
    Definition::new("kangentic_browser_history")
        .description(format!(
            "Go back or forward in the task's Browser pane history, the way the pane's own arrows do. \
            Returns the URL it landed on. Refuses when there is nothing to go back or forward to, \
            rather than silently doing nothing.{PANE_LOCK_NOTE}"
        ))
        .arguments(target_fields(object()).field(
            "direction",
            one_of(["back", "forward"]).describe("Which way to move through history."),
        ))
        .access(Access::Mutating)
}

fn network() -> Definition {
    Definition::new("kangentic_browser_network")
        .description(format!(
            "List the network requests the task's Browser pane has made, newest last: method, URL, \
            resource type, HTTP status, failure text and duration. Use it to answer whether an API \
            call actually fired and what it returned - the console only shows what the page chose to \
            log. A request still in flight is listed with a null status rather than hidden, because a \
            dev server that accepted the connection and went quiet is usually the answer you are \
            looking for.{PANE_FREE_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "limit",
                    number()
                        .int()
                        .positive()
                        .max(300)
                        .optional()
                        .describe("Most recent N requests (default 50)."),
                )
                .field(
                    "urlContains",
                    string()
                        .optional()
                        .describe("Only requests whose URL contains this substring, e.g. \"/api/\"."),
                )
                .field(
                    "failedOnly",
                    boolean()
                        .optional()
                        .describe("Only requests that failed or returned status >= 400."),
                ),
        )
        .access(Access::ReadOnly)
}

fn handle_dialog() -> Definition {
    Definition::new("kangentic_browser_handle_dialog")
        .description(format!(
            "Decide how the page's JavaScript dialogs (alert, confirm, prompt, beforeunload) are \
            answered, and read the ones already seen. Arm this BEFORE the action that triggers the \
            dialog - a dialog blocks the page while it is open, so there is no moment afterwards in \
            which a tool call could answer it. By default every dialog is DISMISSED (Cancel) and \
            recorded, so a confirm() can never wedge your pane; call this with accept true to get \
            through one. Note that prompt() is not implemented in this runtime - it throws in the page \
            instead of opening a dialog - so promptText only matters for a page that reaches one some \
            other way. The response lists the dialogs this pane has raised, with the text they \
            showed.{PANE_LOCK_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "accept",
                    boolean()
                        .optional()
                        .describe("True to press OK, false to Cancel. Default false."),
                )
                .field(
                    "promptText",
                    string()
                        .optional()
                        .describe("Text to enter for a prompt(). Only used when accept is true."),
                )
                .field(
                    "persist",
                    boolean().optional().describe(
                        "True to answer every later dialog this way, until the user clicks or types in \
                        the page. Default false: the arm is consumed by the next dialog, then reverts to \
                        dismiss.",
                    ),
                ),
        )
        .access(Access::Mutating)
}

fn set_viewport() -> Definition {
    Definition::new("kangentic_browser_set_viewport")
        .description(format!(
            "Set the viewport the task's Browser surface lays out against, so you can verify a \
            responsive layout at a real desktop width instead of guessing from CSS. A docked pane is \
            only as wide as the task window leaves it, which is usually below every desktop \
            breakpoint. To test a breakpoint, pass width only: on a docked pane the height is then \
            chosen to fill the pane. The response reports the viewport you actually GOT, measured from \
            the page. `exact` tolerates 2px, so a requested 1080 reported as 1079 with `exact: true` \
            is a correct result, not a clamp. `exact: false` means a real shortfall, and `note` says \
            what caused it. On an offscreen lane or a popped-out window this resizes the real surface, \
            un-maximizing it first if it has to. On a docked pane it overrides the viewport in place, \
            which is the option that KEEPS YOUR PAGE: no reload, sessionStorage and in-memory state \
            survive, and your surface handle stays valid. The override is what the USER sees in their \
            pane: it is zoomed out to fit the size you asked for, so a short height draws a thin strip \
            and leaves the rest of their pane blank. `paneHeightFill` reports the share of the pane's \
            height the layout covers. A screenshot can hold no more pixels than the pane has, so a \
            1600-wide layout in a 740px pane comes back about 740 wide; `note` gives the exact size. \
            For readable detail, kangentic_browser_screenshot_element captures a region at up to 1:1, \
            and kangentic_browser_pop_out gives a real window whose viewport screenshots are 1:1. Do \
            not set a viewport to measure an element: read its box with kangentic_browser_bounding_box \
            or kangentic_browser_query_dom, or, when eval is enabled, size your own iframe in \
            kangentic_browser_eval. An override survives navigation and lasts until you reset it, your \
            session ends, or the user clears it from the pane, so pass `reset: true` after a one-off \
            check to give the user their pane back.{PANE_LOCK_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "width",
                    number()
                        .int()
                        .min(MIN_VIEWPORT_DIMENSION)
                        .max(MAX_VIEWPORT_DIMENSION)
                        .optional()
                        .describe("Viewport width in CSS pixels, e.g. 1920. Omit to keep the current width."),
                )
                .field(
                    "height",
                    number()
                        .int()
                        .min(MIN_VIEWPORT_DIMENSION)
                        .max(MAX_VIEWPORT_DIMENSION)
                        .optional()
                        .describe(
                            "Viewport height in CSS pixels, e.g. 1080. Omit on a docked pane to fill the \
                            user's pane at this width; on a detached window or a lane, omit to keep the \
                            current height.",
                        ),
                )
                .field(
                    "deviceScaleFactor",
                    number().min(0).max(4).optional().describe(
                        "The devicePixelRatio the page sees, for testing hidpi assets; the response \
                        reports the ratio measured from the page. 0 (the default) keeps the display's \
                        own, scaled by the zoom like any zoomed page. Docked panes only. It changes \
                        what the page loads; a screenshot follows it only as far as the pane's pixels \
                        allow, so a fitted desktop layout still comes back at the pane's resolution. \
                        Leave it out otherwise: an emulated ratio can make canvases sized from device \
                        pixels draw blank (xterm's WebGL renderer does).",
                    ),
                )
                .field(
                    "zoom",
                    number().min(0.25).max(5).optional().describe(
                        "Page zoom factor, the same one the pane's zoom pill shows. Omit it and a \
                        docked pane is zoomed to FIT the width and height above, which is almost \
                        always what you want. Pass 1 to show the USER a 1:1 crop of a wide layout \
                        instead. Your screenshots are the whole viewport either way. The width and \
                        height mean the same thing either way: the layout is always the size you asked \
                        for.",
                    ),
                )
                .field(
                    "position",
                    one_of(WINDOW_ANCHORS.map(WindowAnchor::as_str))
                        .optional()
                        .describe(
                            "Where to put a DETACHED window on its display, as a nine-point anchor: \
                            top-left, top, top-right, left, center, right, bottom-left, bottom, \
                            bottom-right. Use this with width and height for a window snap: half the \
                            display width plus `left` docks it to the left half of the monitor the window \
                            is on. Ignored with an explanation on a docked pane (it has no position of its \
                            own - pop it out first) and on a lane (offscreen).",
                        ),
                )
                .field(
                    "reset",
                    boolean().optional().describe(
                        "Drop the viewport override and return the surface to its natural size. \
                        Ignores width and height.",
                    ),
                ),
        )
        .access(Access::Mutating)
}

fn throttle() -> Definition {
    Definition::new("kangentic_browser_throttle")
        .description(format!(
            "Slow the task's Browser surface down the way a slow visitor's machine would, to reproduce \
            a bug that only shows when a page loads late: a race between two parts of the page, a \
            spinner that never ends, a layout that measures too early. Three axes, each lasting until \
            you lift it, and any mix of them: `network` (DevTools' presets, or a custom latency and \
            throughput), `cpuSlowdown` (4 and 6 are DevTools' choices), and `delays`, which hold every \
            request whose URL contains a given text for a fixed time before it is sent. A delay is the \
            sharpest of the three for a race: it makes ONE side late, where a slow network makes \
            everything late. Each axis you omit keeps what is in force, so call it twice to stack \
            them, and call it with no arguments to read the state. Every response reports what is in \
            force and how many requests are being held. Throttling survives navigation and reloads, \
            and ends on `reset: true`, when your session ends, when the page moves to a new surface \
            (kangentic_browser_pop_out and kangentic_browser_dock start one with none), or when the user \
            clicks or types in the page. It reaches the \
            page and its iframes, cross-site ones included (an embedded demo or widget on another \
            origin), and while it is in force kangentic_browser_network and kangentic_browser_console \
            list the iframes' requests and messages too; a worker's own fetches are not held. A delay \
            on the page's own URL delays its load too, so kangentic_browser_navigate may time out \
            waiting for it. The user sees their pane slowed as well, so pass `reset: true` when you \
            are done.{PANE_LOCK_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "network",
                    one_of(NETWORK_PRESETS.map(NetworkPreset::as_str))
                        .optional()
                        .describe(
                            "A DevTools network preset: fast-4g, slow-4g, 3g, offline, or none to lift \
                            network throttling. latencyMs, downloadKbps and uploadKbps adjust it.",
                        ),
                )
                .field(
                    "latencyMs",
                    number().min(0).max(MAX_NETWORK_LATENCY_MS).optional().describe(
                        "Added round trip per request, in ms. Starts from the named preset, or from \
                        what is in force when none is named.",
                    ),
                )
                .field(
                    "downloadKbps",
                    number()
                        .positive()
                        .max(MAX_NETWORK_KBPS)
                        .optional()
                        .describe("Download limit in kilobits per second, e.g. 1440 for Slow 4G."),
                )
                .field(
                    "uploadKbps",
                    number()
                        .positive()
                        .max(MAX_NETWORK_KBPS)
                        .optional()
                        .describe("Upload limit in kilobits per second."),
                )
                .field(
                    "cpuSlowdown",
                    number()
                        .min(1)
                        .max(MAX_CPU_SLOWDOWN)
                        .optional()
                        .describe("How many times slower the page's renderer runs, e.g. 4 or 6. 1 lifts it."),
                )
                .field(
                    "delays",
                    array(
                        object()
                            .field(
                                "urlContains",
                                string().min(1).describe(
                                    "Hold requests whose URL contains this text, e.g. \"/api/\" or \
                                    \"/kangentic/a/\".",
                                ),
                            )
                            .field(
                                "delayMs",
                                number()
                                    .int()
                                    .min(1)
                                    .max(MAX_REQUEST_HOLD_MS)
                                    .describe("How long to hold each one before it is sent, in ms."),
                            ),
                    )
                    .max(limit(MAX_REQUEST_HOLD_RULES))
                    .optional()
                    .describe(
                        "Requests to hold. Replaces the list in force; the first matching entry wins. \
                        [] lifts every hold and sends any held request on at once.",
                    ),
                )
                .field(
                    "reset",
                    boolean()
                        .optional()
                        .describe("Lift every throttle on this surface. Ignores the other fields."),
                ),
        )
        .access(Access::Mutating)
}

fn pop_out() -> Definition {
    Definition::new("kangentic_browser_pop_out")
        .description(format!(
            "Detach YOUR OWN task's Browser pane into its own OS window, optionally at a given size \
            and position, so you can test against a real desktop viewport with no emulation: 1:1 \
            coordinates and screenshots that are the thing itself. The response carries `display`, the \
            usable size of the monitor the window landed on, so sizing relative to the screen (half \
            the width, full height) takes no extra call. Pass width and height in CSS pixels, or \
            maximized. This MOVES the page as it is: it does not reload, so its document, \
            sessionStorage and in-memory state stay. Read the `note` of the response all the same: when \
            the page could not be moved, it says that the page RELOADED, and then those are lost and \
            your earlier surface handle is dead. Use the sessionId this returns from now on. \
            kangentic_browser_set_viewport changes the viewport in place and opens no window. \
            Returns only once the new window's pane is driveable. If the window cannot \
            bring the pane up, it is closed again and the error names the surface your task has now, \
            usually the pane back in the task window; use that handle. Does not take the user's \
            keyboard focus. Put it back with kangentic_browser_dock.{PANE_LOCK_NOTE}"
        ))
        .arguments(
            object()
                .field(
                    "width",
                    number()
                        .int()
                        .min(MIN_VIEWPORT_DIMENSION)
                        .max(MAX_VIEWPORT_DIMENSION)
                        .optional()
                        .describe(
                            "Requested viewport width in CSS pixels. The window is capped by the physical \
                            display, and the response reports what the page actually got.",
                        ),
                )
                .field(
                    "height",
                    number()
                        .int()
                        .min(MIN_VIEWPORT_DIMENSION)
                        .max(MAX_VIEWPORT_DIMENSION)
                        .optional()
                        .describe(
                            "Requested viewport height in CSS pixels. Same capping and reporting as width.",
                        ),
                )
                .field(
                    "maximized",
                    boolean()
                        .optional()
                        .describe("Open the window maximized instead of at a given size."),
                )
                .field(
                    "position",
                    one_of(WINDOW_ANCHORS.map(WindowAnchor::as_str))
                        .optional()
                        .describe(
                            "Where to place the window on its display: top-left, top, top-right, left, \
                            center, right, bottom-left, bottom, bottom-right. Combine with width and \
                            height for a snap, e.g. half the display width plus `left`.",
                        ),
                ),
        )
        .access(Access::Mutating)
}

fn dock() -> Definition {
    Definition::new("kangentic_browser_dock")
        .description(format!(
            "Put YOUR OWN task's detached Browser window back into the task, undoing \
            kangentic_browser_pop_out. Like detaching, this MOVES the page as it is, with no reload. \
            When the page could not be moved, the `note` of the response says that it RELOADED, and \
            then sessionStorage, in-memory state and the detached window's handle are lost. Use the \
            sessionId this returns from now on. Returns only once the docked pane is driveable \
            again. Fails with not-detached when the pane is already in the task window.{PANE_LOCK_NOTE}"
        ))
        .arguments(object())
        .access(Access::Mutating)
}

fn eval() -> Definition {
    Definition::new("kangentic_browser_eval")
        .description(format!(
            "Evaluate a JavaScript expression in the task's Browser pane (the loaded page's origin) \
            and return its value. Off by default - enable in Settings -> Browser automation -> Allow \
            eval. With saveToFile, a string value (page HTML, CSS) is written as it is and anything \
            else as JSON.{PANE_LOCK_NOTE}"
        ))
        .arguments(
            target_fields(object())
                .field(
                    "expression",
                    string().describe("JavaScript expression to evaluate. The resolved value is returned."),
                )
                .field("saveToFile", boolean().optional().describe(SAVE_TO_FILE)),
        )
        .access(Access::Mutating)
}

pub fn register(toolbox: &mut Toolbox, tools: &BrowserTools) {
    fn add<Work: Future<Output = Answer> + Send + 'static>(
        toolbox: &mut Toolbox,
        tools: &BrowserTools,
        definition: Definition,
        run: fn(BrowserTools, ToolCall) -> Work,
    ) {
        let tools = tools.clone();
        toolbox.add(definition, move |call| {
            let (tools, note) = tools.for_one_call();
            let work = run(tools, call);
            async move { Ok(with_driver_note(work.await?, note.get().copied())) }
        });
    }
    add(toolbox, tools, list_panes(), BrowserTools::list_panes);
    add(toolbox, tools, open_pane(), BrowserTools::open_pane);
    add(toolbox, tools, close_pane(), BrowserTools::close_pane);
    add(toolbox, tools, navigate(), BrowserTools::navigate);
    add(toolbox, tools, screenshot(), BrowserTools::screenshot);
    add(
        toolbox,
        tools,
        screenshot_element(),
        BrowserTools::screenshot_element,
    );
    add(toolbox, tools, query_dom(), BrowserTools::query_dom);
    add(toolbox, tools, query_all(), BrowserTools::query_all);
    add(toolbox, tools, bounding_box(), BrowserTools::bounding_box);
    add(toolbox, tools, console(), BrowserTools::console);
    add(toolbox, tools, wait(), BrowserTools::wait);
    add(toolbox, tools, click(), BrowserTools::click);
    add(toolbox, tools, type_text(), BrowserTools::type_text);
    add(toolbox, tools, keypress(), BrowserTools::keypress);
    add(toolbox, tools, drag(), BrowserTools::drag);
    add(toolbox, tools, hover(), BrowserTools::hover);
    add(toolbox, tools, scroll(), BrowserTools::scroll);
    add(toolbox, tools, select_option(), BrowserTools::select_option);
    add(toolbox, tools, drop_files(), BrowserTools::drop_files);
    add(toolbox, tools, history(), BrowserTools::history);
    add(toolbox, tools, network(), BrowserTools::network);
    add(toolbox, tools, handle_dialog(), BrowserTools::handle_dialog);
    add(toolbox, tools, set_viewport(), BrowserTools::set_viewport);
    add(toolbox, tools, throttle(), BrowserTools::throttle);
    add(toolbox, tools, pop_out(), BrowserTools::pop_out);
    add(toolbox, tools, dock(), BrowserTools::dock);
    add(toolbox, tools, eval(), BrowserTools::evaluate);
}
