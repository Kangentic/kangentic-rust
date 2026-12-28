import crypto from 'node:crypto';
import { promises as files } from 'node:fs';
import path from 'node:path';
import { mock } from 'node:test';
import { takeAwayDisk } from './empty-disk';
import { agentRegistry } from '../../../../../src/main/agent/agent-registry';
import { mobileBridgeReporter } from '../../../../../src/main/mobile-bridge/mobile-bridge-report';
import { pasteUploadsIntoSession, uploadPacketsForSession } from '../../../../../src/main/mobile-bridge/uploads/paste-uploads';
import { resolveFinishedUploads } from '../../../../../src/main/mobile-bridge/uploads/resolve-uploads';
import {
  UploadStore,
  displayNameOf,
  parseUploadFolderName,
  storedUploadName,
  uploadFolderName,
  type AgentPathOutcome,
  type StagedUpload,
} from '../../../../../src/main/mobile-bridge/uploads/upload-store';

takeAwayDisk();

type Step = [string, ...unknown[]];

const START = Date.parse('2026-01-01T23:30:00.000Z');
const HOUR = 60 * 60_000;
const MEBIBYTE = 1024 * 1024;
const PROJECT = '/projects/app';

const settle = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

/** The recorder's files in memory have no `open`, which the store writes a piece with. */
function addOpen(): void {
  Object.assign(files, {
    open: async (file: string) => ({
      write: async (bytes: Uint8Array, _start: number, _length: number, offset: number) => {
        const held = (await files.readFile(file)) as Buffer;
        const written = Buffer.alloc(Math.max(held.length, offset + bytes.length));
        held.copy(written);
        written.set(bytes, offset);
        await files.writeFile(file, written);
      },
      close: async () => undefined,
    }),
  });
}

/** Ids that count up, since the clock here is mocked with its timers and not by the recorder. */
function countIds(): () => void {
  const { randomBytes } = crypto;
  let next = 0;
  Object.assign(crypto, {
    randomBytes: (length: number) => {
      const bytes = Buffer.alloc(length);
      next += 1;
      bytes[length - 1] = next;
      return bytes;
    },
  });
  return () => { Object.assign(crypto, { randomBytes }); };
}

/** What the store says of an upload, its paths from the project's folder on. The last piece is the store's own. */
function shown(upload: StagedUpload | null): unknown {
  if (!upload) return null;
  const { folderPath, localPath, projectPath, lastPiece: _lastPiece, ...rest } = upload;
  const fromProject = (file: string): string => file.replaceAll('\\', '/').slice(projectPath.length + 1);
  return { ...rest, folderPath: fromProject(folderPath), localPath: fromProject(localPath) };
}

/** Drives one store. An upload is named by the order it began in, from 0. */
async function runStore(steps: Step[]): Promise<unknown> {
  mock.timers.enable({ apis: ['Date', 'setTimeout'], now: START });
  const restoreIds = countIds();
  addOpen();
  const reports: unknown[] = [];
  mobileBridgeReporter.report = (error, options) => {
    reports.push({ code: (error as NodeJS.ErrnoException).code ?? null, tags: options?.tags ?? {} });
    return true;
  };
  const store = new UploadStore();
  const uploads: StagedUpload[] = [];
  const some = (indexes: unknown): StagedUpload[] => (indexes as number[]).map((index) => uploads[index]);
  const answers: unknown[] = [];
  try {
    for (const [name, first, second, third] of steps) {
      const upload = uploads[first as number];
      switch (name) {
        case 'begin': {
          const outcome = await store.begin({ deviceId: first as string, projectId: 'project-1', projectPath: PROJECT, filename: second as string, sizeBytes: third as number });
          if (outcome.kind === 'begun') uploads.push(outcome.upload);
          answers.push(outcome.kind === 'begun' ? shown(outcome.upload) : 'limit');
          break;
        }
        case 'begin-together': {
          const input = { deviceId: 'phone-1', projectId: 'project-1', projectPath: PROJECT, filename: 'a.bin', sizeBytes: second as number };
          const outcomes = await Promise.all(Array.from({ length: first as number }, () => store.begin(input)));
          answers.push(outcomes.map((outcome) => outcome.kind));
          break;
        }
        case 'piece':
          answers.push(await store.appendPiece(upload, second as number, Buffer.from(third as string)));
          break;
        case 'pieces-together':
          answers.push(await Promise.all((second as [number, string][]).map(([offset, text]) => store.appendPiece(upload, offset, Buffer.from(text)))));
          break;
        case 'piece-and-discard': {
          const piece = store.appendPiece(upload, 0, Buffer.from('ab'));
          const discarded = store.discard(upload.uploadId, 'phone-1');
          answers.push([await piece, await discarded]);
          break;
        }
        case 'finish': answers.push(store.finish(upload)); break;
        case 'show': answers.push(shown(upload)); break;
        case 'resolve': answers.push(store.resolve(upload.uploadId, second as string, (third as string | null) ?? undefined) !== null); break;
        case 'resolve-finished': {
          const ids = (first as (number | string)[]).map((id) => (typeof id === 'number' ? uploads[id].uploadId : id));
          const outcome = resolveFinishedUploads(store, ids, second as string, third as string);
          answers.push(outcome.kind === 'refused' ? outcome : outcome.uploads.map((entry) => uploads.indexOf(entry)));
          break;
        }
        case 'agent-path': {
          const outcome = await store.agentPathFor(upload);
          answers.push(outcome.kind === 'path' ? { kind: 'path', agentPath: outcome.agentPath.replaceAll('\\', '/') } : outcome);
          break;
        }
        case 'paste': answers.push(await store.markPasted(upload) ?? null); break;
        case 'discard': answers.push(await store.discard(upload.uploadId, second as string)); break;
        case 'consume': answers.push(await store.consume(upload) ?? null); break;
        case 'holds': answers.push(store.holdsFolder(path.basename(upload.folderPath))); break;
        case 'begin-storing': answers.push(store.beginStoring(some(first))); break;
        case 'end-storing': answers.push(store.endStoring(some(first)) ?? null); break;
        case 'clear': answers.push(store.clear() ?? null); break;
        case 'lose-folder':
          await files.rm(upload.folderPath, { recursive: true, force: true });
          answers.push(null);
          break;
        case 'wait':
          for (let left = first as number; left > 0; left -= HOUR) {
            mock.timers.tick(Math.min(left, HOUR));
            await settle();
          }
          answers.push(null);
          break;
        default: throw new Error(`no step ${name}`);
      }
      await settle();
    }
    return { answers, reports };
  } finally {
    restoreIds();
    mock.timers.reset();
  }
}

const begin = (sizeBytes: number, device = 'phone-1', filename = 'a.bin'): Step => ['begin', device, filename, sizeBytes];
const times = (count: number, step: Step): Step[] => Array.from({ length: count }, () => step);

interface PastedUpload { localPath: string; mediaType: string }
interface PasteFacts {
  /** `null` for a session the terminals do not know. */
  shell: string | null;
  cliTarget?: unknown;
  /** What the session's agent does with images. Missing for a session with no agent, `null` for one the app does not know. */
  images?: Record<string, unknown> | null;
  bracketed?: boolean | null;
  permissionPrompt?: boolean;
  /** What changes while the first file's path is awaited. */
  meanwhile?: 'prompt-opens' | 'paste-mode-off';
  /** Where the store says the files are, when that is not here. */
  agentPath?: AgentPathOutcome;
}

/** The sessions and the store a paste asks, and what it left behind. */
function pasteWorld(facts: PasteFacts) {
  const { images } = facts;
  let bracketed = facts.bracketed ?? null;
  let permissionPrompt = facts.permissionPrompt ?? false;
  const log: unknown[] = [];
  agentRegistry.get = ((name: string) => (name === 'known' ? images : undefined)) as typeof agentRegistry.get;
  const sessionManager = {
    getSessionPathContext: () => (facts.shell === null ? undefined : { shell: facts.shell, commandCwd: '/', cliTarget: facts.cliTarget ?? null, projectId: 'project-1' }),
    getSessionAgentName: () => (images === undefined ? undefined : images === null ? 'unknown' : 'known'),
    bracketedPasteMode: () => bracketed,
    permissionPromptOpen: () => permissionPrompt,
  };
  const store = {
    agentPathFor: async (upload: StagedUpload): Promise<AgentPathOutcome> => {
      if (facts.meanwhile === 'prompt-opens') permissionPrompt = true;
      if (facts.meanwhile === 'paste-mode-off') bracketed = false;
      return facts.agentPath ?? { kind: 'path', agentPath: upload.localPath };
    },
    markPasted: async (upload: StagedUpload) => { log.push(['marked', upload.localPath]); },
  };
  return { sessionManager, store, log };
}

const uploadPackets = (platform: string) => (facts: PasteFacts, uploads: PastedUpload[]): unknown => {
  const { sessionManager, store } = pasteWorld(facts);
  return uploadPacketsForSession(sessionManager as never, store as never, 'session-1', uploads as never, platform);
};

const WINDOWS_PDF = { localPath: 'C:\\Users\\dev\\proj\\.kangentic\\uploads\\a-b\\my file.pdf', mediaType: 'application/pdf' };
const WINDOWS_TEXT = { localPath: 'C:\\Users\\dev\\proj\\.kangentic\\uploads\\a-b\\plain.txt', mediaType: 'text/plain' };
const WINDOWS_PNG = { localPath: 'C:\\Users\\dev\\proj\\.kangentic\\uploads\\a-b\\my shot.png', mediaType: 'image/png' };
const POSIX_PNG = { localPath: '/home/dev/proj/.kangentic/uploads/a-b/shot.png', mediaType: 'image/png' };
const POSIX_BMP = { localPath: '/home/dev/proj/.kangentic/uploads/a-b/shot.bmp', mediaType: 'image/bmp' };
const POSIX_TEXT = { localPath: "/home/dev/proj/.kangentic/uploads/a-b/it's café.txt", mediaType: 'text/plain' };
const IMAGES = { pastedImageNativeExtensions: ['png', 'jpg'], pastedImageReferenceTemplate: 'Read this image: {path}' };
const WSL = { kind: 'wsl', distro: 'Ubuntu', homeLinux: '/home/dev', homeUnc: '\\\\wsl.localhost\\Ubuntu\\home\\dev', uncRoot: '\\\\wsl.localhost\\Ubuntu' };
const ssh = (shellName: string): unknown => ({ kind: 'ssh', hostId: 'host-1', home: '/home/dev', shellName, localHome: '', roots: [{ local: 'C:\\Users\\dev\\proj', host: '/home/dev/proj' }] });
const onHost = (agentPath: string): AgentPathOutcome => ({ kind: 'path', agentPath });

const ID = 'AAAAAAAAAAAAAAAAAAAA-_';

export default {
  'stored-upload-name': {
    call: storedUploadName,
    inputs: [
      'photo.jpg', '', '.', '..', '...', '..a', '.pasted', '.bashrc', 'C:\\dir\\my file.png', '/etc/passwd', 'folder/', 'café ☕.txt', '👍.png',
      'con', 'CON.txt', 'nul.tar.gz', 'Com1', 'com10', 'lpt9.x', 'lptx', 'com', 'aux.', 'prn .txt',
      `${'x'.repeat(60)}.txt`, `${'x'.repeat(61)}.txt`, `${'x'.repeat(80)}.jpeg`, `${'x'.repeat(80)}`, `x.${'y'.repeat(15)}${'z'.repeat(60)}`,
      `${'x'.repeat(80)}.${'e'.repeat(15)}`, `${'x'.repeat(80)}.${'e'.repeat(16)}`, `.${'h'.repeat(80)}`, `con.${'x'.repeat(80)}`, `${'x'.repeat(80)}.`, 'a\nb.txt',
    ].map((name) => [name]),
  },
  'upload-display-name': {
    call: displayNameOf,
    inputs: [
      'photo.jpg', '', ' \n ', 'C:\\dir\\a\u0007b\n.jpg', 'dir/', 'café ☕.txt', '\ufeff a \u0085', 'x'.repeat(300), `${'x'.repeat(254)}👍`, '\u007f\u0000',
      `  ${'y'.repeat(256)}`,
    ].map((name) => [name]),
  },
  'upload-folder-name': { call: uploadFolderName, inputs: [[START, ID], [0, ID], [35, 'x'], [36, 'x'], [1_577_836_800_000, ID]] },
  'parse-upload-folder-name': {
    call: parseUploadFolderName,
    inputs: [
      uploadFolderName(START, ID), uploadFolderName(1_577_836_800_000, ID), uploadFolderName(1_577_836_799_999, ID), `abc-${ID}`, 'restore-me', '',
      `${ID}`, `-${ID}`, `mjw0abcd-${ID}x`, `mjw0abcd-${ID.slice(1)}`, `MJW0ABCD-${ID}`, `mjw0abcd-${ID}\n`, `mjw0abcd${ID}`, `mjw0-bcd-${ID}`,
      `mjw0abcd-é${ID.slice(2)}`, `${'z'.repeat(400)}-${ID}`, `mjw0abcd-${ID.slice(1)}+`,
    ].map((name) => [name]),
  },
  'upload-store': {
    call: runStore,
    files: { [`${PROJECT}/readme.md`]: 'x' },
    inputs: ([
      // A file in pieces, from its begin to its paste.
      [
        begin(5, 'phone-1', 'C:\\DCIM\\my photo.JPG'), ['holds', 0], ['finish', 0], ['piece', 0, 0, 'abc'], ['show', 0], ['piece', 0, 0, 'abc'], ['finish', 0],
        ['piece', 0, 4, 'e'], ['piece', 0, 3, 'def'], ['piece', 0, 3, 'de'], ['finish', 0], ['piece', 0, 3, 'de'], ['piece', 0, 0, 'z'], ['show', 0],
        ['agent-path', 0], ['paste', 0], ['show', 0],
      ],
      // An empty file is whole at once, and an empty piece counts as one.
      [begin(0, 'phone-1', 'empty.txt'), ['show', 0], ['piece', 0, 0, ''], ['finish', 0], ['piece', 0, 0, '']],
      [begin(2), ['piece', 0, 0, ''], ['piece', 0, 0, ''], ['show', 0], ['piece', 0, 0, 'ab'], ['show', 0]],
      // Pieces that arrive together.
      [begin(4), ['pieces-together', 0, [[0, 'ab'], [0, 'ab']]], ['show', 0]],
      [begin(6), ['pieces-together', 0, [[0, 'ab'], [2, 'cd'], [4, 'ef']]], ['finish', 0], ['show', 0]],
      [begin(4), ['pieces-together', 0, [[2, 'cd'], [0, 'ab']]], ['show', 0]],
      // The limits of a device.
      [begin(30 * MEBIBYTE), begin(11 * MEBIBYTE), begin(10 * MEBIBYTE), begin(1), begin(1, 'phone-2')],
      [...times(9, begin(1)), ['discard', 0, 'phone-1'], begin(1), begin(1), ['paste', 1], begin(1), begin(1), ['consume', 2], begin(1), begin(1)],
      [...Array.from({ length: 25 }, (_, index): Step[] => [begin(40 * MEBIBYTE), ['paste', index]]).flat(), begin(24 * MEBIBYTE + 1), begin(24 * MEBIBYTE), begin(1)],
      [['begin-together', 16, 1]],
      [['begin-together', 6, 10 * MEBIBYTE]],
      // Whose upload it is.
      [
        begin(1), ['resolve', 0, 'phone-1', null], ['resolve', 0, 'phone-1', 'project-1'], ['resolve', 0, 'phone-1', 'project-2'], ['resolve', 0, 'phone-1', ''],
        ['resolve', 0, 'phone-2', null], ['discard', 0, 'phone-2'], ['holds', 0], ['discard', 0, 'phone-1'], ['discard', 0, 'phone-1'], ['holds', 0],
        ['resolve', 0, 'phone-1', null], ['piece', 0, 0, 'a'], ['agent-path', 0], ['paste', 0], ['consume', 0], ['show', 0],
      ],
      // How long one is kept.
      [begin(2), ['wait', 23 * HOUR], ['piece', 0, 0, 'a'], ['wait', 23 * HOUR], ['holds', 0], ['wait', HOUR], ['holds', 0]],
      [begin(1), ['wait', 23 * HOUR], ['paste', 0], ['wait', 167 * HOUR], ['holds', 0], ['wait', HOUR], ['holds', 0]],
      [begin(1), ['clear'], ['holds', 0], ['wait', 25 * HOUR], begin(1)],
      [begin(2), ['piece-and-discard', 0], ['wait', 25 * HOUR]],
      // Its folder is gone.
      [begin(1), ['lose-folder', 0], ['paste', 0], ['show', 0], ['discard', 0, 'phone-1']],
      [begin(1, 'phone-1', '.pasted'), ['piece', 0, 0, 'a'], ['paste', 0]],
      // Storing on a task.
      [
        begin(1), begin(1), ['begin-storing', []], ['begin-storing', [0]], ['begin-storing', [0, 1]], ['begin-storing', [1, 1]], ['end-storing', [0]], ['begin-storing', [0]],
        ['end-storing', [0, 1]], ['consume', 0], ['begin-storing', [0]], ['begin-storing', [1, 0]], ['begin-storing', [1]], ['end-storing', [0]],
      ],
      // Used by name.
      [
        begin(0), begin(1), begin(0), begin(0, 'phone-2'), ['resolve-finished', [0, 2, 0], 'phone-1', 'project-1'], ['resolve-finished', [], 'phone-1', 'project-1'],
        ['resolve-finished', [], 'phone-1', ''], ['resolve-finished', [0], 'phone-1', ''], ['resolve-finished', [0], 'phone-1', 'project-2'],
        ['resolve-finished', [0, 1, 'missing'], 'phone-1', 'project-1'], ['resolve-finished', ['missing', 1], 'phone-1', 'project-1'],
        ['resolve-finished', [3], 'phone-1', 'project-1'], ['resolve-finished', [3], 'phone-2', 'project-1'],
      ],
    ] satisfies Step[][]).map((steps) => [steps]),
  },
  'upload-packets-windows': {
    call: uploadPackets('win32'),
    inputs: [
      ...['pwsh', 'powershell.exe', 'cmd', 'bash', 'nu', 'fish', 'wsl.exe', ''].map((shell) => [{ shell }, [WINDOWS_PDF, WINDOWS_TEXT]]),
      [{ shell: null }, [WINDOWS_PDF]],
      [{ shell: 'pwsh' }, []],
      [{ shell: 'bash', images: IMAGES }, [WINDOWS_PNG]],
      [{ shell: 'wsl', cliTarget: WSL }, [WINDOWS_PDF]],
      [{ shell: 'pwsh', cliTarget: WSL }, [WINDOWS_PDF]],
      [{ shell: 'wsl', cliTarget: { kind: 'wsl', distro: 'Ubuntu' } }, [WINDOWS_PDF]],
      [{ shell: 'pwsh', cliTarget: ssh('bash'), agentPath: onHost('/home/dev/proj/my file.pdf') }, [WINDOWS_PDF]],
      [{ shell: 'pwsh', cliTarget: ssh('fish'), agentPath: onHost("/home/dev/proj/it's.txt") }, [WINDOWS_TEXT]],
      [{ shell: 'pwsh', cliTarget: ssh(''), agentPath: onHost('/home/dev/proj/my file.pdf') }, [WINDOWS_PDF]],
      [{ shell: 'bash', cliTarget: ssh('bash'), agentPath: { kind: 'not-on-host', reason: 'the host is not connected' } }, [WINDOWS_PDF]],
    ] as [PasteFacts, PastedUpload[]][],
  },
  'upload-packets-posix': {
    call: uploadPackets('linux'),
    inputs: [
      [{ shell: 'zsh' }, [POSIX_TEXT]],
      [{ shell: 'bash', images: IMAGES }, [POSIX_PNG, POSIX_BMP, POSIX_TEXT]],
      [{ shell: 'bash', images: {} }, [POSIX_PNG]],
      [{ shell: 'bash', images: null }, [POSIX_PNG]],
      [{ shell: 'bash' }, [POSIX_PNG, POSIX_BMP]],
      [{ shell: 'bash', bracketed: false }, [POSIX_TEXT]],
      [{ shell: 'bash', bracketed: true }, [POSIX_TEXT]],
      [{ shell: 'bash', bracketed: false, permissionPrompt: true }, [POSIX_TEXT]],
      [{ shell: 'bash', permissionPrompt: true }, []],
      [{ shell: 'bash', bracketed: true, meanwhile: 'paste-mode-off' }, [POSIX_TEXT]],
      [{ shell: 'bash', bracketed: true, meanwhile: 'prompt-opens' }, [POSIX_TEXT]],
      [{ shell: 'bash', meanwhile: 'prompt-opens', agentPath: { kind: 'not-on-host', reason: 'late' } }, [POSIX_TEXT]],
    ] as [PasteFacts, PastedUpload[]][],
  },
  'paste-uploads': {
    platform: 'linux',
    call: async (facts: PasteFacts, uploads: PastedUpload[], how: 'terminal' | 'with-a-message' | 'fails') => {
      const { sessionManager, store, log } = pasteWorld(facts);
      const terminalSubmit = {
        pasteContent: async (...values: unknown[]) => {
          log.push(['terminal', ...values]);
          if (how === 'fails') throw new Error('the terminal is gone');
        },
      };
      const pasteText = how === 'with-a-message' ? async (...values: unknown[]) => { log.push(['message', ...values]); } : undefined;
      try {
        const outcome = await pasteUploadsIntoSession({ sessionManager, terminalSubmit } as never, store as never, 'session-1', uploads as never, pasteText);
        return { outcome, log };
      } catch (error) {
        return { threw: (error as Error).message, log };
      }
    },
    inputs: [
      [{ shell: 'bash' }, [POSIX_PNG, POSIX_TEXT], 'terminal'],
      [{ shell: 'bash' }, [POSIX_PNG, POSIX_TEXT], 'with-a-message'],
      [{ shell: 'bash' }, [POSIX_PNG], 'fails'],
      [{ shell: 'bash', permissionPrompt: true }, [POSIX_PNG], 'terminal'],
      [{ shell: 'bash', agentPath: { kind: 'not-on-host', reason: 'the upload is gone' } }, [POSIX_PNG], 'terminal'],
    ] as [PasteFacts, PastedUpload[], 'terminal' | 'with-a-message' | 'fails'][],
  },
};
