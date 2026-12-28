//! What is around the board beside recordings of the original: `fixtures/record/layout-markup.ts`.

mod draw;
mod effects;
mod markup;
#[path = "../../../common/tests/pieces/mod.rs"]
pub(crate) mod pieces;
#[path = "../../../../hooks/tests/recorded/play.rs"]
#[expect(dead_code, reason = "the layout needs only some of what the hooks do")]
pub(crate) mod play;
#[path = "../shared/mod.rs"]
mod shared;
