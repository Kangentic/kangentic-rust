// The job of rust-ci.yml that compiles for macOS, and when a pull request needs it. It is not in steps.mjs, because the names of the caches
// are made from that file.

/** A condition of Cargo that is true on a Mac, or asks for one. It stands in a crate or in its Cargo.toml. */
const HAS_MACOS_CODE = /target_os = "macos"|target_vendor = "apple"|\bcfg!?\(.*(?:\bunix\b|\bnot\((?:windows|target_os)\b)/;
/** What the job is made of. A change of it is tried where it runs. */
const MAKES_THE_JOB = /^(?:\.github\/(?:workflows\/rust-ci\.yml$|actions\/rust-setup\/)|scripts\/port-ci\/macos\.mjs$)/;

/** A new library can have code for macOS too, so the list of all of them counts. */
export const needsMacos = (files, read) => files.some((file) => file === 'Cargo.lock' || MAKES_THE_JOB.test(file) || (/\.(?:rs|toml)$/.test(file) && HAS_MACOS_CODE.test(read(file))));

/** Compiles without linking a program. `names` are the crates a change can break, and none means all. */
export const macosSteps = (names) => [{ label: 'check for macOS', command: 'cargo', args: ['check', ...(names.length === 0 ? ['--workspace'] : names.flatMap((name) => ['-p', name])), '--all-targets', '--keep-going'] }];
