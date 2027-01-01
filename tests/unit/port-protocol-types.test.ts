import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { asText, changedLines, PACKAGE, packageTypes } from '../../scripts/port-protocol-types.mjs';

const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-protocol-types-'));
afterAll(() => fs.rmSync(folder, { recursive: true, force: true }));

/** A package with one verb, and these lines in the type of its request. */
function packageWith(name: string, members: string): string {
  const made = path.join(folder, name);
  fs.mkdirSync(path.join(made, 'src'), { recursive: true });
  fs.copyFileSync(path.join(PACKAGE, 'tsconfig.build.json'), path.join(made, 'tsconfig.build.json'));
  fs.writeFileSync(path.join(made, 'src', 'index.ts'), `
export type Color = 'red' | 'blue';
export interface Part { name: string }
export interface PaintRequest { color: Color; ${members} }
export interface CapabilityRequestPayloadMap { paint: PaintRequest }
export type PaintAnswer = { ok: boolean } | { left: number | null };
export interface CapabilityResponsePayloadMap { paint: PaintAnswer }
export const COLORS: readonly Color[] = ['red', 'blue'];
export function parsePaintRequest(value: unknown): PaintRequest { return value as PaintRequest; }
export function parseCount(value: unknown): number { return Number(value); }
`);
  return made;
}

// Each case has the TypeScript compiler read a package, which takes longer than the usual limit while other builds run.
describe('port-protocol-types: what the package of the phone app says', { timeout: 30_000 }, () => {
  it('names each member, each list of texts, each value and what reads a message', async () => {
    const types = await packageTypes(packageWith('whole', 'parts?: Part[]; notes: Record<string, string>; action?: undefined'));
    expect(types).toEqual({
      requests: { paint: { type: 'PaintRequest' } },
      responses: { paint: { either: [{ type: 'PaintAnswer(left)' }, { type: 'PaintAnswer(ok)' }] } },
      readers: { parsePaintRequest: { type: 'PaintRequest' } },
      types: {
        'PaintAnswer(left)': { left: { either: ['null', 'number'] } },
        'PaintAnswer(ok)': { ok: 'flag' },
        PaintRequest: { color: { texts: ['blue', 'red'] }, 'parts?': { list: { type: 'Part' } }, notes: { map: 'text' } },
        Part: { name: 'text' },
      },
      lists: { Color: ['blue', 'red'] },
      values: { COLORS: ['red', 'blue'] },
    });
  });

  it('shows one more member as one changed line, also a member that can be missing', async () => {
    const [before, after] = [await packageTypes(packageWith('before', '')), await packageTypes(packageWith('after', 'size?: number'))].map(asText);
    expect(changedLines(before, before)).toEqual([]);
    expect(changedLines(before, after)).toEqual([
      '- "PaintRequest": {"color":{"texts":["blue","red"]}}',
      '+ "PaintRequest": {"color":{"texts":["blue","red"]},"size?":"number"}',
    ]);
  });

  it('refuses a type that no message can hold', async () => {
    await expect(packageTypes(packageWith('function', 'onDone: () => void'))).rejects.toThrow('PaintRequest.onDone is a function');
  });

  it('refuses two types that would take one name, so that neither drops out of the list', async () => {
    const made = packageWith('same', 'shape: { width: number } | { width: string }');
    await expect(packageTypes(made)).rejects.toThrow('two types would be called PaintRequest.shape');
  });

  it('refuses an export that has no place in the list', async () => {
    const made = packageWith('strange', '');
    fs.appendFileSync(path.join(made, 'src', 'index.ts'), "export enum Later { One = 'one' }\n");
    await expect(packageTypes(made)).rejects.toThrow('does not write down what these are: Later');
  });

  it('tells a member that is always true from one that is true or false', async () => {
    const { types } = await packageTypes(packageWith('flags', 'ok: true; seen: boolean | null'));
    expect(types.PaintRequest).toMatchObject({ ok: 'true', seen: { either: ['flag', 'null'] } });
  });
});
