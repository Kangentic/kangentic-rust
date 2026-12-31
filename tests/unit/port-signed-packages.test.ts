/**
 * What lets a signed package of Windows or macOS go out and what stops it. The gate is held here on answers as the system gives them.
 * The trial on GitHub holds it on real files.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { faultsOf, signatureOfMac } from '../../scripts/port-check-signed.mjs';
import { addOpener, identityIn, insideOut, missingOfAccount as missingOfApple, missingRights, programsOfMac } from '../../scripts/port-sign-mac.mjs';
import { findSignTool, missingOfAccount, programsIn, quote, signatureInside, THROWAWAY } from '../../scripts/port-sign-windows.mjs';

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

  it('looks into a file that is part of this Windows too, because another one has another catalog', () => {
    const inside = (signer: string | null, code: number | null) => signatureInside({ file: 'DirectML.dll', signer }, code);
    expect(inside('Microsoft Corporation', 0)).toEqual(library);
    expect(faultsOf([good, inside('Microsoft Corporation', 2)], 'throwaway')).toEqual(['DirectML.dll has a signature without a timestamp']);
    expect(faultsOf([good, inside('Microsoft Corporation', 1)], 'throwaway')).toEqual(['DirectML.dll has no valid signature: signtool ended with 1']);
    // So a build signs it, and does not take it for signed.
    expect(inside(null, null)).toMatchObject({ status: 'NotSigned', signer: null });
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

/** What `codesign --display --verbose=4` writes. */
const toldOnMac = ({ flags = '0x10000(runtime)', time = 'Timestamp=30 Dec 2026 at 21:40:11', team = 'not set', signer = THROWAWAY } = {}) => [
  'Executable=/Applications/App.app/Contents/MacOS/App', 'Identifier=com.example.app', 'Format=app bundle with Mach-O thin (arm64)',
  `CodeDirectory v=20500 size=1234 flags=${flags} hashes=28+7 location=embedded`, 'Signature size=4500', `Authority=${signer}`,
  ...(signer === THROWAWAY ? [] : ['Authority=Developer ID Certification Authority', 'Authority=Apple Root CA']), time, 'Info.plist entries=20', `TeamIdentifier=${team}`,
].join('\n');
const DEVELOPER = 'Developer ID Application: Example (TEAM123456)';

describe('the gate on a Mac', () => {
  const faultOf = (told: string, who = 'throwaway', team: string | null = null, error?: string) => faultsOf([signatureOfMac('App', told, error)], who, team);

  it('lets a program pass that is signed, has a timestamp and runs hardened', () => {
    expect(faultOf(toldOnMac())).toEqual([]);
    expect(faultOf(toldOnMac({ signer: DEVELOPER, team: 'TEAM123456' }), 'released', 'TEAM123456')).toEqual([]);
    expect(faultsOf([signatureOfMac('App.dmg', toldOnMac({ flags: '0x0(none)' }))], 'throwaway')).toEqual([]);
  });

  it.each([
    ['one that is signed for that Mac alone', toldOnMac({ flags: '0x10002(adhoc,runtime)' }).replace(/^Authority=.*\n/m, '').replace(/^Timestamp=.*\n/m, ''), 'App has a signature without a timestamp'],
    ['the time of the computer itself', toldOnMac({ time: 'Signed Time=30 Dec 2026 at 21:40:11' }), 'App has a signature without a timestamp'],
    ['one without the hardened runtime', toldOnMac({ flags: '0x0(none)' }), 'App runs without the hardened runtime'],
    ['another team', toldOnMac({ team: 'OTHER' }), 'App is signed by the team OTHER, and not by one without a team'],
  ])('stops %s', (_what, told, said) => {
    expect(faultOf(told)).toContain(said);
  });

  it('stops a changed file, and a release that a trial signed or another team', () => {
    expect(faultOf(toldOnMac(), 'throwaway', null, 'a sealed resource is missing or invalid')).toEqual(['App has no valid signature: a sealed resource is missing or invalid']);
    expect(faultOf(toldOnMac(), 'released', 'TEAM123456')).toEqual(['App is signed by the team of nobody, and not by TEAM123456', 'a release has the signature of a trial']);
    expect(faultOf(toldOnMac({ signer: DEVELOPER, team: 'OTHER' }), 'released', 'TEAM123456')).toEqual(['App is signed by the team OTHER, and not by TEAM123456']);
  });
});

describe.skipIf(process.platform === 'win32')('an app of macOS that took the place of 0.74.0', () => {
  it('has a program where the old updater looks for the one that opens it', () => {
    const app = fs.mkdtempSync(path.join(os.tmpdir(), 'port-opener-'));
    fs.mkdirSync(path.join(app, 'Contents', 'Frameworks'), { recursive: true });
    addOpener(app);
    const place = path.join(app, 'Contents', 'Frameworks', 'Squirrel.framework', 'Resources', 'ShipIt');
    expect(fs.readFileSync(place, 'utf8')).toContain('[ "$1" = ___launch___ ] && exec /usr/bin/open "$2"');
    // It starts, and opens nothing for any other word.
    expect(spawnSync(place, ['install', app]).status).toBe(1);
    // A link is signed as one. A folder of that name would have to be a framework.
    expect(insideOut([app])).toEqual([]);
    fs.rmSync(app, { recursive: true, force: true });
  });
});

describe('signing on a Mac', () => {
  const PROGRAM = Buffer.from('cffaedfe0c000001', 'hex');
  const info = (name: string) => `<plist><dict><key>CFBundleExecutable</key>\n  <string>${name}</string></dict></plist>`;
  const app = 'App.app/Contents';
  const helper = `${app}/Frameworks/App Helper.app/Contents`;
  const framework = `${app}/Frameworks/Browser.framework`;
  const files: Record<string, string | Buffer> = {
    [`${app}/Info.plist`]: info('app'), [`${app}/MacOS/app`]: PROGRAM, [`${app}/MacOS/other`]: PROGRAM,
    [`${app}/Resources/spawn-helper`]: PROGRAM, [`${app}/Resources/readme.txt`]: 'no program', [`${app}/Resources/empty`]: '',
    [`${helper}/Info.plist`]: info('App Helper'), [`${helper}/MacOS/App Helper`]: PROGRAM,
    [`${framework}/Browser`]: PROGRAM, [`${framework}/Libraries/gl.dylib`]: PROGRAM,
  };
  const withApp = (check: (folder: string) => void) => withFiles(Object.keys(files), (folder) => {
    for (const [name, content] of Object.entries(files)) fs.writeFileSync(path.join(folder, name), content);
    check(folder);
  });

  it('signs what lies in a bundle before the bundle, and its main program only with it', () => {
    withApp((folder) => {
      const order = insideOut([folder]).map((place) => path.relative(folder, place).replaceAll(path.sep, '/'));
      expect(order).toEqual([
        `${app}/Frameworks/App Helper.app`, `${framework}/Libraries/gl.dylib`, framework, `${app}/MacOS/other`, `${app}/Resources/spawn-helper`, 'App.app',
      ]);
    });
  });

  it('looks at every program afterwards, the main ones too', () => {
    withApp((folder) => expect(programsOfMac([folder])).toHaveLength(6));
  });

  it('takes a framework with versions as one, too', () => {
    withFiles(['B.framework/Versions/A/B', 'B.framework/Versions/A/Libraries/c.dylib'], (folder) => {
      const [main, library] = ['B', 'Libraries/c.dylib'].map((name) => path.join(folder, 'B.framework/Versions/A', name));
      for (const file of [main, library]) fs.writeFileSync(file, PROGRAM);
      expect(insideOut([folder])).toEqual([library, path.join(folder, 'B.framework')]);
    });
  });

  it('takes the one certificate of that name, and none when there are two', () => {
    const line = (at: number, letter: string, name: string) => `  ${at}) ${letter.repeat(40)} "${name}"`;
    // The keychain lists the valid ones a second time.
    const lines = ['Matching identities', line(1, 'A', THROWAWAY), line(2, 'B', DEVELOPER), 'Valid identities only', line(1, 'B', DEVELOPER)].join('\n');
    expect(identityIn(lines, THROWAWAY)).toBe('A'.repeat(40));
    expect(identityIn(lines, /^Developer ID Application: .* \(TEAM123456\)$/)).toBe('B'.repeat(40));
    expect(() => identityIn(lines, 'Nobody')).toThrow('have 0 certificates');
    expect(() => identityIn(`${lines}\n${line(3, 'C', THROWAWAY)}`, THROWAWAY)).toThrow('have 2 certificates');
  });

  it('misses a right that signing took away', () => {
    const wanted = fs.readFileSync(path.resolve(__dirname, '../../crates/app/installer/entitlements.plist'), 'utf8');
    // `codesign` writes all in one line.
    const told = wanted.replace(/<!--[\s\S]*?-->/g, '').replace(/\s*\n\s*/g, '');
    expect(missingRights(wanted, told)).toEqual([]);
    const library = 'com.apple.security.cs.disable-library-validation';
    expect(missingRights(wanted, told.replace(`<key>${library}</key><true/>`, ''))).toEqual([library]);
    expect(missingRights(wanted, told.replace(`<key>${library}</key><true/>`, `<key>${library}</key><false/>`))).toEqual([library]);
    expect(missingRights(wanted, '')).toHaveLength(4);
    expect(() => missingRights('', told)).toThrow('names none');
  });

  it('names what nobody set for the account of Apple', () => {
    expect(missingOfApple({ APPLE_ID: 'a', APPLE_TEAM_ID: 'b' })).toEqual(['APPLE_APP_SPECIFIC_PASSWORD']);
  });
});
