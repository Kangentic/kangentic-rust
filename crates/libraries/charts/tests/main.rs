//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::expect_used, reason = "a test fails by panicking")]

#[path = "../examples/pages/cases.rs"]
mod cases;
#[path = "../examples/pages/charts.rs"]
mod charts;

mod any;
mod drawn;
mod layouts;
mod markup;
mod pointed;
mod recorded;
