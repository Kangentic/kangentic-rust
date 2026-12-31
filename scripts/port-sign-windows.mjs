/**
 * Signs programs and libraries of Windows, with a timestamp:
 *
 *   node scripts/port-sign-windows.mjs --as=<throwaway|released> <file or folder>...
 *   node scripts/port-sign-windows.mjs make-throwaway <file for its certificate>
 *   node scripts/port-sign-windows.mjs trust <certificate>...
 *   node scripts/port-sign-windows.mjs sign-in
 *
 * `package --signed` calls the first one: once for the folder of files that it packs, and Tauri's bundler once for each file that
 * it makes. In a folder it signs only what nobody signed, so a library of Microsoft keeps its own signature.
 *
 * `released` is the account that signs 0.74.0, called as `build/windowsSign.js` calls it. `throwaway` is a certificate that the
 * second command makes on the computer of a trial. Its key never leaves that computer. Another one that has to believe it is told by
 * the third command. These two change whom the computer trusts, so they run on a computer of GitHub only.
 *
 * A sign-in at Azure lasts about an hour, and a build longer. So `released` signs in again when little of that is left. The workflow
 * of a release gives it what that takes: GitHub says to Azure which workflow this is, and there is no password. `sign-in` does only
 * that, before the build begins.
 */
import { execFileSync, spawnSync } from 'node:child_process';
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

/** One call signs one file or reads all signatures, which takes seconds. */
const LONGEST_CALL_MS = 600_000;

export function powershell(command, more = {}, longest = LONGEST_CALL_MS) {
  return execFileSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', `$ErrorActionPreference = 'Stop'; ${command}`], {
    encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit'], env: { ...process.env, ...more }, timeout: longest,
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

/**
 * What lies in a file itself. `signer` is who signed it there, and `code` what `signtool verify` ended with: 0 is good, 2 is good
 * without a timestamp. It asks no catalog.
 */
export function signatureInside({ file, signer }, code) {
  if (!signer) return { file, status: 'NotSigned', kind: 'None', signer: null, hasTimestamp: false };
  return { file, status: code === 0 || code === 2 ? 'Valid' : `signtool ended with ${code}`, kind: 'Authenticode', signer, hasTimestamp: code === 0 };
}

/**
 * What Windows says about the signature of each file. When a file is part of the Windows of this computer, Windows answers from the
 * catalog of that, and says nothing of what the file has in itself. Another computer has another catalog. So those are looked into.
 */
export function signaturesOf(files) {
  if (files.length === 0) return [];
  const answer = powershell(`ConvertTo-Json -Compress -InputObject @(foreach ($file in @(${files.map(quote).join(', ')})) {
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    $signer = if ($signature.SignerCertificate) { $signature.SignerCertificate.GetNameInfo('SimpleName', $false) } else { $null }
    $isInCatalog = [string]$signature.SignatureType -eq 'Catalog'
    if ($isInCatalog) {
      $signer = try { [Security.Cryptography.X509Certificates.X509Certificate2]::new([Security.Cryptography.X509Certificates.X509Certificate]::CreateFromSignedFile($file)).GetNameInfo('SimpleName', $false) } catch { $null }
    }
    [ordered]@{ file = $file; status = [string]$signature.Status; kind = [string]$signature.SignatureType; signer = $signer; hasTimestamp = $null -ne $signature.TimeStamperCertificate }
  })`);
  return JSON.parse(answer).map((said) => {
    if (said.kind !== 'Catalog') return said;
    return signatureInside(said, said.signer ? spawnSync(findSignTool(), ['verify', '/pa', '/tw', '/q', said.file], { stdio: 'ignore' }).status : null);
  });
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

const SIGNING_SERVICE = 'https://codesigning.azure.net';
/** What a file may take, with every try. */
const LEAST_LEFT_MS = 10 * 60_000;
const SIGN_IN = ['ACTIONS_ID_TOKEN_REQUEST_URL', 'ACTIONS_ID_TOKEN_REQUEST_TOKEN', 'AZURE_CLIENT_ID', 'AZURE_TENANT_ID'];

/** What Azure's own program says of the token for signing: the second it ends in, or nothing. */
const askExpiry = () => powershell(`$ends = az account get-access-token --resource ${quote(SIGNING_SERVICE)} --query expires_on --output tsv 2>$null; if ($LASTEXITCODE -eq 0) { $ends }`);

async function signInAtAzure({ ACTIONS_ID_TOKEN_REQUEST_URL: place, ACTIONS_ID_TOKEN_REQUEST_TOKEN: pass, AZURE_CLIENT_ID: client, AZURE_TENANT_ID: tenant }) {
  const answer = await fetch(`${place}&audience=${encodeURIComponent('api://AzureADTokenExchange')}`, { headers: { Authorization: `Bearer ${pass}` }, signal: AbortSignal.timeout(30_000) });
  if (!answer.ok) throw new Error(`port-sign-windows: GitHub answered ${answer.status}, and did not say who this workflow is`);
  const { value } = await answer.json();
  // By a variable, so the text of an error cannot have it.
  powershell(`az login --service-principal --username ${quote(client)} --tenant ${quote(tenant)} --federated-token $env:PORT_SIGN_IN --allow-no-subscriptions --output none
    if ($LASTEXITCODE -ne 0) { throw 'Azure refused the sign-in' }`, { PORT_SIGN_IN: value });
}

/** Signs in when the sign-in that is there ends soon. */
export async function staySignedIn({ environment = process.env, expiry = askExpiry, signIn = signInAtAzure, now = Date.now } = {}) {
  const isEnough = () => Number(expiry()) * 1000 - now() > LEAST_LEFT_MS;
  if (isEnough()) return 'still signed in';
  const missing = SIGN_IN.filter((name) => !environment[name]);
  if (missing.length > 0) throw new Error(`port-sign-windows: nobody is signed in at Azure, and nobody set ${missing.join(', ')}`);
  await signIn(environment);
  if (!isEnough()) throw new Error('port-sign-windows: Azure let us in and gives no token for signing. Look at the role of the app that signs');
  return 'signed in';
}

const signers = {
  throwaway: () => {
    const tool = findSignTool();
    return (file) => execFileSync(tool, ['sign', '/fd', 'SHA256', '/n', THROWAWAY, '/tr', TIMESTAMP_SERVER, '/td', 'SHA256', file], { stdio: 'inherit' });
  },
  released: async () => {
    const missing = missingOfAccount(process.env);
    if (missing.length > 0) throw new Error(`port-sign-windows: nobody set ${missing.join(', ')}, so nothing can be signed`);
    console.log(`port-sign-windows: ${await staySignedIn()} at Azure`);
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

async function sign(who, places) {
  if (!signers[who] || places.length === 0) throw new Error('port-sign-windows: use --as=<throwaway|released> <file or folder>...');
  const named = places.filter((place) => !fs.statSync(place).isDirectory());
  const inFolders = signaturesOf(programsIn(places.filter((place) => !named.includes(place))));
  const files = [...named, ...inFolders.filter(({ status }) => status === 'NotSigned').map(({ file }) => file)];
  for (const { file, signer } of inFolders.filter(({ status }) => status !== 'NotSigned')) console.log(`port-sign-windows: ${file} keeps the signature of ${signer}`);
  const signOne = await signers[who]();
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

async function main() {
  const [first = '', ...rest] = process.argv.slice(2);
  if (first === 'sign-in') return console.log(`port-sign-windows: ${await staySignedIn()} at Azure`);
  if (first === 'make-throwaway') return makeThrowaway(rest);
  if (first === 'trust') return trust(rest);
  return sign(first.startsWith('--as=') ? first.slice('--as='.length) : '', rest);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
