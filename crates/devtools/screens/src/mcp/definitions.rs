//! What an agent reads of each preview tool, and what the tool asks the server of the preview.

use std::time::Duration;

use kangentic_agent_mcp_http::tools::browser_capture_file::{
    CAPTURE_COPY_DESCRIPTION, CapturePrefix,
};
use kangentic_mcp_server::schema::{
    ObjectSchema, SchemaExt, array, boolean, number, object, one_of, record, string, unknown,
};
use kangentic_mcp_server::{Access, Definition};

use super::bridge::{Request, Sent, Wait};

const OWN_WINDOW_CAPTURE_TIMEOUT: Duration = Duration::from_millis(22_000);
/// The longest window of `scroll-latency`, and half a minute for the rest.
const SCROLL_LATENCY_TIMEOUT: Duration = Duration::from_millis(110_000 + 30_000);

/// A tool that passes its call on to the server of a preview.
pub(super) struct PreviewTool {
    pub definition: Definition,
    pub request: Request,
}

/// The preview a call is for.
fn instance_field(fields: ObjectSchema) -> ObjectSchema {
    fields.field(
        "instanceId",
        string().optional().describe(
            "Optional instanceId - the absolute worktree path identifying the preview to target. Omit to \
            use the single running instance in this project; the call errors if more than one is running. \
            Use kangentic_devtools_list_instances to discover instanceIds, including a preview in another \
            project.",
        ),
    )
}

pub(super) fn list_instances() -> Definition {
    Definition::new("kangentic_devtools_list_instances")
        .description(
            "Enumerate every kangentic worktree on this machine and report whether a /preview is currently \
            bound to each. Each entry has worktree path, branch, dirty flag, lockfile presence, and \
            lockfileStatus (responding | stale | absent). Use the worktree path as `instanceId` for any \
            other devtools tool. Dev-only.",
        )
        .arguments(object())
        .access(Access::ReadOnly)
}

fn engine_state() -> PreviewTool {
    PreviewTool {
        request: Request::get("/engine-state", &[Sent::Given("sessionId")]),
        definition: Definition::new("kangentic_devtools_engine_state")
            .description(
                "Live ActivityStatsSnapshot for one or every running session in the inspected \
            preview. Returns the in-memory engine state (counters, dominant reason, recent \
            transitions) - strictly fresher than the disk dump. Dev-only.",
            )
            .arguments(instance_field(
                object().field(
                    "sessionId",
                    string()
                        .optional()
                        .describe("Limit to one session. Omit for all sessions."),
                ),
            ))
            .access(Access::ReadOnly),
    }
}

fn renderer_state() -> PreviewTool {
    PreviewTool {
        request: Request::get("/renderer-state", &[]),
        definition: Definition::new("kangentic_devtools_renderer_state")
            .description(
                "Aggregated Zustand snapshot for the inspected preview: board, session, project, \
            config, backlog, toast, transient, scroll, focus, plus ring buffers (recentToasts, \
            dialogHistory, recentIpcErrors). Useful for \"what does the renderer currently think \
            is true\". Dev-only.",
            )
            .arguments(instance_field(object()))
            .access(Access::ReadOnly),
    }
}

fn store_state() -> PreviewTool {
    PreviewTool {
        request: Request::get("/store-state", &[Sent::Given("store"), Sent::Given("path")]),
        definition: Definition::new("kangentic_devtools_store_state")
            .description(
                "Read a single renderer Zustand store by name, optionally drilling into a dot/bracket \
            `path` (e.g. \"dialogSessionIds[0]\", \"boardConfig.columns[0]\", \
            \"sessionActivity['<id>']\"). Returns the sanitized state (Map -> object, Set -> \
            array, large arrays + deep nesting truncated). Unlike \
            kangentic_devtools_renderer_state (a fixed summary), this reads the FULL \
            source-of-truth state for any registered store. Registered stores: backlog, board, \
            config, project, session, toast. Unknown store names return an error plus the \
            available list. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "store",
                        string().describe(
                            "Store name: backlog | board | config | project | session | \
            toast.",
                        ),
                    )
                    .field(
                        "path",
                        string().optional().describe(
                            "Optional dot/bracket path into the store state. Omit to return \
            the whole store.",
                        ),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn event_loop_lag() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/event-loop-lag",
            &[
                Sent::Given("launch"),
                Sent::Given("since"),
                Sent::Given("until"),
                Sent::Given("limit"),
            ],
        )
        .only_with("launch"),
        definition: Definition::new("kangentic_devtools_event_loop_lag")
            .description(
                "Freeze flight recorder: event-loop lag for the MAIN process AND the RENDERER of the \
            inspected instance. Each report carries the recorded recent stalls (UTC timestamp + \
            duration ms), the worst stall, and the spike count, so a freeze is diagnosed \
            RETROACTIVELY - call this AFTER a user reports lag/freezing to see exactly when and \
            for how long each thread blocked, without having been probing at that instant. The \
            renderer report also carries `recentLongFrames`, which answers WHAT ran rather than \
            only when: each long animation frame lists its heaviest scripts with the source URL \
            and function name that registered them, plus `forcedLayoutMs` (read/write thrash) \
            and a `styleLayoutMs` vs script-time split that says whether the cost was JS, \
            style/layout, or forced reflow. Long frames and lag spikes share a wall-clock stamp, \
            so they line up by timestamp. The main report carries `recentSlowSyncWork`, the same \
            idea for the main process: every synchronous span the known suspects wrap in \
            `timeSyncWork` (the metrics snapshot transaction, the status and events file reads, \
            the embedding writeback, the task list read) that ran 16ms or longer, with its \
            label, so a main spike whose window holds a span is attributed and one with no span \
            points at work that is not wrapped yet. `workflowEngine` reports the workflow \
            engine's last 200 evaluations (samples, p95Ms, maxMs) against its 2 ms budget. The \
            main report is always present; the renderer report needs an attached debugger (it \
            reports `unavailable` otherwise), and `recentLongFrames` is `unavailable` where the \
            runtime lacks the long-animation-frame entry type. `stallProfiler.profiles` names \
            the heaviest functions of each main stall of 75 ms or more. `diagnostics` is what \
            the Developer diagnostics themselves cost main, per diagnostic, with `pass` and \
            `violations` against their budget (no hold of 16 ms, under 0.1% of main's time). \
            These records are also written to disk as they happen, per launch: `launches` lists \
            the launches on disk, and passing `launch` reads one back after a restart (its \
            startup timeline, stalls, spikes, slow spans, delay windows and renderer long \
            frames) instead of the live report. Dev-only.",
            )
            .arguments(
                instance_field(object())
                    .field(
                        "launch",
                        string().optional().describe(
                            "Read one launch from the on-disk journal instead of the live \
            report: `previous` (the run before this one), `current`, or an \
            id from `launches`.",
                        ),
                    )
                    .field(
                        "since",
                        string().optional().describe(
                            "With `launch`: keep only records at or after this UTC ISO \
            time.",
                        ),
                    )
                    .field(
                        "until",
                        string().optional().describe(
                            "With `launch`: keep only records at or before this UTC ISO \
            time.",
                        ),
                    )
                    .field(
                        "limit",
                        number().int().positive().optional().describe(
                            "With `launch`: the most of each kind of record to return, \
            newest kept. Default 500.",
                        ),
                    ),
            )
            .access(Access::ReadOnly),
    }
}

fn pty_pipeline() -> PreviewTool {
    PreviewTool {
        request: Request::get("/pty-pipeline", &[]),
        definition: Definition::new("kangentic_devtools_pty_pipeline")
            .description(
                "Per-session terminal output-pipeline stats for the inspected instance: pending \
            (un-flushed) buffer size, scrollback size, backpressure state (paused + bytes in \
            flight to the renderer), and whether each session is focused (emitting to the \
            renderer). Diagnoses terminal-driven lag - a paused session with high in-flight \
            bytes, or a ballooning pending buffer, is a flooding agent throttling the renderer. \
            Pair with kangentic_devtools_event_loop_lag when a freeze coincides with heavy agent \
            output. Dev-only.",
            )
            .arguments(instance_field(object()))
            .access(Access::ReadOnly),
    }
}

fn memory_census() -> PreviewTool {
    PreviewTool {
        request: Request::get("/memory-census", &[]).wait(Wait::Up(Duration::from_millis(25_000))),
        definition: Definition::new("kangentic_devtools_memory_census")
            .description(
                "Take one low-memory census now, without a low spell (Windows only): who holds the \
            commit charge, in the buckets a Sentry census event carries (`tags`), plus each task \
            tag's largest processes by label (`detailLines`: size, whether an earlier session of \
            a live task started it, whether its parent is gone). Also written to the instance's \
            log as `[host-memory] census` lines. Reports nothing to Sentry. The census \
            classifies against the instance's own PTYs and database, so to measure the processes \
            of the tasks you dogfood on, pass the main checkout as `instanceId`, not a /preview. \
            Dev-only.",
            )
            .arguments(instance_field(object()))
            .access(Access::ReadOnly),
    }
}

fn scroll_latency() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/scroll-latency",
            &[
                Sent::Given("sessionId"),
                Sent::Given("durationMs"),
                Sent::Given("input"),
                Sent::Given("drive"),
                Sent::Given("profileHost"),
            ],
        )
        .wait(Wait::Up(SCROLL_LATENCY_TIMEOUT)),
        definition: Definition::new("kangentic_devtools_scroll_latency")
            .description(
                "Time a fullscreen agent terminal's scroll (or, with `drive.kind: \"keys\"`, typing) \
            from the input to the painted frame and split it into the agent's share and \
            Kangentic's. Also reports each session's output totals over the window (host \
            flushes, characters, backpressure pauses, renderer arrivals, and the longest gap \
            between flushes and between arrivals, which names the terminal that froze) and CPU \
            time per app process. Arms a probe in the renderer and one in the pty host, then \
            either drives trusted wheel ticks into `sessionId`'s terminal (`drive`) or records \
            whatever scrolling happens for `durationMs` (no `drive`: scroll by hand meanwhile). \
            Per session it reports p50/p95/p99/max of each leg: xterm's wheel handling, the \
            transport between the renderer and the host (both directions, from pairing renderer \
            and host reports by order, and split into its two hops as `transportLegs` by \
            aligning the clocks to about a millisecond), the agent's answer (PTY write to its \
            first output, `isolated` = answered before the next report left), the host's flush \
            wait, the parse and the paint wait, plus a one-line `summary`. A keys drive adds \
            `keyToSend` and `keyToPainted`, timed from each key's own keydown event, so a \
            renderer frame the key waited behind counts, and `slowKeys`, the count of keys that \
            took 50 ms or more. Also the 16 ms flush timer's real delay, the host's event-loop \
            delay, host stalls and labelled work in the window, renderer long frames, and with \
            `profileHost` a CPU profile of the host thread (top self time, saved as a \
            .cpuprofile). The window must be on screen and unoccluded or no frames paint. \
            Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "sessionId",
                        string().optional().describe(
                            "The session whose terminal to drive, or to narrow the report \
            to. Required with `drive`.",
                        ),
                    )
                    .field(
                        "durationMs",
                        number()
                            .int()
                            .positive()
                            .max(110_000)
                            .optional()
                            .describe("Record-only window when `drive` is omitted. Default 15000."),
                    )
                    .field(
                        "input",
                        one_of(["mouse", "key"]).optional().describe(
                            "Record-only windows: time wheel reports (default) or typed \
            keystrokes.",
                        ),
                    )
                    .field(
                        "drive",
                        object()
                            .field(
                                "kind",
                                one_of(["wheel", "keys"]).optional().describe(
                                    "wheel (default) scrolls; keys types x then Backspace `ticks` \
            times each into the focused terminal, never Enter. Time keys \
            on an idle session: into a streaming one the stream stands in \
            for the echo.",
                                ),
                            )
                            .field(
                                "ticks",
                                number().int().positive().max(500).optional().describe(
                                    "Wheel ticks per direction, or x/Backspace pairs. Default 20. \
            Cut to what fits a 110 s window.",
                                ),
                            )
                            .field(
                                "intervalMs",
                                number().positive().max(5_000).optional().describe(
                                    "Milliseconds between ticks. Default 50. Use 300+ for isolated \
            notches.",
                                ),
                            )
                            .field(
                                "direction",
                                one_of(["up", "down", "up-then-down"]).optional().describe(
                                    "Default up-then-down, which leaves the view where it started.",
                                ),
                            )
                            .field(
                                "deltaY",
                                number()
                                    .positive()
                                    .max(2_000)
                                    .optional()
                                    .describe("CSS pixels per tick. Default 100, one Windows wheel notch."),
                            )
                            .field(
                                "settleMs",
                                number()
                                    .min(0)
                                    .max(30_000)
                                    .optional()
                                    .describe("Wait after the last tick for its answer. Default 1500."),
                            )
                            .optional()
                            .describe("Drive the wheel instead of waiting for a person to scroll."),
                    )
                    .field(
                        "profileHost",
                        boolean().optional().describe(
                            "Also CPU-profile the pty host thread for the window. Default \
            false.",
                        ),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn terminal_state() -> PreviewTool {
    PreviewTool {
        request: Request::get("/terminal-state", &[]),
        definition: Definition::new("kangentic_devtools_terminal_state")
            .description(
                "Every layer's view of each live terminal, joined: the PTY grid main holds \
            (ptyCols/ptyRows, the width the buffered bytes were DRAWN at, plus any \
            stashed/desktop dimensions and whether a post-resize repaint is outstanding), each \
            mounted xterm's grid and container geometry (cols/rows, host, viewport clientWidth \
            vs offsetWidth, rendered screen size, wrapped-line count) and which surface hosts \
            it, plus the derived invariants ptyMatchesGrid / colsDrift / gridOverflowPx / \
            composedCols / composedMatchesPty. composedCols is the THIRD layer: the width the \
            agent TUI is actually composing rows at, derived from full-width rule runs and ECH \
            spans in its raw byte ring (null for a session not in alt-screen); \
            composedColsSampleCount is how many byte-stream samples corroborate that width. \
            composedMatchesPty false while ptyMatchesGrid is true is the verdict the other \
            invariants structurally cannot reach - every Kangentic layer agrees and the CHILD \
            missed the resize (rows glued together at wrong offsets, or clipped), the \
            spawn-window ConPTY race. Use for any terminal that looks mis-sized, clipped, \
            wrapped, blank, or frozen: a PTY whose width has drifted from the grid showing it \
            cannot self-correct (xterm re-sends dimensions only when its OWN size changes), and \
            that gap is invisible from either process alone. Also reports sessions main knows \
            about that no xterm is mounted for, and the pty-pipeline backpressure stats. \
            Dev-only.",
            )
            .arguments(instance_field(object()))
            .access(Access::ReadOnly),
    }
}

fn terminal_forensics() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/terminal-forensics",
            &[Sent::Given("sessionId"), Sent::Given("rawTailBytes")],
        ),
        definition: Definition::new("kangentic_devtools_terminal_forensics")
            .description(
                "Row-by-row forensics for ONE session, joining the three layers that can disagree: \
            the renderer's xterm viewport (per-row text, cursor, alt-screen flag, DECSTBM \
            margins), main's parsed grid (its own headless frame re-parsed to rows), and the \
            tail of the raw PTY byte ring with control bytes escaped. Use when rows are MISSING \
            or blank rather than mis-sized - kangentic_devtools_terminal_state reports how many \
            rows have content, this reports which. Reading it: text absent from the raw tail \
            means the agent never sent it (upstream); present in the raw tail and main's grid \
            but not the renderer's means it was lost in the IPC/queue/write path; present in \
            both grids means the data is fine and the fault is paint, which a same-instant \
            kangentic_devtools_screenshot_element on .xterm-screen confirms. Caveat: main's grid \
            comes from a bare serialize with no tail fold, so a capture taken MID-STREAM can \
            trail the renderer by a frame - capture while the TUI is idle. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "sessionId",
                        string().describe(
                            "Session to dump. Get one from \
            kangentic_devtools_terminal_state.",
                        ),
                    )
                    .field(
                        "rawTailBytes",
                        number().int().min(1).max(262_144).optional().describe(
                            "Raw ring tail to return, in bytes before escaping. Default \
            49152.",
                        ),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn screenshot() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/screenshot",
            &[
                Sent::Given("format"),
                Sent::Given("quality"),
                Sent::Flag("fullPage"),
                Sent::Given("maxBytes"),
                Sent::Given("maxKb"),
            ],
        )
        .wait(Wait::Up(OWN_WINDOW_CAPTURE_TIMEOUT))
        .picture(CapturePrefix::Screenshot),
        definition: Definition::new("kangentic_devtools_screenshot")
            .description(format!(
                "Capture the inspected preview window. Returns an MCP image content block inline \
            (under ~3.5MB) or a resource_link to a file when the capture exceeds the inline \
            ceiling. The response also carries metadata: viewport dims, image dims, \
            deviceScaleFactor (so image-space coords can be mapped to viewport-space). Defaults: \
            jpeg q80 (q75 for fullPage); pass `format: \"png\"` for lossless. For specific \
            components prefer kangentic_devtools_screenshot_element to clip down before \
            capture.{CAPTURE_COPY_DESCRIPTION} Dev-only."
            ))
            .arguments(instance_field(
                object()
                    .field(
                        "format",
                        one_of(["png", "jpeg"])
                            .optional()
                            .describe("Image format. Default jpeg."),
                    )
                    .field(
                        "quality",
                        number().int().min(1).max(100).optional().describe(
                            "JPEG quality 1-100. Ignored for PNG. Default 80 (75 fullPage).",
                        ),
                    )
                    .field(
                        "fullPage",
                        boolean()
                            .optional()
                            .describe("Capture beyond the viewport. Default false."),
                    )
                    .field(
                        "maxBytes",
                        number().int().positive().optional().describe(
                            "Decoded byte budget. The server retries with lower quality / \
            scale to fit, then falls back to a file when it cannot. \
            Bounded by the 3.5MB inline ceiling.",
                        ),
                    )
                    .field(
                        "maxKb",
                        number()
                            .int()
                            .positive()
                            .optional()
                            .describe("Convenience alias for maxBytes expressed in KB."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn screenshot_element() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/screenshot-element",
            &[
                Sent::Given("selector"),
                Sent::Given("format"),
                Sent::Given("quality"),
                Sent::Given("maxBytes"),
                Sent::Given("maxKb"),
            ],
        )
        .wait(Wait::Up(OWN_WINDOW_CAPTURE_TIMEOUT))
        .picture(CapturePrefix::Element),
        definition: Definition::new("kangentic_devtools_screenshot_element")
            .description(format!(
                "Capture only the element matching `selector`, clipped to its bounding box. Returns a \
            PNG inline (default; small clips stay well under the inline ceiling) or a \
            resource_link to a file when the capture is unusually large.{CAPTURE_COPY_DESCRIPTION} Dev-only."
            ))
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().describe("CSS selector. Defaults to clipping the matched element's box."),
                    )
                    .field(
                        "format",
                        one_of(["png", "jpeg"]).optional().describe(
                            "Image format. Default png (element clips usually fit \
            losslessly).",
                        ),
                    )
                    .field(
                        "quality",
                        number()
                            .int()
                            .min(1)
                            .max(100)
                            .optional()
                            .describe("JPEG quality 1-100. Ignored for PNG."),
                    )
                    .field(
                        "maxBytes",
                        number().int().positive().optional().describe(
                            "Decoded byte budget; the server fits to size or falls back to \
            a file.",
                        ),
                    )
                    .field(
                        "maxKb",
                        number()
                            .int()
                            .positive()
                            .optional()
                            .describe("Convenience alias for maxBytes expressed in KB."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn query_dom() -> PreviewTool {
    PreviewTool {
        request: Request::get("/dom", &[Sent::Given("selector"), Sent::Flag("includeBox")]),
        definition: Definition::new("kangentic_devtools_query_dom")
            .description(
                "Return the outer HTML of the first element matching `selector`. Useful to verify \
            what is rendered: check whether a dialog opened, a button is enabled, an error \
            banner is showing. Selector forms: standard CSS, or `text=\"Cancel\"` (exact text), \
            `text*=\"Cancel\"` (substring), `aria=\"Cancel\"` (accessible name) - the same forms \
            work on every selector-taking tool. Pass `includeBox: true` to also get the \
            {x,y,width,height} bounding box in one call. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().describe(
                            "CSS selector, or `text=\"...\"` / `text*=\"...\"` / \
            `aria=\"...\"`.",
                        ),
                    )
                    .field(
                        "includeBox",
                        boolean().optional().describe(
                            "Include {x,y,width,height} bounding box in the response. \
            Default false.",
                        ),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn query_all() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/query-all",
            &[
                Sent::Given("selector"),
                Sent::Flag("includeHtml"),
                Sent::Given("limit"),
            ],
        ),
        definition: Definition::new("kangentic_devtools_query_all")
            .description(
                "Like kangentic_devtools_query_dom but returns EVERY element matching `selector`, \
            each with its tag, attributes, and viewport-space box \
            {x,y,width,height,top,right,bottom,left}. Use to measure N elements in one call \
            (e.g. two docked window frames) instead of fragile :nth-child selectors. Set \
            `includeHtml: true` to also get each element's outerHTML (clipped per element). \
            `box` is getBoundingClientRect-based (viewport CSS px) - for the raw CDP box-model \
            quads of a single element use kangentic_devtools_bounding_box. Selector forms: CSS, \
            `text=\"...\"`, `text*=\"...\"`, `aria=\"...\"`. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().describe(
                            "CSS selector, or `text=\"...\"` / `text*=\"...\"` / \
            `aria=\"...\"`.",
                        ),
                    )
                    .field(
                        "includeHtml",
                        boolean()
                            .optional()
                            .describe("Include each element's (clipped) outerHTML. Default false."),
                    )
                    .field(
                        "limit",
                        number()
                            .int()
                            .min(1)
                            .max(1_000)
                            .optional()
                            .describe("Max elements returned. Default 100."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn computed_style() -> PreviewTool {
    PreviewTool {
        request: Request::get("/computed-style", &[Sent::Given("selector")]),
        definition: Definition::new("kangentic_devtools_computed_style")
            .description(
                "Return the full computed CSS style for the first element matching `selector`. Useful \
            for \"is this rendered but invisible?\" debugging. Dev-only.",
            )
            .arguments(instance_field(
                object().field("selector", string().describe("CSS selector.")),
            ))
            .access(Access::ReadOnly),
    }
}

fn bounding_box() -> PreviewTool {
    PreviewTool {
        request: Request::get("/bounding-box", &[Sent::Given("selector")]),
        definition: Definition::new("kangentic_devtools_bounding_box")
            .description(
                "Return the layout box (content / padding / border / margin quads + width / height) \
            of the first element matching `selector`. Dev-only.",
            )
            .arguments(instance_field(
                object().field("selector", string().describe("CSS selector.")),
            ))
            .access(Access::ReadOnly),
    }
}

fn bounding_box_all() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/bounding-box-all",
            &[Sent::Given("selector"), Sent::Given("limit")],
        ),
        definition: Definition::new("kangentic_devtools_bounding_box_all")
            .description(
                "Return the viewport-space box {x,y,width,height,top,right,bottom,left} and tag for \
            EVERY element matching `selector`. The lean multi-element measurement tool (no \
            attributes, no HTML). Use kangentic_devtools_query_all when you also need \
            attributes/HTML, or kangentic_devtools_bounding_box for one element's raw CDP \
            box-model quads. Selector forms: CSS, `text=\"...\"`, `text*=\"...\"`, \
            `aria=\"...\"`. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().describe(
                            "CSS selector, or `text=\"...\"` / `text*=\"...\"` / \
            `aria=\"...\"`.",
                        ),
                    )
                    .field(
                        "limit",
                        number()
                            .int()
                            .min(1)
                            .max(1_000)
                            .optional()
                            .describe("Max elements returned. Default 100."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn accessibility_tree() -> PreviewTool {
    PreviewTool {
        request: Request::get("/accessibility-tree", &[])
            .wait(Wait::Up(Duration::from_millis(10_000))),
        definition: Definition::new("kangentic_devtools_accessibility_tree")
            .description(
                "Return the full accessibility tree for the inspected preview window. Semantic \
            structure (roles + names + values) - much smaller and easier to reason about than \
            the raw DOM. Dev-only.",
            )
            .arguments(instance_field(object()))
            .access(Access::ReadOnly),
    }
}

fn mutations() -> PreviewTool {
    PreviewTool {
        request: Request::get("/mutations", &[Sent::Given("sinceMs")]),
        definition: Definition::new("kangentic_devtools_mutations")
            .description(
                "Return DOM mutations recorded in the last `sinceMs` milliseconds. Each mutation \
            reports target (selector), kind (childList | attributes | characterData), counts of \
            added / removed nodes. Useful for \"what changed when I clicked X?\". Dev-only.",
            )
            .arguments(instance_field(
                object().field(
                    "sinceMs",
                    number()
                        .int()
                        .positive()
                        .max(60_000)
                        .optional()
                        .describe("Window in ms. Default 5000."),
                ),
            ))
            .access(Access::ReadOnly),
    }
}

fn react_tree() -> PreviewTool {
    PreviewTool {
        request: Request::get("/react-tree", &[Sent::Given("maxDepth")]),
        definition: Definition::new("kangentic_devtools_react_tree")
            .description(
                "Return a names-only tree of the Dioxus components on the page, from the root of the \
            app. Siblings can stand in another order than on the page. Useful for spotting \"which component is mounted where\". Dev-only.",
            )
            .arguments(instance_field(
                object().field(
                    "maxDepth",
                    number()
                        .int()
                        .min(1)
                        .max(20)
                        .optional()
                        .describe("Recursion depth. Default 6."),
                ),
            ))
            .access(Access::ReadOnly),
    }
}

fn react_recent_renders() -> PreviewTool {
    PreviewTool {
        request: Request::get("/react-recent-renders", &[Sent::Given("limit")]),
        definition: Definition::new("kangentic_devtools_react_recent_renders")
            .description(
                "Return the most recent component renders. Each entry has timestamp, component name, \
            source file (always null, because Dioxus does not keep it), and render duration. \
            Useful for \"what re-rendered when I did X?\". Dev-only.",
            )
            .arguments(instance_field(
                object().field(
                    "limit",
                    number()
                        .int()
                        .min(1)
                        .max(100)
                        .optional()
                        .describe("Max entries. Default 50."),
                ),
            ))
            .access(Access::ReadOnly),
    }
}

fn console() -> PreviewTool {
    PreviewTool {
        request: Request::get(
            "/console",
            &[Sent::Given("since"), Sent::Given("level"), Sent::Given("limit")],
        ),
        definition: Definition::new("kangentic_devtools_console")
            .description(
                "Read the last N renderer Console messages captured by the CDP `Console.messageAdded` \
            event. Separate from `kangentic_tail_logs` which reads the persistent product log \
            file: the CDP ring is in-memory, lossy, and includes browser-emitted console \
            messages that may not flow through console.*. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "since",
                        string()
                            .optional()
                            .describe("Filter to entries with ts >= since (ISO 8601)."),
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
                            .describe("Max entries. Default 100."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn click() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/click",
            &[
                Sent::Given("selector"),
                Sent::Given("x"),
                Sent::Given("y"),
                Sent::Given("coordSpace"),
                Sent::Given("button"),
            ],
        ),
        definition: Definition::new("kangentic_devtools_click")
            .description(
                "Dispatch a real mouse click. Either pass `selector` to click the centroid of the \
            matched element, or pass `x` and `y` for absolute coordinates. When picking coords \
            from a screenshot, set `coordSpace: \"image\"` so the server divides by \
            deviceScaleFactor before dispatching - skips the coord-scaling math the agent would \
            otherwise have to do. Pass `button: \"right\"` for a real right-click: the result's \
            `nativeMenu` says whether one of the app's native context menus (the image menu with \
            Copy Image, or the Copy/Paste/Select All menu) opened, lists its items, and the call \
            closes it. `opened: false` means the page handled the contextmenu event itself. For \
            multi-step sequences, prefer kangentic_devtools_script - it cuts MCP overhead by \
            ~10x. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().optional().describe("CSS selector to click."),
                    )
                    .field(
                        "x",
                        number()
                            .optional()
                            .describe("X coordinate (alternative to selector). See coordSpace."),
                    )
                    .field(
                        "y",
                        number()
                            .optional()
                            .describe("Y coordinate. See coordSpace."),
                    )
                    .field(
                        "coordSpace",
                        one_of(["viewport", "image"]).optional().describe(
                            "Coordinate space for x/y. \"viewport\" (default) is CSS pixels \
            matching window.innerWidth. \"image\" is screenshot pixels - \
            server divides by deviceScaleFactor.",
                        ),
                    )
                    .field(
                        "button",
                        one_of(["left", "right", "middle"])
                            .optional()
                            .describe("Mouse button to press. Default left."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn type_text() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/type",
            &[
                Sent::Given("selector"),
                Sent::Given("text"),
                Sent::Given("clearFirst"),
            ],
        ),
        definition: Definition::new("kangentic_devtools_type")
            .description(
                "Type text into the focused field. Pass `selector` to focus + click first (CSS, \
            `text=\"...\"`, or `aria=\"...\"`); pass `clearFirst: true` to Ctrl+A then Backspace \
            before typing. Use kangentic_devtools_keypress for chord shortcuts. For multi-step \
            sequences, prefer kangentic_devtools_script - it cuts MCP overhead by ~10x. \
            Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string()
                            .optional()
                            .describe("CSS selector to focus before typing."),
                    )
                    .field("text", string().describe("Literal text to type."))
                    .field(
                        "clearFirst",
                        boolean()
                            .optional()
                            .describe("Clear the field before typing. Default false."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn keypress() -> PreviewTool {
    PreviewTool {
        request: Request::post("/keypress", &[Sent::Given("keys")]),
        definition: Definition::new("kangentic_devtools_keypress")
            .description(
                "Dispatch a keyboard chord like `Ctrl+Shift+P`, `Escape`, `Enter`, `Tab`, `ArrowUp`, \
            etc. Modifiers: Ctrl, Shift, Alt, Meta (alias Cmd). Single-character keys like `a` \
            work. For multi-step sequences, prefer kangentic_devtools_script - it cuts MCP \
            overhead by ~10x. Dev-only.",
            )
            .arguments(instance_field(object().field(
                "keys",
                string().describe("Key combo (e.g. \"Ctrl+Shift+P\", \"Escape\")."),
            )))
            .access(Access::Mutating),
    }
}

fn drag() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/drag",
            &[
                Sent::Given("fromSelector"),
                Sent::Given("toSelector"),
                Sent::Given("steps"),
            ],
        ),
        definition: Definition::new("kangentic_devtools_drag")
            .description(
                "Simulate a drag: press at the centroid of `fromSelector`, smooth-move through \
            `steps` intermediate positions to the centroid of `toSelector`, release. Selectors \
            accept CSS, `text=\"...\"`, or `aria=\"...\"`. Use this to drag tasks between \
            columns or reorder items. For multi-step sequences, prefer kangentic_devtools_script \
            - it cuts MCP overhead by ~10x. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "fromSelector",
                        string().describe("CSS selector of the element to drag from."),
                    )
                    .field(
                        "toSelector",
                        string().describe("CSS selector of the drop target."),
                    )
                    .field(
                        "steps",
                        number()
                            .int()
                            .min(2)
                            .max(50)
                            .optional()
                            .describe("Number of intermediate mouseMove events. Default 10."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn drop_files() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/drop-files",
            &[Sent::Given("selector"), Sent::Given("paths")],
        ),
        definition: Definition::new("kangentic_devtools_drop_files")
            .description(
                "Drop OS files on an element, the way a drag out of the file manager lands: \
            dispatches dragEnter, dragOver and drop at the centroid of `selector` with the given \
            absolute paths as the drag data. The page receives real File objects backed by those \
            paths (webUtils.getPathForFile resolves them), which no in-page simulation can \
            produce. Use it to verify a file-drop feature end-to-end, e.g. dropping an image \
            onto a terminal. Paths must exist. Selector accepts CSS, `text=\"...\"`, or \
            `aria=\"...\"`. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string().describe("CSS selector of the drop target."),
                    )
                    .field(
                        "paths",
                        array(string())
                            .min(1)
                            .describe("Absolute paths of the files to drop, in order."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn wait() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/wait",
            &[
                Sent::Given("selector"),
                Sent::Given("domText"),
                Sent::Given("timeoutMs"),
                Sent::Given("intervalMs"),
            ],
        )
        .wait(Wait::AsLongAsAsked),
        definition: Definition::new("kangentic_devtools_wait")
            .description(
                "Block until a selector resolves, contains `domText`, or the timeout elapses. \
            Replaces \"click then poll DOM 5 times\" round-trips with one server-side wait. \
            Selector accepts CSS, `text=\"...\"`, or `aria=\"...\"`. For multi-step sequences, \
            prefer kangentic_devtools_script - it cuts MCP overhead by ~10x. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "selector",
                        string()
                            .optional()
                            .describe("CSS selector that must resolve."),
                    )
                    .field(
                        "domText",
                        string().optional().describe(
                            "Substring that must appear in the DOM (or in selector, when \
            both are given).",
                        ),
                    )
                    .field(
                        "timeoutMs",
                        number()
                            .int()
                            .positive()
                            .max(60_000)
                            .optional()
                            .describe("Hard timeout. Default 30000."),
                    )
                    .field(
                        "intervalMs",
                        number()
                            .int()
                            .min(50)
                            .max(1_000)
                            .optional()
                            .describe("Polling cadence. Default 100."),
                    ),
            ))
            .access(Access::ReadOnly),
    }
}

fn script() -> PreviewTool {
    PreviewTool {
        request: Request::post("/script", &[Sent::Given("steps"), Sent::Given("abortOnError")])
            .wait(Wait::Up(Duration::from_millis(60_000))),
        definition: Definition::new("kangentic_devtools_script")
            .description(
                "Execute an array of UI steps in order against the inspected preview. Each step: { \
            type: \"click\" | \"type\" | \"keypress\" | \"drag\" | \"wait\" | \"screenshot\" | \
            \"eval\", ...stepArgs }. Returns a step-by-step trace with ok/durationMs/error. \
            `screenshot` steps persist to disk and the trace entry carries `screenshotPath` + \
            `screenshotUri` (read via Read). `eval` steps carry the serialized return value as \
            `value` on their trace entry (requires Settings -> Developer -> Allow Unsafe \
            Operations). Selectors accept CSS, `text=\"...\"`, or `aria=\"...\"`. Cuts MCP \
            latency dramatically vs. one tool call per step. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "steps",
                        array(
                            object()
                                .field(
                                    "type",
                                    one_of([
                                        "click",
                                        "type",
                                        "keypress",
                                        "drag",
                                        "wait",
                                        "screenshot",
                                        "eval",
                                    ]),
                                )
                                .field("selector", string().optional())
                                .field("text", string().optional())
                                .field("keys", string().optional())
                                .field("fromSelector", string().optional())
                                .field("toSelector", string().optional())
                                .field("ms", number().int().positive().optional())
                                .field("expression", string().optional())
                                .field(
                                    "button",
                                    one_of(["left", "right", "middle"]).optional().describe(
                                        "click steps only. A right press reports and closes any native \
            menu in the step's `value`.",
                                    ),
                                ),
                        )
                        .describe("Ordered step list."),
                    )
                    .field(
                        "abortOnError",
                        boolean()
                            .optional()
                            .describe("Stop on the first failed step. Default true."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn eval() -> PreviewTool {
    PreviewTool {
        request: Request::post("/eval", &[Sent::Given("expression")]),
        definition: Definition::new("kangentic_devtools_eval")
            .description(
                "Evaluate a JavaScript expression in the inspected preview's renderer and return its \
            serialized value (e.g. `{ value: 2 }` for \"1 + 1\", or an array of element \
            measurements). The return value must be JSON-serializable - DOM nodes and functions \
            do not round-trip; return their measured/string form instead. Requires Settings -> \
            Developer -> Allow Unsafe Operations (returns an `eval-disabled` error otherwise). \
            That toggle is NOT the same as Settings -> Browser automation -> Allow Eval, which \
            gates kangentic_browser_eval in a task's Browser pane. For reading store state \
            prefer kangentic_devtools_store_state; for multi-element measurement prefer \
            kangentic_devtools_query_all - both work without it. Dev-only.",
            )
            .arguments(instance_field(object().field(
                "expression",
                string().describe(
                    "JavaScript expression to evaluate. Its value is returned \
            (awaited if a Promise).",
                ),
            )))
            .access(Access::Mutating),
    }
}

fn run_command() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/command",
            &[
                Sent::Given("command"),
                Sent::Given("params"),
                Sent::Given("projectId"),
            ],
        )
        .wait(Wait::Up(Duration::from_millis(30_000))),
        definition: Definition::new("kangentic_devtools_run_command")
            .description(
                "Run a product MCP command (the same handlers used by kangentic_create_task, \
            kangentic_list_tasks, etc.) inside a specific preview instance. Use this when an \
            ephemeral worktree preview is running and you want to operate on its task list - the \
            preview has its own data directory the outer agent's MCP server cannot see, so \
            passing `instanceId` here is the bridge. `command` accepts handler names like \
            \"create_task\", \"list_tasks\", \"list_columns\", \"move_task\", \"list_projects\". \
            `params` is the raw params shape the handler expects (matches the \
            kangentic_<command> tool inputs minus the `project` arg). Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "command",
                        string().describe(
                            "Command name (e.g. \"create_task\", \"list_tasks\", \
            \"list_columns\", \"list_projects\").",
                        ),
                    )
                    .field(
                        "params",
                        record(string(), unknown())
                            .optional()
                            .describe("Params object the handler expects."),
                    )
                    .field(
                        "projectId",
                        string().optional().describe(
                            "Optional project UUID to target inside the preview. Defaults \
            to the preview's currently open project.",
                        ),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn pty_input() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/pty-input",
            &[
                Sent::Given("sessionId"),
                Sent::Given("keys"),
                Sent::Given("bytes"),
            ],
        ),
        definition: Definition::new("kangentic_devtools_pty_input")
            .description(
                "Send input to a session's PTY. `keys` accepts named-key vocabulary (Enter, Escape, \
            Tab, Backspace, Ctrl+C, Ctrl+D, Up, Down, Left, Right) plus literal text. `bytes` \
            (base64) requires `developer.previewEvalEnabled` and writes raw bytes verbatim. Use \
            for typing into the Claude TUI inside a session. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field("sessionId", string().describe("Kangentic session id (UUID)."))
                    .field(
                        "keys",
                        string()
                            .optional()
                            .describe("Named key or literal text (XOR with bytes)."),
                    )
                    .field(
                        "bytes",
                        string().optional().describe(
                            "Base64-encoded raw bytes. Requires Settings -> Developer -> \
            Allow Unsafe Operations.",
                        ),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn inject_session_event() -> PreviewTool {
    PreviewTool {
        request: Request::post(
            "/inject-session-event",
            &[Sent::Given("sessionId"), Sent::Given("event")],
        ),
        definition: Definition::new("kangentic_devtools_inject_session_event")
            .description(
                "Synthesize a SessionEvent and feed it into the activity engine without spawning a \
            real CLI. Use for stress-testing engine state machines (Idle / Interrupted / \
            TurnEnd) without orchestrating a full session. Requires \
            `developer.previewEvalEnabled`. Dev-only.",
            )
            .arguments(instance_field(
                object()
                    .field(
                        "sessionId",
                        string().describe("Kangentic session id to target."),
                    )
                    .field(
                        "event",
                        unknown().describe("SessionEvent shape (see src/shared/types.ts)."),
                    ),
            ))
            .access(Access::Mutating),
    }
}

fn capture_trace() -> PreviewTool {
    PreviewTool {
        request: Request::post("/capture-trace", &[Sent::Given("sessionId")]),
        definition: Definition::new("kangentic_devtools_capture_trace")
            .description(
                "Bundle a session's passively-recorded input stream (events.jsonl + \
            status-deltas.jsonl + pty-chunks.jsonl) plus the engine's current recent-transitions \
            ring into .kangentic/traces/<ts>-<sessionId>/. The resulting directory can be copied \
            into tests/fixtures/replay/ to pin engine behavior. Requires the session's recorder \
            taps to have been active during the run (always-on in dev builds). Returns the \
            absolute trace directory path. Dev-only.",
            )
            .arguments(instance_field(object().field(
                "sessionId",
                string().describe("Kangentic session id to capture."),
            )))
            .access(Access::Mutating),
    }
}

/// Every tool that asks the server of a preview, in the order an agent reads them.
pub(super) fn all() -> [PreviewTool; 33] {
    [
        engine_state(),
        renderer_state(),
        store_state(),
        event_loop_lag(),
        pty_pipeline(),
        memory_census(),
        scroll_latency(),
        terminal_state(),
        terminal_forensics(),
        screenshot(),
        screenshot_element(),
        query_dom(),
        query_all(),
        computed_style(),
        bounding_box(),
        bounding_box_all(),
        accessibility_tree(),
        mutations(),
        react_tree(),
        react_recent_renders(),
        console(),
        click(),
        type_text(),
        keypress(),
        drag(),
        drop_files(),
        wait(),
        script(),
        eval(),
        run_command(),
        pty_input(),
        inject_session_event(),
        capture_trace(),
    ]
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Map, Value, json};

    use super::*;

    /// What the original's source has a tool ask for.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asks {
        name: String,
        method: String,
        path: String,
        only_with: Option<String>,
        sent: Option<Vec<String>>,
        timeout: Option<String>,
    }

    fn milliseconds(timeout: Option<&str>) -> f64 {
        match timeout {
            None => 5000.0,
            Some("OWN_WINDOW_CAPTURE_TIMEOUT_MS") => 22_000.0,
            Some("SCROLL_LATENCY_MAX_WINDOW_MS + 30_000") => 140_000.0,
            // With the 7 below.
            Some("(timeoutMs ?? 30000) + 1000") => 1007.0,
            Some(number) => number.replace('_', "").parse().unwrap(),
        }
    }

    #[test]
    fn each_tool_asks_what_the_original_asks() {
        let recorded = include_str!("../../fixtures/preview-tool-requests.json");
        let recorded: Value = serde_json::from_str(recorded).unwrap();
        let recorded = recorded["cases"][0]["output"].clone();
        let recorded: Vec<Asks> = serde_json::from_value(recorded).unwrap();
        // The one Dioxus has no answer for.
        let recorded = recorded
            .into_iter()
            .filter(|asks| !asks.name.ends_with("_react_query"));
        let recorded: Vec<Asks> = recorded.collect();
        let tools = all();
        assert_eq!(recorded.len(), tools.len());
        for (tool, asks) in tools.iter().zip(recorded) {
            assert_eq!(tool.definition.name(), asks.name);
            // The other argument of `react_tree` that Dioxus has no answer for.
            let sent = asks
                .sent
                .unwrap_or_default()
                .into_iter()
                .filter(|sent| sent != "rootSelector");
            let mut arguments = Map::from_iter([("instanceId".to_owned(), json!("not sent"))]);
            let mut expected = Map::new();
            for sent in sent {
                let (name, flag) = sent
                    .split_once(':')
                    .map_or((sent.as_str(), false), |(name, _)| (name, true));
                let given = if flag { json!(true) } else { json!(7) };
                arguments.insert(name.to_owned(), given);
                expected.insert(name.to_owned(), if flag { json!("true") } else { json!(7) });
            }
            if let Some(name) = asks.only_with {
                arguments.insert(name.clone(), json!("previous"));
                expected.insert(name, json!("previous"));
            }
            let (path, body) = tool.request.written(&arguments);
            if asks.method == "POST" {
                assert_eq!(
                    (path, body.unwrap()),
                    (asks.path, Value::Object(expected).to_string())
                );
            } else {
                let word = |value: &Value| value.as_str().map_or(value.to_string(), str::to_owned);
                let query: Vec<_> = (expected.iter())
                    .map(|(name, value)| format!("{name}={}", word(value)))
                    .collect();
                let query = if query.is_empty() {
                    String::new()
                } else {
                    format!("?{}", query.join("&"))
                };
                assert_eq!((path, body), (asks.path + &query, None));
            }
            assert_eq!(
                tool.request.timeout_ms(&arguments),
                milliseconds(asks.timeout.as_deref()),
                "{}",
                asks.name
            );
            let picture = match asks.name.as_str() {
                "kangentic_devtools_screenshot" => Some(CapturePrefix::Screenshot),
                "kangentic_devtools_screenshot_element" => Some(CapturePrefix::Element),
                _ => None,
            };
            assert_eq!(tool.request.picture, picture);
        }
    }
}
