import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { captureAskpassProgram, captureKeyPrompt, promptingArgs } from '../../../../../src/main/remote/ssh-key-prompt';
import {
  askpassProgram, checkKeyFile, createHostKey, deleteHostKeys, detectSshClient, fingerprintOf, forgetHostKey, hostKeyDirectory, importHostKey, installKeyCommand,
  installPublicKeyWithPassword, isEncryptedOpenSshKey, isValidPublicKey, knownHostsToken, parseSshConfigDump, pickKnownHostsEntry, probeHostKey, readRecordedFingerprint,
  removeKeyCommand, replaceHostKey, resolveTarget, trustHostKey, type RunProgram, type RunResult, type SshSetupDeps,
} from '../../../../../src/main/remote/ssh-setup';
import { outcomeOf } from './host-access';

export type Platform = 'linux' | 'win32';
export const platformNow = (): Platform => (path.sep === '/' ? 'linux' : 'win32');
const ROOT = { linux: '/data', win32: 'C:\\data' };
export const place = (platform: Platform, ...names: string[]): string => [ROOT[platform], ...names].join(platform === 'linux' ? '/' : '\\');
/** The random part of a folder's name is another one each time. */
export const unnamed = <Value>(value: Value): Value => JSON.parse(JSON.stringify(value).replace(/kangentic-(probe|askpass|prompt)-[0-9a-f]{12}/g, 'kangentic-$1-RANDOM')) as Value;

// ---- The words of the setup, one function at a time.

const words: Record<string, (...values: never[]) => unknown> = {
  parse: (text: string, home: string) => parseSshConfigDump(text, home, platformNow()),
  token: (hostname: string, port: number) => knownHostsToken({ hostname, port }),
  fingerprint: fingerprintOf, pick: pickKnownHostsEntry, isPublicKey: isValidPublicKey, keyDirectory: hostKeyDirectory, isEncrypted: isEncryptedOpenSshKey,
  askpass: () => askpassProgram(platformNow()), capture: () => captureAskpassProgram(platformNow()), install: installKeyCommand, remove: removeKeyCommand, prompting: promptingArgs,
};
const callWord = (name: string, ...values: unknown[]): unknown => (words[name] as (...given: unknown[]) => unknown)(...values);

const PUBLIC_KEY = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOgIJuDZuvCDEVMrBvKoQm4R5vVmmcYCuZ1F8rK2mSyP kangentic';
export const HOST_ID = '3f2a9c1e-0d4b-4c7a-9a1e-5b6c7d8e9f01';
const blobOf = (text: string): string => Buffer.from(text).toString('base64');
export const KEY = blobOf('a real looking public key blob, long enough to hash');
export const OLD_KEY = blobOf('the key this host presented before it was rebuilt, long enough');
export const SHOWN = fingerprintOf(KEY);
/** An OpenSSH key body: the magic, then the cipher's name with its length before it. */
export const opensshKey = (cipher: string, length = cipher.length): string => {
  const size = Buffer.alloc(4);
  size.writeUInt32BE(length);
  return `-----BEGIN OPENSSH PRIVATE KEY-----\n${Buffer.concat([Buffer.from('openssh-key-v1\0'), size, Buffer.from(cipher), Buffer.alloc(24)]).toString('base64')}\n-----END OPENSSH PRIVATE KEY-----\n`;
};
const RSA_ENCRYPTED = '-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,AB\n\nabc\n-----END RSA PRIVATE KEY-----\n';

const wordInputs = (platform: Platform): unknown[][] => {
  const home = place(platform, 'home');
  const parse = (...lines: string[]): unknown[] => ['parse', lines.join('\n'), home];
  return [
    parse('user dev', 'hostname lab.example.test', 'port 2222', 'userknownhostsfile ~/.ssh/known_hosts ~/.ssh/known_hosts2', ''), parse('hostname h'), parse('port 22'), parse('hostname '), parse(''), parse('hostname\th'), parse(' hostname h'), parse('hostname h', 'hostname other', 'port 0', 'port 5'),
    parse('hostname h', 'port abc', 'user '), parse('hostname h\r', 'port 2200\r', 'userknownhostsfile ~\r'), parse('hostname h', 'userknownhostsfile ~\\.ssh\\known_hosts'), parse('hostname h', 'userknownhostsfile ~other/known'), parse('hostname h', 'userknownhostsfile '), parse('hostname h', 'userknownhostsfile none'),
    parse('hostname h', 'userknownhostsfile /c/Users/dev/.ssh/known_hosts /c/Users/dev/.ssh/known_hosts2'), parse('hostname h', 'userknownhostsfile /cygdrive/d/k'), parse('hostname h', 'userknownhostsfile ~/../up/./known_hosts'), parse('hostname  h  ', 'port   7'),
    ['token', 'lab', 22], ['token', 'lab', 2222], ['token', '::1', 22],
    ...[KEY, OLD_KEY, '', 'AAAA', 'AAA', 'AA==', 'AA==AA', 'A', 'AAAAB', 'a-_b', 'a+/b', 'AA AA\n', 'AA*A', '\u00e9AAAA'].map((key) => ['fingerprint', key]),
    ...['[lab]:2222', 'missing', 'jump', 'other'].map((token) => ['pick', '# comment\njump ssh-ed25519 AAAA\n[lab]:2222 ssh-ed25519 BBBB\nother ssh-rsa CCCC\n', token]), ['pick', '', 'x'], ['pick', '@revoked a b c\n#a b c\nshort ssh-rsa\n', 'a'], ['pick', 'lab,10.0.0.7 ssh-ed25519 AAAA extra words\r\n', 'lab'], ['pick', 'lab k 1\nlab k 2\nzed k 3', 'lab'], ['pick', '  lab \t k   1  ', 'lab'],
    ...[
      PUBLIC_KEY, `  ${PUBLIC_KEY}\n`, 'ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC kangentic', 'ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTY= me@host', 'ecdsa-sha2-nistp384 AAAA', 'ssh-ed25519 AAAA====', 'ssh-ed25519 AAAA===', `ssh-ed25519 AAAA ${'a'.repeat(64)}`, `ssh-ed25519 AAAA ${'a'.repeat(65)}`, 'ssh-ed25519 AAAA \u00e9',
      "ssh-ed25519 AAAA'; rm -rf ~; echo '", 'ssh-ed25519 AAAA kangentic; id', 'ssh-ed25519 AAAA $(id)', 'ssh-ed25519 AAAA `id`', 'ssh-ed25519 AAAA\nssh-ed25519 BBBB', 'ssh-ed25519  AAAA', 'ssh-dss AAAA', 'not a key', '',
    ].flatMap((line) => [['isPublicKey', line], ['install', line], ['remove', line]]),
    ...[HOST_ID, HOST_ID.toUpperCase(), '../../etc', '', '1234567', '12345678', 'a'.repeat(64), 'a'.repeat(65), '--------', `${HOST_ID}\n`].map((id) => ['keyDirectory', place(platform, 'config'), id]),
    ...[
      opensshKey('none'), opensshKey('aes256-ctr'), opensshKey('none', 5), opensshKey('none', 4_000_000_000), opensshKey('').slice(0, 60), 'x', '-----BEGIN OPENSSH PRIVATE KEY----------END OPENSSH PRIVATE KEY-----', opensshKey('none').replaceAll('\n', '\r\n'), `-----BEGIN OPENSSH PRIVATE KEY-----${blobOf('openssh-key-v2\0aaaaaaaa')}-----END OPENSSH PRIVATE KEY-----`,
      `-----BEGIN OPENSSH PRIVATE KEY-----${blobOf('openssh-key-v1\0aaa')}-----END OPENSSH PRIVATE KEY-----`,
    ].map((content) => ['isEncrypted', content]),
    ['askpass'], ['capture'], ['prompting', ['-o', 'BatchMode=yes', '-o', 'ConnectTimeout=15', '-o', 'ForwardAgent=no', 'dev@lab']], ['prompting', ['dev@lab']], ['prompting', ['-i', '/home/dev/.ssh/id', '-o', 'BatchMode=yes', '-o', 'BatchMode=yes', '-o', 'IdentitiesOnly=yes', 'dev@lab']], ['prompting', ['-o', 'BatchMode=yes']],
  ];
};

// ---- The steps, with an `ssh` and an `ssh-keygen` that work on the files a case starts with.

export type ProgramKind = 'version' | 'config' | 'probe' | 'make' | 'find' | 'remove' | 'icacls' | 'install';
interface FakeAnswer { code?: number | null; stdout?: string; stderr?: string; throws?: string }
interface SignInSetting {
  files?: Record<string, string>;
  temporary?: string;
  options?: string[];
  env?: Record<string, string>;
  /** What `ssh -G` prints. */
  dump?: string;
  /** The `known_hosts` a probe writes. `null` writes none. */
  learns?: string | null;
  /** The public key `ssh-keygen` makes. */
  makes?: string;
  answers?: Partial<Record<ProgramKind, FakeAnswer>>;
  /** What a program that asks is asked. */
  prompts?: string | null;
}
const ENV_SHOWN = ['SSH_ASKPASS', 'SSH_ASKPASS_REQUIRE', 'DISPLAY', 'KANGENTIC_SSH_PASSWORD', 'KANGENTIC_ASKPASS_PROMPT_FILE', 'CHROME_CRASHPAD_PIPE_NAME', 'KEPT'];
export const envShown = (env: NodeJS.ProcessEnv | undefined): Record<string, string> => Object.fromEntries(ENV_SHOWN.flatMap((name) => (env?.[name] === undefined ? [] : [[name, env[name]]])));

export function kindOf(program: string, args: string[]): ProgramKind {
  if (program.includes('icacls')) return 'icacls';
  if (program === 'ssh-keygen') return args[0] === '-F' ? 'find' : args[0] === '-R' ? 'remove' : 'make';
  if (args.includes('-V')) return 'version';
  if (args.includes('-G')) return 'config';
  return args.some((argument) => argument.startsWith('UserKnownHostsFile=')) ? 'probe' : 'install';
}

export function answerOf(kind: ProgramKind, args: string[], setting: SignInSetting): RunResult {
  const done = (code: number, stdout = '', stderr = ''): RunResult => ({ code, stdout, stderr });
  switch (kind) {
    case 'version': return done(0, '', 'OpenSSH_9.5p1, OpenSSL 3.2.0\r\nmore\n');
    case 'config': return done(0, setting.dump ?? 'user dev\nhostname lab.example.test\nport 22\nuserknownhostsfile ~/.ssh/known_hosts\n');
    case 'probe': {
      const file = args.find((argument) => argument.startsWith('UserKnownHostsFile='))!.slice('UserKnownHostsFile='.length).replaceAll('"', '');
      const learns = setting.learns === undefined ? `lab.example.test ssh-ed25519 ${KEY}\n` : setting.learns;
      if (learns !== null) fs.writeFileSync(file, learns);
      return done(255, '', 'Permission denied (publickey).');
    }
    case 'make': {
      const file = args[args.indexOf('-f') + 1];
      fs.writeFileSync(file, 'a private key');
      if (setting.makes !== '') fs.writeFileSync(`${file}.pub`, setting.makes ?? `${PUBLIC_KEY}\n`);
      return done(0);
    }
    case 'find': case 'remove': {
      if (!fs.existsSync(args[3])) return done(1, '', `${args[3]} not found`);
      const lines = fs.readFileSync(args[3], 'utf8').split('\n').filter((line) => line !== '');
      const isFound = (line: string): boolean => line.split(' ')[0] === args[1];
      if (kind === 'find') return lines.some(isFound) ? done(0, `# Host ${args[1]} found: line 1\n${lines.filter(isFound).join('\n')}\n`) : done(1);
      fs.writeFileSync(args[3], lines.filter((line) => !isFound(line)).map((line) => `${line}\n`).join(''));
      return done(0);
    }
    default: return done(0);
  }
}

/** Runs the work as user `dev`, with only these variables of the ones a step reads. */
export async function inEnvironment<Value>(variables: Record<string, string>, work: () => Promise<Value>): Promise<Value> {
  const environment = { ...process.env };
  const { userInfo } = os;
  os.userInfo = (() => ({ username: 'dev' })) as never;
  for (const name of ['SystemRoot', 'USERDOMAIN', 'DISPLAY']) delete process.env[name];
  Object.assign(process.env, { CHROME_CRASHPAD_PIPE_NAME: 'pipe', KEPT: 'yes', ...variables });
  try {
    return await work();
  } finally {
    os.userInfo = userInfo;
    for (const name of Object.keys(process.env)) delete process.env[name];
    Object.assign(process.env, environment);
  }
}

async function runStep(step: string, given: string[], setting: SignInSetting): Promise<unknown> {
  const platform = platformNow();
  const calls: unknown[] = [];
  const run: RunProgram = async (program, args, options) => {
    const kind = kindOf(program, args);
    // What is in the program's file when it could be started, and in the key's when its rights are set.
    const file = kind === 'icacls' ? args[0] : options?.env?.SSH_ASKPASS;
    calls.push([program, args, options?.timeout, envShown(options?.env), file ? fs.readFileSync(file, 'utf8') : null]);
    const own = setting.answers?.[kind];
    if (own?.throws !== undefined) throw new Error(own.throws);
    return own ? { code: own.code === undefined ? 0 : own.code, stdout: own.stdout ?? '', stderr: own.stderr ?? '' } : answerOf(kind, args, setting);
  };
  const deps: SshSetupDeps = {
    sshPath: 'ssh', sshKeygenPath: 'ssh-keygen', run, configDirectory: place(platform, 'config'), temporaryDirectory: setting.temporary ?? place(platform, 'tmp'), platform, homeDirectory: place(platform, 'home'),
    ...(setting.options ? { sshOptions: setting.options } : {}),
  };
  const [first = '', second = '', third = ''] = given;
  const steps: Record<string, () => Promise<unknown>> = {
    detect: () => detectSshClient(deps), resolve: () => resolveTarget(first, deps), probe: () => probeHostKey(first, deps), trust: () => trustHostKey(first, second, deps), replace: () => replaceHostKey(first, second, deps),
    forget: () => forgetHostKey(first, deps), recorded: () => readRecordedFingerprint(first, deps), create: () => createHostKey(first, deps), check: () => checkKeyFile(first), import: () => importHostKey(first, second, deps),
    delete: () => deleteHostKeys(first, deps), install: () => installPublicKeyWithPassword(first, second, third, deps),
    prompt: () => captureKeyPrompt(given, {
      sshPath: 'ssh', temporaryDirectory: deps.temporaryDirectory, platform,
      createRunner: (config) => async (command, options) => {
        const env = config.env ?? {};
        calls.push([config.sshPath, config.args, command, options?.timeoutMs, envShown(env), fs.readFileSync(String(env.SSH_ASKPASS), 'utf8')]);
        if (setting.prompts === null) throw new Error('spawn ssh ENOENT');
        if (setting.prompts !== undefined) fs.writeFileSync(String(env.KANGENTIC_ASKPASS_PROMPT_FILE), setting.prompts);
        return { code: 255, stdout: '', stderr: 'Permission denied (publickey).' };
      },
    }),
  };
  return inEnvironment(setting.env ?? {}, async () => unnamed({ ...await outcomeOf(steps[step]()) as object, calls }));
}

const stepInputs = (platform: Platform): Array<[string, string[], SignInSetting]> => {
  const known = place(platform, 'home', '.ssh', 'known_hosts');
  const chosen = place(platform, 'chosen-key');
  const keys = place(platform, 'config', 'ssh', HOST_ID);
  const inKeys = (name: string): string => `${keys}${platform === 'linux' ? '/' : '\\'}${name}`;
  const steps: Array<[string, string[], SignInSetting?]> = [
    ['detect', []], ['detect', [], { answers: { version: { throws: 'spawn ssh ENOENT' } }, options: ['-F', 'x'] }], ['detect', [], { answers: { version: { stdout: 'on the output\n' } } }], ['detect', [], { answers: { version: { code: 1 } } }],
    ['resolve', ['lab'], { options: ['-F', 'my config'] }], ['resolve', ['-oProxyCommand=calc']], ['resolve', ['lab'], { answers: { config: { code: 255, stderr: ' bad address \n' } } }], ['resolve', ['lab'], { answers: { config: { code: null, stdout: 'hostname h' } } }], ['resolve', ['lab'], { dump: 'port 1' }], ['resolve', ['lab'], { answers: { config: { throws: 'spawn ssh ENOENT' } } }],
    ['probe', ['dev@lab.example.test'], { options: ['-F', 'x'], files: { [known]: 'as it was' } }], ['probe', ['lab'], { temporary: place(platform, 'my tmp') }], ['probe', ['lab'], { learns: `build-box-alias ssh-ed25519 ${KEY}\n` }], ['probe', ['lab'], { learns: `lab.example.test,10.0.0.7 ssh-ed25519 ${KEY}\n` }],
    ['probe', ['lab'], { learns: null }], ['probe', ['lab'], { learns: '', dump: 'hostname h\nport 2200' }], ['probe', ['lab'], { learns: `[h]:2200 ssh-rsa ${KEY}\nother ssh-rsa AAAA\n`, dump: 'hostname h\nport 2200' }], ['probe', ['lab'], { answers: { probe: { throws: 'spawn ssh ENOENT' } } }], ['probe', ['-oProxyCommand=calc']],
    ['trust', ['lab', SHOWN]], ...['other ssh-ed25519 ZZZZ', 'other ssh-ed25519 ZZZZ\n', '', `x\r\n  lab.example.test ssh-ed25519 ${KEY}  \r\n`].map((text): [string, string[], SignInSetting] => ['trust', ['lab', SHOWN], { files: { [known]: text } }]), ['trust', ['lab', 'SHA256:other'], { files: { [known]: 'x' } }], ['trust', ['lab', SHOWN], { files: { [place(platform, 'home', '.ssh')]: 'a file' } }],
    ['trust', ['lab', SHOWN], { dump: 'hostname lab.example.test\nuserknownhostsfile known' }],
    ['replace', ['lab', SHOWN], { files: { [known]: `other ssh-ed25519 ZZZZ\nlab.example.test ssh-ed25519 ${OLD_KEY}\n` } }], ['replace', ['lab', SHOWN], { files: { [known]: `lab-alias ssh-ed25519 ${OLD_KEY}\nlab.example.test ssh-ed25519 ZZZZ\n` }, learns: `lab-alias ssh-ed25519 ${KEY}\n` }], ['replace', ['lab', 'SHA256:other'], { files: { [known]: `lab.example.test ssh-ed25519 ${OLD_KEY}\n` } }],
    ['replace', ['lab', SHOWN]], ['replace', ['lab', SHOWN], { files: { [known]: 'x' }, answers: { remove: { code: 1, stderr: ' cannot write \n' } } }], ['replace', ['lab', SHOWN], { answers: { remove: { code: null } } }],
    ['forget', ['lab'], { files: { [known]: `lab.example.test ssh-ed25519 ${OLD_KEY}\n` } }], ['forget', ['lab'], { dump: 'hostname h\nport 2200', answers: { remove: { code: 1, stdout: 'Host NOT FOUND in file' } } }], ['forget', ['lab'], { answers: { remove: { code: 1 } } }],
    ['recorded', ['lab'], { files: { [known]: `lab.example.test ssh-ed25519 ${OLD_KEY}\n` } }], ['recorded', ['lab']], ['recorded', ['lab'], { answers: { find: { stdout: `# Host lab found: line 4\n|1|c2FsdA==|aGFzaA== ssh-ed25519 ${OLD_KEY}\n` } } }], ['recorded', ['lab'], { answers: { find: { stdout: '# Host lab found: line 1\n' } } }],
    ['recorded', ['lab'], { answers: { find: { throws: 'spawn ssh-keygen ENOENT' } } }], ['recorded', ['-x']],
    ['create', [HOST_ID], { files: { [inKeys('id_ed25519')]: 'old', [inKeys('id_ed25519.pub')]: 'old', [inKeys('id_imported')]: 'kept' }, options: ['-F', 'x'] }], ['create', [HOST_ID]], ['create', ['../../etc']], ['create', [HOST_ID], { makes: 'nonsense' }], ['create', [HOST_ID], { makes: '' }], ['create', [HOST_ID], { answers: { make: { code: 1, stderr: 'no room\n' } } }], ['create', [HOST_ID], { answers: { make: { code: 1, stdout: 'x' } } }],
    ...[opensshKey('none'), opensshKey('aes256-ctr'), RSA_ENCRYPTED, 'hello', opensshKey('none').replaceAll('\n', '\r\n').trimEnd(), `1\n2\n3\n4\nENCRYPTED\n-----BEGIN PRIVATE KEY-----\r\nx`].flatMap((text): Array<[string, string[], SignInSetting]> => [['check', [chosen], { files: { [chosen]: text } }], ['import', [HOST_ID, chosen], { files: { [chosen]: text, [inKeys('id_imported')]: 'old' } }]]),
    ['check', [chosen]], ['import', [HOST_ID, chosen]], ['check', [place(platform, 'chosen-key')], { files: { [place(platform, 'chosen-key', 'x')]: 'a' } }], ['import', ['x', chosen]],
    ...[{ SystemRoot: 'C:\\Windows', USERDOMAIN: 'LAB' }, { SystemRoot: '', USERDOMAIN: '' }].map((env): [string, string[], SignInSetting] => ['import', [HOST_ID, chosen], { env, files: { [chosen]: opensshKey('none') } }]),
    ...[{ code: 5, stdout: ' Access is denied. ', stderr: 'x' }, { code: 5, stderr: ' why ' }, { code: 5 }].map((icacls): [string, string[], SignInSetting] => ['import', [HOST_ID, chosen], { files: { [chosen]: opensshKey('none') }, answers: { icacls } }]),
    ['delete', [HOST_ID], { files: { [inKeys('id_ed25519')]: 'a', [`${keys}.previous${platform === 'linux' ? '/' : '\\'}id`]: 'b', [place(platform, 'config', 'ssh', 'other', 'id')]: 'kept' } }], ['delete', [HOST_ID]], ['delete', ['..']],
    ['install', ['dev@lab', PUBLIC_KEY, 'p@ss w0rd; $(id) "quoted"'], { options: ['-F', 'x'] }], ['install', ['dev@lab', PUBLIC_KEY, 'pw'], { env: { DISPLAY: ':1' } }], ['install', ['dev@lab', PUBLIC_KEY, 'pw'], { env: { DISPLAY: '' } }], ['install', ['-oProxyCommand=x', PUBLIC_KEY, 'pw']], ['install', ['dev@lab', 'no key', 'pw']],
    ...[{ code: 255, stderr: ' Permission denied (password).\n' }, { code: 255 }, { code: null }, { throws: 'spawn ssh ENOENT' }].map((install): [string, string[], SignInSetting] => ['install', ['dev@lab', PUBLIC_KEY, 'pw'], { answers: { install } }]),
    ...["Enter passphrase for key '/home/dev/.ssh/id_ed25519': \n", 'a \r\n\r\n b\na\n', '\n \n', '', null, undefined].map((prompts): [string, string[], SignInSetting] => ['prompt', ['-o', 'BatchMode=yes', '-i', 'key', 'dev@lab'], prompts === undefined ? {} : { prompts }]), ['prompt', ['dev@lab'], { prompts: 'x', env: { DISPLAY: ':2' } }],
  ];
  return steps.map(([step, given, setting]) => [step, given, setting ?? {}]);
};

export const onEach = <Entry>(name: string, entry: (platform: Platform) => Entry): Record<string, Entry> => Object.fromEntries((['linux', 'win32'] as const).map((platform) => [`${name}-${platform}`, entry(platform)]));
export const signIn = {
  ...onEach('ssh-setup-words', (platform) => ({ call: callWord, inputs: wordInputs(platform), platform })),
  ...onEach('ssh-setup-steps', (platform) => ({ call: runStep, inputs: stepInputs(platform), files: (_step: string, _given: string[], setting: SignInSetting) => setting.files ?? {}, now: '2026-01-01T00:00:00.000Z', platform })),
};