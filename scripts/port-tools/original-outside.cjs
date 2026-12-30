/**
 * What `scripts/port-tools-compare.mjs` puts between the original and the outside, loaded with `electron -r` before its
 * own code. The test container has no keychain, and nothing may ask the real push service. The port has the same two in
 * its code: `core/src/boards/box_secrets.rs`, and `KANGENTIC_PORT_TEST_PUSHES` in `core/src/remote/phones/outside.rs`.
 */
const { safeStorage } = require('electron');

const MARK = 'box';
const replace = (name, value) => Object.defineProperty(safeStorage, name, { value, configurable: true });
replace('isAsyncEncryptionAvailable', async () => true);
replace('encryptStringAsync', async (text) => Buffer.from(MARK + text, 'utf8'));
replace('decryptStringAsync', async (bytes) => {
  const text = bytes.toString('utf8');
  if (!text.startsWith(MARK)) throw new Error('the test container did not save this');
  return { result: text.slice(MARK.length), shouldReEncrypt: false };
});

const pushes = process.env.KANGENTIC_PORT_TEST_PUSHES;
const realFetch = globalThis.fetch;
globalThis.fetch = (address, ...rest) => {
  if (new URL(typeof address === 'object' && 'url' in address ? address.url : address).hostname !== 'exp.host') return realFetch(address, ...rest);
  if (!pushes) return Promise.reject(new Error('no push leaves the test container'));
  return realFetch(pushes, ...rest);
};
