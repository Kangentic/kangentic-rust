/**
 * Most end to end specs write their settings with a `claude` block, which 0.74.0 turns into its `agent` block when it
 * reads the file (`config-manager.ts`). The port reads files of 0.74.0 and up only, so the rig does that step for it.
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/**
 * The settings as 0.74.0 saves them after it read these, as far as the `claude` block goes.
 * @param {Record<string, unknown>} settings
 * @returns {Record<string, unknown>}
 */
export function asSavedNow(settings) {
  if (!('claude' in settings)) return settings;
  const { claude, ...rest } = settings;
  if ('agent' in rest || claude === null || typeof claude !== 'object') return rest;
  const { cliPath, permissionMode, maxConcurrentSessions } = /** @type {Record<string, unknown>} */ (claude);
  /** @type {Record<string, unknown>} */
  const agent = { cliPaths: typeof cliPath === 'string' ? { claude: cliPath } : {} };
  if (permissionMode != null) agent.permissionMode = permissionMode;
  if (maxConcurrentSessions != null) agent.maxConcurrentSessions = maxConcurrentSessions;
  return { ...rest, agent };
}

/**
 * The specs start the original from its bare entry file, where it reports the version of Electron, and write that down
 * as the one whose news were shown. The port reports its own, and would open on the Updates page, over the board.
 * @param {Record<string, unknown>} settings
 * @param {{ electron: string, app: string }} versions
 * @returns {Record<string, unknown>}
 */
export function withNewsShown(settings, versions) {
  if (settings.lastWhatsNewShownVersion !== versions.electron) return settings;
  return { ...settings, lastWhatsNewShownVersion: versions.app };
}

/** @param {string[]} parts */
function versionIn(...parts) {
  return JSON.parse(fs.readFileSync(path.join(ROOT, ...parts, 'package.json'), 'utf8')).version;
}

/**
 * Rewrites the settings file of a data folder, when it is an older one or names the version of Electron.
 * @param {string} data
 */
export function rewriteOlderSettings(data) {
  const file = path.join(data, 'config.json');
  if (!fs.existsSync(file)) return;
  let settings;
  try {
    settings = JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch {
    // A spec can write one that no program can read, to see what comes of it.
    return;
  }
  if (settings === null || typeof settings !== 'object' || Array.isArray(settings)) return;
  const versions = { electron: versionIn('node_modules', 'electron'), app: versionIn() };
  const saved = withNewsShown(asSavedNow(settings), versions);
  if (saved !== settings) fs.writeFileSync(file, JSON.stringify(saved, null, 2));
}
