/** Stand-ins for what other crates own. `record.mts` says for which files. */

/** `ui-hooks` has recordings of the real one. This gives back what it was asked with. */
export const useBranchSettings = (asked: object) => ({ asked, reset: (next: object) => next });
