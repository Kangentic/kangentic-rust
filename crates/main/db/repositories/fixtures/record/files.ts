// Attachments, whose files are in memory.
import path from 'node:path';
import { attachmentDiskName } from '../../../../../../src/main/db/attachment-filename';
import { AttachmentRepository } from '../../../../../../src/main/db/repositories/attachment-repository';
import { attachmentFromBytes, attachmentTooLargeMessage, mediaTypeForFilename, readFileAsAttachment } from '../../../../../../src/main/db/repositories/attachment-utils';
import { BacklogAttachmentRepository } from '../../../../../../src/main/db/repositories/backlog-attachment-repository';
import { type Call, id, projectCalls, row, task } from './harness';

interface Disk { files: Map<string, Buffer>; folders: Set<string> }
const disk = () => (globalThis as unknown as { portRecordFiles: Disk }).portRecordFiles;

/** The files with their bytes, and the folders that were made. */
const contents = () => [[...disk().files].sort(([left], [right]) => (left < right ? -1 : 1)).map(([file, bytes]) => [file, bytes.toString('base64')]), [...disk().folders].sort()];

/** A repository that also has calls to change the disk, and says what each call left there. */
function onDisk(repository: object, asked: unknown[]): object {
  const own: Record<string, (...values: string[]) => void> = {
    makeFolder: (folder) => { disk().folders.add(folder); },
    putFile: (file, text) => { disk().files.set(file, Buffer.from(text)); },
    dropFile: (file) => { disk().files.delete(file); },
  };
  return new Proxy(repository, {
    get: (target, method: string) => (...values: string[]) => {
      const before = JSON.stringify(contents());
      try {
        const call = own[method] ?? (target as typeof own)[method];
        return call.apply(target, values);
      } finally {
        if (JSON.stringify(contents()) !== before) asked.push(contents());
      }
    },
  });
}

const base64 = (text: string) => Buffer.from(text).toString('base64');

/** The same calls for tasks and for backlog items, in projects at these paths. */
function calls(folder: 'tasks' | 'backlog', owners: Call, setPath: (rowId: string, file: string) => Call, project: string, moved: string): Call[][] {
  const slashes = (file: string) => file.replaceAll('\\', '/');
  const kept = (root: string, owner: string) => slashes(path.join(root, '.kangentic', folder, owner, 'attachments'));
  const [first, second, third] = [id(8), id(9), id(10)];
  return [
    [
      owners, ['list', 'a'], ['getById', 'gone'], ['getPathsForTask', 'a'],
      ['makeFolder', slashes(path.join(project, '.kangentic', folder, 'a'))],
      ['add', project, 'a', 'Screen shot é🚀.png', base64('one'), 'image/png'],
      ['at', '2026-12-23T10:00:00.000Z'], ['add', project, 'a', 'notes.txt', '', 'text/plain'],
      ['at', '2026-12-22T10:00:00.000Z'], ['add', `${project}/sub/../`, 'b', '..\\..\\x/y.md', 'not base64 at all!', 'text/markdown'],
      ['add', project, 'gone', 'x.png', base64('x'), 'image/png'],
      ['list', 'a'], ['getPathsForTask', 'a'], ['getById', first],
      ['getDataUrl', first], ['getDataUrl', second], ['getDataUrl', 'gone'],
      ['dropFile', `${kept(project, 'a')}/${second}_notes.txt`], ['getDataUrl', second], ['remove', second], ['remove', 'gone'],
      setPath(first, project), ['getDataUrl', first],
      ['remove', first], ['remove', third], ['list', 'b'],
    ],
    // The folder goes with the last file, and stays while something else is in it.
    [
      owners, ['makeFolder', slashes(path.join(project, '.kangentic', folder, 'a'))], ['makeFolder', slashes(path.join(project, '.kangentic', folder, 'b'))],
      ['add', project, 'a', 'one.png', base64('one'), 'image/png'], ['add', project, 'a', 'two.png', base64('two'), 'image/png'],
      ['add', project, 'b', 'three.png', base64('three'), 'image/png'], ['putFile', `${kept(project, 'b')}/mine.txt`, 'mine'],
      ['deleteByTaskId', 'a'], ['deleteByTaskId', 'a'], ['deleteByTaskId', 'b'], ['deleteByTaskId', 'gone'],
    ],
    // A file that cannot be written leaves no row.
    [owners, ['putFile', kept(project, 'a'), 'a file'], ['add', project, 'a', 'one.png', base64('one'), 'image/png'], ['list', 'a']],
    // A folder that moved, with a sibling whose name begins the same.
    [
      owners, ['add', project, 'a', 'one.png', base64('one'), 'image/png'], ['add', `${project}-2`, 'a', 'two.png', base64('two'), 'image/png'],
      ['add', project, 'b', 'three.png', base64('three'), 'image/png'],
      ['rewritePathPrefix', project, project], ['rewritePathPrefix', project, moved], ['rewritePathPrefix', project, moved],
    ],
    // Rows left behind: one whose file is at the new place, one whose file is at both, one at neither.
    [
      owners, ['add', project, 'a', 'one.png', base64('one'), 'image/png'], ['add', project, 'a', 'two.png', base64('two'), 'image/png'], ['add', project, 'b', 'three.png', base64('three'), 'image/png'],
      ['healMovedFiles', moved],
      ['putFile', `${kept(moved, 'a')}/${first}_one.png`, 'one'], ['putFile', `${kept(moved, 'a')}/${second}_two.png`, 'two'],
      ['dropFile', `${kept(project, 'a')}/${first}_one.png`], ['dropFile', `${kept(project, 'b')}/${third}_three.png`],
      ['healMovedFiles', project], ['healMovedFiles', moved], ['healMovedFiles', moved], ['getDataUrl', first],
    ],
  ];
}

const taskRows: Call = ['sql', task('a'), task('b')];
const backlogRow = (itemId: string) => row('backlog_tasks', { id: itemId, title: itemId, position: 0, created_at: 't', updated_at: 't' });
const backlogRows: Call = ['sql', backlogRow('a'), backlogRow('b')];
const setTaskPath = (rowId: string, file: string): Call => ['sql', `UPDATE task_attachments SET file_path = '${file}' WHERE id = '${rowId}'`];
const setBacklogPath = (rowId: string, file: string): Call => ['sql', `UPDATE backlog_attachments SET file_path = '${file}' WHERE id = '${rowId}'`];

const tasks = (db: ConstructorParameters<typeof AttachmentRepository>[0], asked: unknown[]) => onDisk(new AttachmentRepository(db), asked);
const backlog = (db: ConstructorParameters<typeof AttachmentRepository>[0], asked: unknown[]) => onDisk(new BacklogAttachmentRepository(db), asked);

const windowsJoins = ['C:/repo', 'c:repo', 'C:\\', 'C:', '\\', '\\\\', '//srv/share/x', '\\\\srv\\share', '///a/b', '\\\\srv', '', '.', '..\\a', 'C:\\a\\..\\..\\b', '\\\\srv\\share\\..\\..\\b', '/a/./b/', '\\\\?\\C:\\a', 'a\\..\\..\\b', '\\\\srv\\\\share\\x', '//srv//share', '\\\\srv\\\\'];
const linuxJoins = ['/repo', '/', '', '.', '../a', '/a/../../b', 'a/../../b', '//srv/share/', '/a\\b/./c/', 'C:\\repo'];
const joinParts = [['.kangentic', 'tasks', 'id', 'attachments'], ['x_..png'], ['..', 't']];
const joins = (folders: string[]) => folders.flatMap((folder) => joinParts.map((parts) => [folder, parts]));
const join = (folder: string, parts: string[]) => path.join(folder, ...parts);
const split = (file: string) => [path.dirname(file), path.basename(file)];

const names = ['a.PNG', 'photo.jpeg', '.png', 'png', 'a.', 'a.tar.gz', 'C:\\x\\a.md', '/x/b.yml', 'a.b\\c', 'dir.png/', '', '..png', 'a.ts', 'a.TXT', 'x.exe',
  'a.gif', 'a.webp', 'a.svg', 'a.bmp', 'a.ico', 'a.pdf', 'a.json', 'a.xml', 'a.zip', 'a.tar', 'a.jpg', 'a.csv', 'a.html', 'a.css', 'a.js', 'a.yaml', 'a.log', 'a.constructor'];

export default {
  'attachments-windows': { ...projectCalls(tasks, calls('tasks', taskRows, setTaskPath, 'C:\\Projects\\app', 'D:\\Moved\\app')), files: {}, platform: 'win32' },
  'attachments-linux': { ...projectCalls(tasks, calls('tasks', taskRows, setTaskPath, '/home/dev/app', '/srv/app')), files: {}, platform: 'linux' },
  'backlog-attachments-windows': { ...projectCalls(backlog, calls('backlog', backlogRows, setBacklogPath, 'C:\\Projects\\app', 'D:\\Moved\\app')), files: {}, platform: 'win32' },
  'backlog-attachments-linux': { ...projectCalls(backlog, calls('backlog', backlogRows, setBacklogPath, '/home/dev/app', '/srv/app')), files: {}, platform: 'linux' },

  'path-join-windows': { call: join, inputs: joins(windowsJoins), platform: 'win32' },
  'path-join-linux': { call: join, inputs: joins(linuxJoins), platform: 'linux' },
  'path-split-windows': { call: split, inputs: [['C:\\a\\b.png'], ['C:/a/b\\c d.png'], ['\\\\srv\\share\\a\\b'], ['a\\b\\'], ['C:a\\b.png']], platform: 'win32' },
  'path-split-linux': { call: split, inputs: [['/a/b.png'], ['/a/b\\c.png'], ['a/b/']], platform: 'linux' },

  'media-type-for-filename': { call: mediaTypeForFilename, inputs: names.map((name) => [name]) },
  'attachment-disk-name': {
    call: attachmentDiskName,
    inputs: [['id', 'a b.png'], ['id', 'é🚀/\\:*.md'], ['id', ''], ['id', `${'x'.repeat(300)}.png`], ['id', 'x'.repeat(300)], ['id', `${'x'.repeat(300)}.${'e'.repeat(15)}`],
      ['id', `${'x'.repeat(300)}.${'e'.repeat(16)}`], ['id', `${'x'.repeat(248)}.png`], ['id', `${'x'.repeat(249)}.png`], ['id', '../..']],
  },
  'from-base64': {
    call: (text: string) => [...Buffer.from(text, 'base64')],
    inputs: ['', 'YWJj', 'YWI=', 'YQ==', 'YQ', 'YQ==YQ==', 'a', 'YWJjZ', 'Y W\nJj', '-_-_', '+/+/', 'YW!Jj', 'é', 'YWJjé', 'YR==', '=YQ'].map((text) => [text]),
  },
  'attachment-from-bytes': {
    call: (bytes: number[], named: string, override: string | null) => attachmentFromBytes(Buffer.from(bytes), named, override ?? undefined),
    inputs: [[[1, 2, 255], '/home/dev/a.png', null], [[], 'C:\\x\\b.txt', 'mine.md'], [[104], 'plain', ''], [[104], '', null]],
  },
  'attachment-too-large-message': { call: attachmentTooLargeMessage, inputs: [[52_428_801], [78_643_200], [5_000_000_000]] },
  'read-file-as-attachment-windows': { call: (file: string, name: string | null) => readFileAsAttachment(file, name ?? undefined), inputs: [['C:\\x\\a.png', null], ['C:/x/a.png', 'b.txt'], ['C:a.png', null]], files: { 'C:/x/a.png': 'picture', 'C:a.png': 'picture' }, platform: 'win32' },
  'read-file-as-attachment-linux': { call: (file: string, name: string | null) => readFileAsAttachment(file, name ?? undefined), inputs: [['/x/a\\b.png', null], ['/x/c.md', null]], files: { '/x/a/b.png': 'picture', '/x/c.md': '# é' }, platform: 'linux' },
};
