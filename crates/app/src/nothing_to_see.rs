//! What the page says over an empty board. `screen` is built for the page alone, where no test runs, so this lies beside it.

/// Once a project is open there is something to see, whatever the start said.
pub fn nothing_to_see(
    trouble: Option<String>,
    no_core: Option<String>,
    has_project: bool,
) -> Option<String> {
    trouble.or(no_core).filter(|_| !has_project)
}

#[cfg(test)]
mod tests {
    use super::nothing_to_see;

    #[test]
    fn the_text_over_the_board_goes_once_a_project_is_open() {
        let [start, core] = ["the start", "no core"].map(|why| Some(why.to_owned()));
        assert_eq!(nothing_to_see(start.clone(), core.clone(), false), start);
        assert_eq!(nothing_to_see(None, core.clone(), false), core);
        assert_eq!(nothing_to_see(start, core, true), None);
    }
}
