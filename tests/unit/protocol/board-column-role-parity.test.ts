/**
 * @kangentic/protocol cannot import the desktop's types (it is a
 * dependency-light leaf shared with the phone), so `BOARD_COLUMN_ROLES` is a
 * deliberate hand-mirror of `SwimlaneRole` in crates/shared/types rather than an
 * import, the same shape as `MOBILE_CAPABILITY_VERBS` mirroring
 * `CAPABILITY_VERBS` (see verbs-parity.test.ts). This is the mechanical
 * guard against that mirror drifting: a role added to one list without the
 * other fails here instead of surfacing as a silent gap between what the
 * wire's `isTodoRole` / `isDoneRole` recognize and what the desktop actually
 * emits.
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, it, expect } from 'vitest';
import { BOARD_COLUMN_ROLES } from '@kangentic/protocol';

const COLUMNS = 'crates/shared/types/src/swimlanes.rs';

/** The texts of the Rust enum, `Todo = "todo"` being one of its lines. */
function desktopRoles(): string[] {
  const source = fs.readFileSync(path.resolve(__dirname, '../../..', COLUMNS), 'utf8');
  const body = /pub enum SwimlaneRole \{([^}]*)\}/.exec(source)?.[1];
  if (body === undefined) throw new Error(`There is no enum SwimlaneRole in ${COLUMNS}`);
  return [...body.matchAll(/^\s*\w+ = "([^"]+)",/gm)].map(([, text]) => text);
}

describe('board column role parity', () => {
  it('BOARD_COLUMN_ROLES matches the roles of the desktop exactly', () => {
    expect(desktopRoles().length).toBeGreaterThan(0);
    expect([...BOARD_COLUMN_ROLES].sort()).toEqual(desktopRoles().sort());
  });
});
