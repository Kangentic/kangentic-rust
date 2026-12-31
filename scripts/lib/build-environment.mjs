/**
 * The environment for a build with `dx`, which writes all of it as plain text into a file for each crate, under
 * `target/dx/.captured-args/`. No build needs a key or a token, so none is given to it.
 */

const SECRET = /TOKEN|KEY|SECRET|PASSWORD|CREDENTIAL/i;

/** `environment` without what is a secret by its name. `crates/app/src/tooling/live.rs` goes by the same words. */
export function withoutSecrets(environment = process.env) {
  return Object.fromEntries(Object.entries(environment).filter(([name]) => !SECRET.test(name)));
}
