/**
 * What lets a signed package of Windows go out and what stops it. The gate is held here on answers as Windows gives them. The trial on
 * GitHub holds it on real files.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { faultsOf } from '../../scripts/port-check-signed.mjs';
import { findSignTool, missingOfAccount, programsIn, quote, THROWAWAY } from '../../scripts/port-sign-windows.mjs';

const good = { file: 'app.exe', status: 'Valid', kind: 'Authenticode', signer: THROWAWAY, hasTimestamp: true };
const library = { ...good, file: 'DirectML.dll', signer: 'Microsoft Corporation' };
const released = { ...good, signer: 'The publisher' };

function withFiles<T>(names: string[], check: (folder: string) => T): T {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-signed-'));
  try {
    for (const name of names) {
      fs.mkdirSync(path.dirname(path.join(folder, name)), { recursive: true });
      fs.writeFileSync(path.join(folder, name), '');
    }
    return check(folder);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

describe('the gate of a signed package', () => {
  it('lets ours pass beside a library that Microsoft signed', () => {
    expect(faultsOf([good, library], 'throwaway')).toEqual([]);
    expect(faultsOf([released, library], 'released')).toEqual([]);
  });

  it.each([
    ['a file without a signature', { status: 'NotSigned', kind: 'None', signer: null, hasTimestamp: false }, 'has no valid signature: NotSigned'],
    ['a file that was changed afterwards', { status: 'HashMismatch' }, 'has no valid signature: HashMismatch'],
    ['a file without a timestamp', { hasTimestamp: false }, 'has a signature without a timestamp'],
    ['a file that only this computer knows', { kind: 'Catalog' }, 'has its signature not in itself: Catalog'],
  ])('stops %s', (_what, wrong, said) => {
    expect(faultsOf([good, { ...good, file: 'wrong.dll', ...wrong }], 'throwaway')).toEqual([`wrong.dll ${said}`]);
  });

  it('stops a package with nothing in it, or with nothing of ours', () => {
    expect(faultsOf([], 'released')).toEqual(['there is no program in it']);
    expect(faultsOf([library], 'released')).toEqual(['we signed none of it']);
  });

  it('stops two signers, and one in the place of the other', () => {
    expect(faultsOf([released, { ...released, signer: 'Somebody' }], 'released')).toEqual(['more than one name of ours signed it: The publisher; Somebody']);
    expect(faultsOf([good], 'released')).toEqual(['a release has the signature of a trial']);
    expect(faultsOf([released], 'throwaway')).toEqual(['a trial is signed by The publisher']);
  });
});

describe('signing', () => {
  it('names what nobody set for the account', () => {
    const all = { AZURE_SIGNING_ENDPOINT: 'a', AZURE_CERT_PROFILE: 'b', AZURE_SIGNING_ACCOUNT: 'c' };
    expect(missingOfAccount(all)).toEqual([]);
    expect(missingOfAccount({ ...all, AZURE_CERT_PROFILE: '' })).toEqual(['AZURE_CERT_PROFILE']);
    expect(missingOfAccount({})).toEqual(Object.keys(all));
  });

  it('looks at every program and library below a folder, and at a file as it is named', () => {
    withFiles(['b.EXE', 'chromium/libcef.dll', 'readme.txt', 'uninstaller'], (folder) => {
      expect(programsIn([folder])).toEqual([path.join(folder, 'b.EXE'), path.join(folder, 'chromium', 'libcef.dll')]);
      expect(programsIn([path.join(folder, 'uninstaller')])).toEqual([path.join(folder, 'uninstaller')]);
    });
  });

  it('takes the newest signtool by its number, and says when there is none', () => {
    const tool = (version: string) => `${version}/x64/signtool.exe`;
    withFiles([tool('10.0.9.0'), tool('10.0.26100.0'), tool('10.0.22621.0'), '10.0.30000.0/arm64/signtool.exe', 'x64/signtool.exe'], (kits) => {
      expect(findSignTool(kits)).toBe(path.join(kits, '10.0.26100.0', 'x64', 'signtool.exe'));
    });
    withFiles([], (kits) => expect(() => findSignTool(kits)).toThrow('no signtool.exe'));
  });

  it('hands a name with a quote to PowerShell as one word', () => {
    expect(quote("C:\\it's here\\a.exe")).toBe("'C:\\it''s here\\a.exe'");
  });
});
