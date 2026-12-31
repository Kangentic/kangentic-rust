/**
 * Signs programs and libraries of Windows, with a timestamp:
 *
 *   node scripts/port-sign-windows.mjs --as=<throwaway|released> <file or folder>...
 *   node scripts/port-sign-windows.mjs make-throwaway <file for its certificate>
 *   node scripts/port-sign-windows.mjs trust <certificate>...
 *
 * `package --signed` calls the first one: once for the folder of files that it packs, and Tauri's bundler once for each file that
 * it makes. In a folder it signs only what nobody signed, so a library of Microsoft keeps its own signature.
 *
 * `released` is the account that signs 0.74.0, called as `build/windowsSign.js` calls it. `throwaway` is a certificate that the
 * second command makes on the computer of a trial. Its key never leaves that computer. Another one that has to believe it is told by
 * the third command. These two change whom the computer trusts, so they run on a computer of GitHub only.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const { ensureTrustedSigningModule, signingCommand, TIMESTAMP_SERVER } = createRequire(import.meta.url)('../build/windowsSign.js');

/** Who the throwaway certificate says it is. Every trial takes the same name, because an update has to be from the same signer. */
export const THROWAWAY = 'Kangentic Port trial';
const ACCOUNT = ['AZURE_SIGNING_ENDPOINT', 'AZURE_CERT_PROFILE', 'AZURE_SIGNING_ACCOUNT'];
const SIGNED_KINDS = /\.(?:exe|dll)$/i;
/** The timestamp comes from a server on the internet. */
const TRIES = 4;

export const quote = (text) => `'${String(text).replaceAll("'", "''")}'`;

export function powershell(command) {
  return execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', `$ErrorActionPreference = 'Stop'; ${command}`], {
    encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'],
  }).trim();
}

/** Every program and library below the given places. */
export function programsIn(places) {
  return places.flatMap((place) => {
    if (!fs.statSync(place).isDirectory()) return [path.resolve(place)];
    const names = fs.readdirSync(place, { recursive: true, withFileTypes: true });
    return names.filter((entry) => entry.isFile() && SIGNED_KINDS.test(entry.name)).map((entry) => path.resolve(entry.parentPath, entry.name)).sort();
  });
}

/** What Windows says about the signature of each file. */
export function signaturesOf(files) {
  if (files.length === 0) return [];
  const answer = powershell(`ConvertTo-Json -Compress -InputObject @(foreach ($file in @(${files.map(quote).join(', ')})) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    $signer = if ($signature.SignerCertificate) { $signature.SignerCertificate.GetNameInfo('SimpleName', $false) } else { $null }
    [ordered]@{ file = $file; status = [string]$signature.Status; kind = [string]$signature.SignatureType; signer = $signer; hasTimestamp = $null -ne $signature.TimeStamperCertificate }
  })`);
  return JSON.parse(answer);
}

/** The newest `signtool.exe` of the Windows SDK. */
export function findSignTool(kits = path.join(process.env['ProgramFiles(x86)'] ?? 'C:\\Program Files (x86)', 'Windows Kits', '10', 'bin')) {
  const versions = fs.existsSync(kits) ? fs.readdirSync(kits).filter((name) => /^10\./.test(name)) : [];
  const numbers = (name) => name.split('.').map(Number);
  versions.sort((one, other) => numbers(other).map((number, at) => number - numbers(one)[at]).find((difference) => difference !== 0) ?? 0);
  const found = versions.map((version) => path.join(kits, version, 'x64', 'signtool.exe')).find((file) => fs.existsSync(file));
  if (!found) throw new Error(`port-sign-windows: no signtool.exe below ${kits}`);
  return found;
}

/** The names the account needs and nobody set. */
export const missingOfAccount = (environment) => ACCOUNT.filter((name) => !environment[name]);

const signers = {
  throwaway: () => {
    const tool = findSignTool();
    return (file) => execFileSync(tool, ['sign', '/fd', 'SHA256', '/n', THROWAWAY, '/tr', TIMESTAMP_SERVER, '/td', 'SHA256', file], { stdio: 'inherit' });
  },
  released: () => {
    const missing = missingOfAccount(process.env);
    if (missing.length > 0) throw new Error(`port-sign-windows: nobody set ${missing.join(', ')}, so nothing can be signed`);
    if (powershell('@(Get-Module -ListAvailable -Name TrustedSigning).Count') === '0') ensureTrustedSigningModule();
    return (file) => powershell(signingCommand(file, process.env));
  },
};

/** NSIS hands over its uninstaller under a name without an ending that says what it is. */
function underItsKind(file, work) {
  if (SIGNED_KINDS.test(file)) return work(file);
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'port-sign-'));
  const copy = path.join(folder, 'program.exe');
  try {
    fs.copyFileSync(file, copy);
    work(copy);
    return fs.copyFileSync(copy, file);
  } finally {
    fs.rmSync(folder, { recursive: true, force: true });
  }
}

function sign(who, places) {
  if (!signers[who] || places.length === 0) throw new Error('port-sign-windows: use --as=<throwaway|released> <file or folder>...');
  const named = places.filter((place) => !fs.statSync(place).isDirectory());
  const inFolders = signaturesOf(programsIn(places.filter((place) => !named.includes(place))));
  const files = [...named, ...inFolders.filter(({ status }) => status === 'NotSigned').map(({ file }) => file)];
  for (const { file, signer } of inFolders.filter(({ status }) => status !== 'NotSigned')) console.log(`port-sign-windows: ${file} keeps the signature of ${signer}`);
  const signOne = signers[who]();
  for (const file of files) {
    for (let time = 1; ; time += 1) {
      try {
        underItsKind(file, signOne);
        break;
      } catch (error) {
        if (time === TRIES) throw error;
        console.log(`port-sign-windows: once more, because ${error.message.split('\n')[0]}`);
      }
    }
    console.log(`port-sign-windows: signed ${file} as ${who}`);
  }
}

function onGitHubOnly() {
  if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('port-sign-windows: this changes whom the computer trusts, so it runs on a computer of GitHub only');
}

function makeThrowaway([certificate]) {
  onGitHubOnly();
  if (!certificate) throw new Error('port-sign-windows: use make-throwaway <file for its certificate>');
  fs.mkdirSync(path.dirname(path.resolve(certificate)), { recursive: true });
  powershell(`$made = New-SelfSignedCertificate -Type CodeSigningCert -Subject ${quote(`CN=${THROWAWAY}`)} -CertStoreLocation Cert:\\CurrentUser\\My -NotAfter (Get-Date).AddDays(8)
    Export-Certificate -Cert $made -FilePath ${quote(path.resolve(certificate))} | Out-Null`);
  trust([certificate]);
}

function trust(certificates) {
  onGitHubOnly();
  if (certificates.length === 0) throw new Error('port-sign-windows: use trust <certificate>...');
  for (const file of certificates) powershell(`Import-Certificate -FilePath ${quote(path.resolve(file))} -CertStoreLocation Cert:\\LocalMachine\\Root | Out-Null`);
  console.log(`port-sign-windows: this computer trusts ${certificates.join(', ')}`);
}

function main() {
  const [first = '', ...rest] = process.argv.slice(2);
  if (first === 'make-throwaway') return makeThrowaway(rest);
  if (first === 'trust') return trust(rest);
  return sign(first.startsWith('--as=') ? first.slice('--as='.length) : '', rest);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
