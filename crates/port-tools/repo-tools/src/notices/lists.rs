//! What others wrote, and where it is.

/// Something of others, and the places that hold it.
pub struct Part {
    pub name: &'static str,
    pub at: &'static [&'static str],
    pub texts: Texts,
}

/// Where the license texts of a part are.
pub enum Texts {
    /// In this package of `node_modules`.
    Npm(&'static str),
    /// In these files of the repo.
    Files(&'static [&'static str]),
    Said(&'static str),
}

/// A library that is shipped as it is, and whose package has no text.
pub struct Shipped {
    pub name: &'static str,
    pub files: &'static [&'static str],
    pub only_on_windows: bool,
}

/// npm packages that a crate names as the source of its code, icons, styles or tables, and where that is.
pub const PORTED: &[(&str, &[&str])] = &[
    ("@dnd-kit/core", &["crates/libraries/drag"]),
    ("@dnd-kit/sortable", &["crates/libraries/drag"]),
    ("@dnd-kit/utilities", &["crates/libraries/drag"]),
    (
        "@messageformat/parser",
        &["crates/shared/i18n/src/icu_message.rs"],
    ),
    (
        "@modelcontextprotocol/sdk",
        &["crates/libraries/mcp-server"],
    ),
    (
        "@tanstack/virtual-core",
        &[
            "crates/libraries/virtual-list",
            "crates/renderer/components/terminal/panes/src/event_rows.rs",
        ],
    ),
    ("@xterm/addon-search", &["crates/libraries/terminal-view"]),
    (
        "@xterm/addon-unicode11",
        &["crates/shared/domain/src/terminal/width.rs"],
    ),
    ("@xterm/addon-webgl", &["crates/libraries/terminal-view"]),
    ("@xterm/xterm", &["crates/libraries/terminal-view"]),
    ("@xyflow/react", &["crates/libraries/flow-canvas"]),
    ("@xyflow/system", &["crates/libraries/flow-canvas"]),
    ("brace-expansion", &["crates/libraries/glob"]),
    ("camera-controls", &["crates/libraries/graph-view"]),
    ("classcat", &["crates/libraries/flow-canvas"]),
    (
        "content-type",
        &["crates/libraries/mcp-server/src/refusal.rs"],
    ),
    ("d3-interpolate", &["crates/libraries/flow-canvas"]),
    ("d3-shape", &["crates/libraries/charts"]),
    (
        "github-slugger",
        &["crates/libraries/markdown/src/markdown_document_pipeline/slug.rs"],
    ),
    (
        "hast-util-raw",
        &["crates/libraries/markdown/src/markdown_document_pipeline/raw_html.rs"],
    ),
    (
        "hast-util-sanitize",
        &["crates/libraries/markdown/src/markdown_document_pipeline/sanitize.rs"],
    ),
    (
        "hast-util-to-parse5",
        &["crates/libraries/markdown/src/markdown_document_pipeline/properties.rs"],
    ),
    (
        "hast-util-to-string",
        &["crates/libraries/markdown/src/markdown_document_pipeline/tree.rs"],
    ),
    (
        "hastscript",
        &["crates/libraries/markdown/src/markdown_document_pipeline"],
    ),
    ("isexe", &["crates/main/agent/common/src/files/system.rs"]),
    (
        "lucide-react",
        &[
            "crates/renderer/kit/src/icon",
            "crates/renderer/utils/text/assets",
            "crates/main/agent/launch/src/board_prompts/icon_names.json",
            "src/main/board-prompts/icon-names.json",
        ],
    ),
    (
        "mdast-util-gfm-autolink-literal",
        &["crates/libraries/markdown/src/markdown_autolinks.rs"],
    ),
    (
        "mdast-util-to-hast",
        &["crates/libraries/markdown/src/markdown_nodes.rs"],
    ),
    (
        "micromark",
        &["crates/main/artifacts/src/originals/markdown.rs"],
    ),
    (
        "micromark-extension-gfm-autolink-literal",
        &["crates/libraries/markdown/src/markdown_autolinks.rs"],
    ),
    ("minimatch", &["crates/libraries/glob"]),
    ("monaco-editor", &["crates/libraries/diff-editor"]),
    ("pixelmatch", &["crates/libraries/pixelmatch"]),
    (
        "property-information",
        &["crates/libraries/markdown/src/markdown_document_pipeline/properties.rs"],
    ),
    ("react-colorful", &["crates/libraries/color-picker"]),
    (
        "react-markdown",
        &[
            "crates/libraries/markdown/src",
            "crates/renderer/components/common/src/markdown_renderer.rs",
        ],
    ),
    ("recharts", &["crates/libraries/charts"]),
    (
        "rehype-slug",
        &["crates/libraries/markdown/src/markdown_document_pipeline/slug.rs"],
    ),
    (
        "remove-markdown",
        &["crates/libraries/markdown/src/strip_markdown.rs"],
    ),
    ("tailwindcss", &["crates/renderer/kit/styles"]),
    ("three", &["crates/libraries/graph-view"]),
    (
        "trim-lines",
        &["crates/libraries/markdown/src/markdown_nodes.rs"],
    ),
    (
        "turndown",
        &["crates/libraries/markdown/src/markdown_paste_html.rs"],
    ),
    (
        "turndown-plugin-gfm",
        &["crates/libraries/markdown/src/markdown_paste_html.rs"],
    ),
    ("which", &["crates/main/agent/common/src/agent/which.rs"]),
];

/// The npm packages with the shipped libraries, in the version whose texts are in `SHIPPED`. A newer one needs its
/// texts read again.
pub const TEXTS_ARE_OF: &[(&str, &str)] = &[
    ("node-pty", "1.2.0-beta.19"),
    ("onnxruntime-node", "1.30.0"),
    ("sherpa-onnx-node", "2.0.4"),
];

pub const SHIPPED: &[Shipped] = &[
    Shipped {
        name: "onnxruntime 1.30.0 and 1.28.2",
        files: &[
            "crates/app/installer/notices/onnxruntime-LICENSE.txt",
            "crates/app/installer/notices/onnxruntime-ThirdPartyNotices.txt",
        ],
        only_on_windows: false,
    },
    Shipped {
        name: "DirectML 1.15.4",
        files: &[
            "crates/app/installer/notices/directml-LICENSE.txt",
            "crates/app/installer/notices/directml-ThirdPartyNotices.txt",
        ],
        only_on_windows: true,
    },
    Shipped {
        name: "sherpa-onnx 2.0.4",
        files: &["crates/app/installer/notices/sherpa-onnx-LICENSE.txt"],
        only_on_windows: false,
    },
    Shipped {
        name: "Microsoft Edge WebView2 loader",
        files: &["crates/app/installer/notices/webview2-LICENSE.txt"],
        only_on_windows: true,
    },
    Shipped {
        name: "Windows console (OpenConsole and conpty.dll) 1.25.260303002",
        files: &[
            "crates/app/installer/notices/windows-console-LICENSE.txt",
            "crates/app/installer/notices/windows-console-ThirdPartyNotices.txt",
        ],
        only_on_windows: true,
    },
];

/// Ported parts, marks and fonts that no npm package here has the text of. They are in the repo and in a package.
///
/// The repositories of the two Unicode projects have no license file. Their tables came through monaco-editor, so
/// the texts are the ones it hands them on with. Its other notices are read with its package.
pub const PORTED_WITHOUT_PACKAGE: &[Part] = &[
    Part {
        name: "@xterm/addon-serialize and @xterm/headless (MIT), whose packages have no text. It is that of xterm.js, where they are from",
        at: &["crates/main/pty/output/src/buffer"],
        texts: Texts::Npm("@xterm/xterm"),
    },
    Part {
        name: "Codicons",
        at: &["crates/libraries/diff-editor/src/page/codicon.ttf"],
        texts: Texts::Files(&["crates/libraries/diff-editor/src/page/codicon-LICENSE.txt"]),
    },
    Part {
        name: "collapse-whitespace (MIT)",
        at: &["crates/libraries/markdown/src/markdown_paste_html.rs"],
        texts: Texts::Files(&["crates/app/installer/notices/collapse-whitespace-LICENSE.txt"]),
    },
    Part {
        name: "lobe-icons (MIT)",
        at: &[
            "crates/renderer/components/common/src/marks/data.rs",
            "src/renderer/components/agent-marks.ts",
            "src/renderer/components/artifact-platform-marks.ts",
        ],
        texts: Texts::Files(&["crates/app/installer/notices/lobe-icons-LICENSE.txt"]),
    },
    Part {
        name: "Simple Icons (CC0-1.0)",
        at: &[
            "crates/renderer/components/common/src/marks/data.rs",
            "src/renderer/components/agent-marks.ts",
            "src/renderer/components/artifact-platform-marks.ts",
        ],
        texts: Texts::Files(&["crates/app/installer/notices/simple-icons-LICENSE.txt"]),
    },
    Part {
        name: "unicode-utils, by Alex Dima (MIT, says its package.json), a table of monaco-editor. https://github.com/alexdima/unicode-utils",
        at: &["crates/libraries/diff-editor/src/view/graphemes/table.rs"],
        texts: Texts::Files(&["crates/libraries/diff-editor/LICENSE-monaco.txt"]),
    },
    Part {
        name: "vscode-unicode-data, a table of monaco-editor. https://github.com/hediet/vscode-unicode-data",
        at: &["crates/libraries/diff-editor/src/view/unusual.rs"],
        texts: Texts::Files(&["crates/libraries/diff-editor/LICENSE-monaco.txt"]),
    },
];

/// What lies in the repo and in no package: what a build of the Electron app, a test or the web demo reads.
pub const REPO_ONLY: &[Part] = &[
    Part {
        name: "node-pty (MIT), its spawn-helper.cc with a block of our own",
        at: &["build/spawn-helper/spawn-helper.c"],
        texts: Texts::Npm("node-pty"),
    },
    Part {
        name: "Noto Sans KR (OFL-1.1), cut to a few characters",
        at: &["demo/fonts"],
        texts: Texts::Files(&["demo/fonts/LICENSE-noto-sans-kr.txt"]),
    },
    Part {
        name: "Noto Sans SC (OFL-1.1), cut to a few characters",
        at: &["demo/fonts"],
        texts: Texts::Files(&["demo/fonts/LICENSE-noto-sans-sc.txt"]),
    },
    Part {
        name: "Noto Sans Math (OFL-1.1), cut to a few characters",
        at: &["demo/fonts"],
        texts: Texts::Files(&["demo/fonts/LICENSE-noto-sans-math.txt"]),
    },
    Part {
        name: "Noto Sans Symbols (OFL-1.1), cut to a few characters",
        at: &["demo/fonts"],
        texts: Texts::Files(&["demo/fonts/LICENSE-noto-sans-symbols.txt"]),
    },
    Part {
        name: "Noto Sans Symbols 2 (OFL-1.1), cut to a few characters",
        at: &["demo/fonts"],
        texts: Texts::Files(&["demo/fonts/LICENSE-noto-sans-symbols-2.txt"]),
    },
    Part {
        name: "Rustwright (MIT), the core of it, changed as vendor/README.md says. https://github.com/Skyvern-AI/rustwright",
        at: &["vendor/rustwright-core"],
        texts: Texts::Files(&["vendor/rustwright-core/LICENSE"]),
    },
    Part {
        name: "Playwright (Apache-2.0), its table of fonts, the key commands of a Mac, the switches it starts Chromium with, and how it works out names and descriptions, the state of a control and the place of a click. Copyright (c) Microsoft Corporation. It has code derived from Puppeteer (Apache-2.0). https://github.com/microsoft/playwright",
        at: &[
            "crates/libraries/browser-page/src/browser.rs",
            "crates/libraries/browser-page/src/fonts.json",
            "crates/libraries/browser-page/src/keys.rs",
            "vendor/rustwright-core/src/lib.rs",
        ],
        texts: Texts::Files(&["crates/app/installer/notices/apache-2.0-LICENSE.txt"]),
    },
    Part {
        name: "Playwright (BSD-3-Clause), the clock it puts into a page, which comes from fake-timers. https://github.com/microsoft/playwright",
        at: &["crates/libraries/browser-page/src/clock.js"],
        texts: Texts::Files(&["crates/libraries/browser-page/src/LICENSE-clock.txt"]),
    },
    Part {
        name: "Aider 0.86.2 (Apache-2.0), parts of its sample chat with one folder name changed. Its license names no holder. https://github.com/Aider-AI/aider",
        at: &["tests/fixtures/aider-published-chat-history.md"],
        texts: Texts::Files(&["crates/app/installer/notices/apache-2.0-LICENSE.txt"]),
    },
    Part {
        name: "Grok Build (Apache-2.0), examples after its docs. Copyright 2023-2026 SpaceXAI. https://github.com/xai-org/grok-build",
        at: &["tests/fixtures/grok-hooks"],
        texts: Texts::Files(&["crates/app/installer/notices/apache-2.0-LICENSE.txt"]),
    },
    Part {
        name: "Online Boutique (Apache-2.0), excerpts in recordings of agents that changed it. Copyright 2018 Google LLC. https://github.com/GoogleCloudPlatform/microservices-demo",
        at: &["tests/captures/fixtures/demo"],
        texts: Texts::Files(&["crates/app/installer/notices/apache-2.0-LICENSE.txt"]),
    },
    Part {
        name: "Spring PetClinic (Apache-2.0), excerpts in recordings of agents that changed it. Copyright 2012-2025 the original author or authors. https://github.com/spring-projects/spring-petclinic",
        at: &["tests/captures/fixtures/demo"],
        texts: Texts::Files(&["crates/app/installer/notices/apache-2.0-LICENSE.txt"]),
    },
    Part {
        name: "Redis, excerpts in recordings of agents that changed it. https://github.com/redis/redis",
        at: &["tests/captures/fixtures/demo"],
        texts: Texts::Said(
            "Copyright (c) 2009-Present, Redis Ltd.\nAll rights reserved.\n\nLicensed under your choice of (a) the Redis Source Available License 2.0\n(RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the\nGNU Affero General Public License v3 (AGPLv3).\n\nThis repo takes it under (c). The text is in the file LICENSE beside this one.",
        ),
    },
    Part {
        name: "Kimi Code 2.4.1 (MIT), two of its sample sessions. https://github.com/MoonshotAI/kimi-code",
        at: &[
            "tests/fixtures/kimi-upstream-sample-main-wire.jsonl",
            "tests/fixtures/kimi-upstream-sample-compaction-wire.jsonl",
        ],
        texts: Texts::Files(&["crates/app/installer/notices/kimi-code-LICENSE.txt"]),
    },
    Part {
        name: "python-docx (MIT), the empty document it starts from. https://github.com/python-openxml/python-docx",
        at: &["tests/fixtures/artifact-samples/Launch plan.docx"],
        texts: Texts::Files(&["crates/app/installer/notices/python-docx-LICENSE.txt"]),
    },
    Part {
        name: "python-pptx (MIT), the empty slides it starts from. https://github.com/scanny/python-pptx",
        at: &["tests/fixtures/artifact-samples/Kickoff slides.pptx"],
        texts: Texts::Files(&["crates/app/installer/notices/python-pptx-LICENSE.txt"]),
    },
    Part {
        name: "cmd-shim of npm (ISC), the scripts it writes. https://github.com/npm/cmd-shim",
        at: &[
            "tests/fixtures/npm-shim-fixtures.ts",
            "tests/unit/windows-cmd-shim-multiline-prompt.test.ts",
            "tests/unit/helpers/shell-argv-probe.ts",
        ],
        texts: Texts::Files(&["crates/app/installer/notices/npm-cmd-shim-LICENSE.txt"]),
    },
    Part {
        name: "@zkochan/cmd-shim of pnpm (BSD-2-Clause), the scripts it writes. https://github.com/pnpm/cmd-shim",
        at: &["tests/fixtures/npm-shim-fixtures.ts"],
        texts: Texts::Files(&["crates/app/installer/notices/pnpm-cmd-shim-LICENSE.txt"]),
    },
];

/// Notices that a ported file carries and no package has.
pub const IN_SOURCE: &[Part] = &[Part {
    name: "fdlibm (e_log.c)",
    at: &["crates/main/retrieval/worker/src/js_math.rs"],
    texts: Texts::Said(
        "Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.\n\nDeveloped at SunSoft, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this software is freely granted, provided that this notice is preserved.",
    ),
}];
