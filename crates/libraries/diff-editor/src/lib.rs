//! The read-only diff editor of the Changes panel. It stands in for `monaco-editor` 0.58, which the original's
//! `DiffViewer.tsx` draws with.
//!
//! Parts of it are a port of monaco-editor: Copyright (c) Microsoft Corporation, under the MIT license in
//! `LICENSE-monaco.txt`. Each module names the files it comes from.

pub mod compare;
pub mod page;
pub mod ranges;
pub mod tokens;
pub mod view;
