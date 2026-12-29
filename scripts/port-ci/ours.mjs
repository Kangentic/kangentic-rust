// Says whether a build of our crates through only-libraries.rs went well. Every program and test is refused there, so Cargo always ends
// with an error, and what counts is which.

/** What Cargo ends with when something did not compile. */
const NOT_COMPILED = 101;

/**
 * Our libraries that did not compile. Without the name of a program that Cargo gave up on, the build stopped before it began and nothing
 * was kept, so that is an error too.
 */
export function brokenCrates({ status, text }) {
  const refused = /^error: could not compile `[^`\s]+` \((?!lib\)|build script\))/m;
  if (!refused.test(text) || status !== NOT_COMPILED) return ['the build itself'];
  return [...new Set([...text.matchAll(/^error: (?:could not compile `([^`\s]+)` \((?:lib|build script)\)|failed to run custom build command for `([^`\s]+))/gm)].map(([, crate, script]) => crate ?? script))];
}
