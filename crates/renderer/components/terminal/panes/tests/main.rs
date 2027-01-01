//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::expect_used, reason = "a test fails by panicking")]

mod markup;
mod pill_provenance;
mod plain;
mod resync;
mod shell_names;
