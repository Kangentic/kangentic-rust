//! A browser keeps only a few contexts of the graphics card and takes the oldest one away when a page asks for more. So a graph
//! that closes gives its context back, and does not wait until the browser throws its canvas away.
use crate::app::launch_seeded;
use crate::expect::{expect, poll};
use crate::locator::Find;
use crate::page::Page;
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "a closed knowledge graph gives its context of the graphics card back",
        a_closed_graph,
    ),
    (
        "a knowledge graph that opens again draws in a context of its own",
        a_graph_that_opens_again,
    ),
    (
        "a new map in an open knowledge graph keeps the context of the one before",
        a_new_map,
    ),
]);

/// How many contexts the page has asked for, and how many of these still live.
fn contexts(page: &Page) -> (usize, usize) {
    page.read(
        "() => [window.__madeContexts.length, window.__madeContexts.filter((context) => !context.isContextLost()).length]",
        (),
    )
}

/// The page before a graph was open, and how many contexts it has made and given back by then. A look whether the computer can
/// draw this way at all makes one.
fn page_with_a_map() -> (Page, usize) {
    let page = launch_seeded(include_str!("seeds/knowledge_graph_context.js"));
    let (made, live) = contexts(&page);
    assert_eq!(live, 0, "nothing else on the page holds one");
    (page, made)
}

/// Opens the graph and waits until it has a context that lives.
#[track_caller]
fn open(page: &Page, made: usize) {
    page.get_by_test_id("knowledge-graph-button").click();
    expect(&page.get_by_test_id("knowledge-graph-canvas"))
        .timeout(10_000)
        .to_be_visible();
    poll(|| contexts(page)).timeout(10_000).to_be((made, 1));
}

#[track_caller]
fn close(page: &Page, made: usize) {
    page.press("Escape");
    expect(&page.get_by_test_id("knowledge-graph-page")).to_have_count(0);
    poll(|| contexts(page)).to_be((made, 0));
}

fn a_closed_graph() {
    let (page, before) = page_with_a_map();
    open(&page, before + 1);
    close(&page, before + 1);
}

/// How often the page asked a canvas for such a context. Each map asks once more, and a canvas gives the one it has.
fn asked(page: &Page) -> usize {
    page.read("() => window.__askedForContexts", ())
}

fn a_new_map() {
    let (page, before) = page_with_a_map();
    open(&page, before + 1);
    let first = asked(&page);
    page.evaluate("() => window.__drawNewMap()");
    poll(|| asked(&page) > first).timeout(10_000).to_be(true);
    assert_eq!(contexts(&page), (before + 1, 1));
    close(&page, before + 1);
}

fn a_graph_that_opens_again() {
    let (page, before) = page_with_a_map();
    open(&page, before + 1);
    close(&page, before + 1);
    open(&page, before + 2);
    close(&page, before + 2);
}
