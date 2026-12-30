/**
 * What the demo's page fetches only when it needs it. Each of these defines a loader and nothing else, so a frame that
 * plays no choreography and picks nothing on a board loads this one file. The terminal that a recording is played into
 * when a pane has another grid is in the program itself (`crates/port-tools/demo-page/src/replay.rs`).
 */
import './choreography-entry';
import './artifacts-entry';
