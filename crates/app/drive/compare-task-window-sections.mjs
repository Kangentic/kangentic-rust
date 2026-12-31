/**
 * What `compare-columns.mjs` does for the task window: changes, Git actions, pull requests and conversations.
 *
 *   node crates/app/drive/compare-columns.mjs changes git-actions gitlab bitbucket other-hosts conversations
 *
 * Every section first makes its tasks and their worktrees with the program, in columns that start no agent. Then the
 * programs are closed, and this script puts work into the worktrees with Git, at a fixed time, so that both programs
 * see the same commits. GitLab and Bitbucket are played on 127.0.0.1, their Git addresses included.
 */
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { brotliDecompressSync } from 'node:zlib';
import { buildEnvironment, homeFolders } from '../../../scripts/port-bench/programs.mjs';

/** A picture of one red pixel, and one of one blue pixel. */
const RED = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const BLUE = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADBwIAMCbHYQAAAABJRU5ErkJggg==';

/** Words that every step of a page has. A step goes to the page as text, so it can use nothing else of this file. */
const HELPERS = `
  const { api, ask, places } = given;
  const taskOf = async (title) => (await api.tasks.list()).find((task) => task.title === title);
  const inputOf = (task) => ({ worktreePath: task.worktree_path, projectPath: places.project, baseBranch: task.base_branch ?? 'main' });
  /** The original hands a picture over as bytes, and the port as base64. */
  const inBase64 = (picture) => {
    for (const side of [picture?.original, picture?.modified]) if (side?.bytes && typeof side.bytes !== 'string') side.bytes = btoa(Array.from(side.bytes, (byte) => String.fromCharCode(byte)).join(''));
    return picture;
  };
  /** Three facts for the main process alone. No page reads them, and the port keeps them in the core. */
  const forThePage = (state) => {
    if (state) for (const key of ['pushRemote', 'pushUrl', 'pullRequestHeadSha']) delete state[key];
    return state;
  };
  /** How a window was left, with its keys in the order of the alphabet. The port writes them in the order of its type. */
  const inOrder = (text) => (typeof text === 'string' ? JSON.stringify(Object.fromEntries(Object.entries(JSON.parse(text)).sort())) : text);
  const target = (task) => ({ kind: 'task', taskId: task.id });
  /** Tasks with a worktree each, in a column that starts no agent. */
  const makeTasks = async (titles) => {
    await ask('worktrees on', () => api.config.setProjectOverrides({ git: { worktreesEnabled: true } }));
    for (const lane of await api.swimlanes.list()) if (lane.auto_spawn) await api.swimlanes.update({ id: lane.id, auto_spawn: false });
    const lane = (await api.swimlanes.list()).find((one) => one.name === 'Executing');
    for (const title of titles) {
      const task = await ask('create ' + title, () => api.tasks.create({ title, description: 'About ' + title, swimlane_id: lane.id, customBranchName: 'work/' + title, baseBranch: 'main' }));
      await ask('a worktree for ' + title, () => api.tasks.switchBranch({ taskId: task.id, newBaseBranch: 'main', enableWorktree: true }));
    }
    // The program notes the commit of a new branch a moment later.
    await new Promise((resolve) => setTimeout(resolve, 3000));
  };
  /** All that the Changes panel can ask about one checkout. */
  const readChanges = async (name, input) => {
    for (const scope of ['working', 'staged', 'branch']) {
      const answer = await ask(name + ': files, ' + scope, () => api.git.diffFiles({ ...input, scope }));
      for (const file of answer?.files ?? []) {
        const one = { ...input, scope, filePath: file.path, status: file.status, oldPath: file.oldPath };
        await ask(name + ': ' + scope + ' ' + file.path, () => api.git.fileContent(one));
        if (file.path.endsWith('.png')) await ask(name + ': picture, ' + scope + ' ' + file.path, async () => inBase64(await api.git.fileImage(one)));
      }
    }
    await ask(name + ': work state', async () => forThePage(await api.git.workState(input)));
    await ask(name + ': summary', () => api.git.branchSummary(input));
    await ask(name + ': head', () => api.git.worktreeHead({ path: input.worktreePath ?? input.projectPath }));
    await ask(name + ': pending', () => api.git.checkPendingChanges({ checkPath: input.worktreePath ?? input.projectPath }));
    const graph = await ask(name + ': history', () => api.git.commitGraph(input));
    for (const [place, commit] of (graph?.commits ?? []).entries()) {
      if (place > 3) break;
      const files = await ask(name + ': files of commit ' + place, () => api.git.diffFiles({ ...input, commitOid: commit.hash }));
      const file = files?.files[0];
      if (file) await ask(name + ': first file of commit ' + place, () => api.git.fileContent({ ...input, commitOid: commit.hash, filePath: file.path, status: file.status, oldPath: file.oldPath }));
    }
  };
  /** A task's row without what every step changes. */
  const readTask = async (name, title) => ask(name, async () => {
    const { updated_at: _time, detail_view_state: view, ...rest } = await taskOf(title);
    return { ...rest, detail_view_state: inOrder(view) };
  });
`;
const step = (work) => `async (given) => { ${HELPERS}
  return (${work})({ ...given, taskOf, inputOf, target, makeTasks, readChanges, readTask });
}`;

/** Git for this script, at a time that never moves. */
function gitIn(home, folder, minute = 0) {
  const time = `2026-11-20T10:${String(minute).padStart(2, '0')}:00Z`;
  const env = { ...buildEnvironment(home), GIT_AUTHOR_DATE: time, GIT_COMMITTER_DATE: time };
  return (...words) => execFileSync('git', ['-c', 'protocol.file.allow=always', ...words], { cwd: folder, env, stdio: ['ignore', 'pipe', 'pipe'] }).toString();
}

/** The same Git where a refusal is the point, such as a merge with conflicts. */
function attempt(git, ...words) {
  try {
    git(...words);
  } catch {
    // The state it leaves behind is what the section looks at.
  }
}

/** The archive of conversations with its rows unpacked, as the two programs pack one text into other bytes. */
export function readArchive(tables) {
  const rows = new Map();
  for (const { piece, piece_count: _count, payload, ...row } of tables.transcript_archive_rows ?? []) {
    const key = `${row.agent_session_id} ${row.row_start}`;
    if (!rows.has(key)) rows.set(key, { ...row, pieces: [] });
    rows.get(key).pieces[piece] = payload;
  }
  const unpacked = [...rows].sort(([one], [other]) => (one < other ? -1 : 1)).map(([, { pieces, ...row }]) => ({
    ...row,
    entries: JSON.parse(brotliDecompressSync(Buffer.concat(pieces)).toString('utf8')),
  }));
  return { ...tables, transcript_archive_rows: unpacked };
}

/** The questions to a played host. What only reads comes when a program has time for it, so each counts once. */
export function questionsOf(asked) {
  const reads = asked.filter((one) => one.method === 'GET').map((one) => JSON.stringify(one));
  return { reads: [...new Set(reads)].sort(), writes: asked.filter((one) => one.method !== 'GET') };
}

/** What Git says of every repository beside the open project: commits, branches, settings and the state of each worktree. */
export function repositoriesOf(home) {
  const beside = path.dirname(homeFolders(home).project);
  const facts = {};
  for (const name of fs.readdirSync(beside)) {
    const folder = path.join(beside, name);
    if (!fs.existsSync(path.join(folder, '.git')) && !fs.existsSync(path.join(folder, 'HEAD'))) continue;
    const say = (where, ...words) => {
      try {
        return gitIn(home, where)(...words).split(/\r?\n/);
      } catch (error) {
        return [`refused: ${String(error.stderr).trim()}`];
      }
    };
    const worktrees = say(folder, 'worktree', 'list', '--porcelain');
    const places = worktrees.filter((line) => line.startsWith('worktree ')).map((line) => line.slice(9));
    facts[name] = {
      commits: say(folder, 'log', '--all', '--topo-order', '--format=%T %an <%ae> %cn <%ce>%n%B'),
      branches: say(folder, 'for-each-ref', '--format=%(refname) %(tree) %(upstream)'),
      settings: say(folder, 'config', '--local', '--list'),
      worktrees,
      states: Object.fromEntries(places.filter((place) => !/\.git$/.test(place)).map((place) => [path.basename(place), {
        files: say(place, 'status', '--porcelain=v2', '--branch', '--untracked-files=all'),
        settings: say(place, 'config', '--worktree', '--list'),
      }])),
    };
  }
  return facts;
}

/** Which of these ids are commits, in the same order. Every repository of the home is asked, those of a played host too. */
export function commitsAmong(home, ids) {
  if (ids.length === 0) return [];
  const found = new Set();
  const isRepository = (folder) => fs.existsSync(path.join(folder, '.git')) || fs.existsSync(path.join(folder, 'HEAD'));
  const beside = path.dirname(homeFolders(home).project);
  const places = [beside, home].flatMap((folder) => fs.readdirSync(folder).map((name) => path.join(folder, name)));
  const hosts = path.join(home, 'hosts');
  if (fs.existsSync(hosts)) places.push(...fs.readdirSync(hosts, { recursive: true }).filter((name) => name.endsWith('.git')).map((name) => path.join(hosts, name)));
  for (const folder of places.filter(isRepository)) {
    const kinds = execFileSync('git', ['cat-file', '--batch-check=%(objectname) %(objecttype)'], { cwd: folder, env: buildEnvironment(home), input: ids.join('\n'), encoding: 'utf8' });
    for (const [, id] of kinds.matchAll(/^([0-9a-f]{40}) commit$/gm)) found.add(id);
  }
  return ids.filter((id) => found.has(id));
}

/** The folder of each worktree, by the title of its task. */
function worktreesOf(places) {
  const blocks = gitIn(places.home, places.project)('worktree', 'list', '--porcelain').split(/\r?\n\r?\n/);
  return Object.fromEntries(blocks.flatMap((block) => {
    const folder = /^worktree (.+)$/m.exec(block)?.[1];
    const branch = /^branch refs\/heads\/work\/(.+)$/m.exec(block)?.[1];
    return folder && branch ? [[branch.trim(), path.normalize(folder.trim())]] : [];
  }));
}

const write = (folder, file, content) => {
  const full = path.join(folder, file);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content);
  keepTime(full, content);
};
/** A file time that both programs see, and that moves as soon as the content does, because Git trusts it. */
const keepTime = (file, content) => {
  const second = createHash('sha1').update(content).digest().readUInt32BE(0) % 1_000_000;
  const time = new Date(Date.UTC(2026, 10, 1) + second * 1000);
  fs.utimesSync(file, time, time);
};
const manyLines = (change = {}) => Array.from({ length: 12_000 }, (_, line) => change[line] ?? `line ${line} of a long file, with some words in it`).join('\n').concat('\n');

const changes = {
  name: 'changes',
  write: step(async ({ makeTasks }) => makeTasks(['kinds', 'conflicts', 'detached', 'submodule', 'clean'])),
  between: (places) => {
    const folders = worktreesOf(places);
    const inside = (title, minute) => gitIn(places.home, folders[title], minute);

    // Every kind of change, in two commits, in the index and beside it.
    const { kinds } = folders;
    write(kinds, 'big.txt', manyLines());
    write(kinds, 'picture.png', Buffer.from(RED, 'base64'));
    write(kinds, 'data.bin', Buffer.from([0, 1, 2, 3, 0, 255]));
    write(kinds, 'old-name.ts', Array.from({ length: 30 }, (_, line) => `export const value${line} = ${line};`).join('\n').concat('\n'));
    write(kinds, 'gone.ts', 'export const gone = true;\n');
    write(kinds, 'twice.ts', 'one\ntwo\nthree\n');
    write(kinds, 'a folder/größe 日本.txt', 'äöü\n');
    write(kinds, 'windows.txt', 'one\r\ntwo\r\nthree\r\n');
    write(kinds, 'no-end.txt', 'no line end');
    inside('kinds')('add', '.');
    inside('kinds', 1)('commit', '-m', 'Add the files', '-m', 'With a body.\n\nIn two parts, and an é.');
    inside('kinds')('mv', 'old-name.ts', 'src/new-name.ts');
    fs.appendFileSync(path.join(kinds, 'src', 'new-name.ts'), 'export const last = 1;\n');
    write(kinds, 'big.txt', manyLines({ 10: 'changed near the start', 6000: 'changed in the middle' }));
    inside('kinds')('add', '.');
    inside('kinds', 2)('commit', '-m', 'Rename one, change another');
    inside('kinds')('tag', 'v1');
    write(kinds, 'picture.png', Buffer.from(BLUE, 'base64'));
    write(kinds, 'twice.ts', 'one\nTWO\nthree\n');
    write(kinds, 'staged-new.ts', 'export {};\n');
    inside('kinds')('add', 'picture.png', 'twice.ts', 'staged-new.ts');
    inside('kinds')('mv', 'src/main.ts', 'src/moved.ts');
    write(kinds, 'twice.ts', 'one\nTWO\nthree\nfour\n');
    write(kinds, 'big.txt', manyLines({ 10: 'changed near the start', 6000: 'changed again', 11_999: 'changed at the end' }));
    write(kinds, 'data.bin', Buffer.from([9, 9, 0, 9]));
    write(kinds, 'windows.txt', 'one\r\nTWO\r\nthree\r\n');
    write(kinds, 'no-end.txt', 'no line end\nbut now');
    fs.rmSync(path.join(kinds, 'gone.ts'));
    write(kinds, 'new/untracked one.txt', 'new\n');
    write(kinds, 'new/deep/two.txt', '');
    write(kinds, 'new/picture.png', Buffer.from(RED, 'base64'));
    write(kinds, 'README.md', '');

    // A merge that stopped: both changed one, one took away what the other changed, both added one.
    const { conflicts } = folders;
    write(conflicts, 'src/main.ts', 'export const one = 2;\n');
    write(conflicts, 'both.txt', 'ours\n');
    fs.rmSync(path.join(conflicts, 'README.md'));
    inside('conflicts')('add', '-A');
    inside('conflicts', 3)('commit', '-m', 'Our side');
    const main = gitIn(places.home, places.project, 4);
    write(places.project, 'src/main.ts', 'export const one = 3;\n');
    write(places.project, 'both.txt', 'theirs\n');
    write(places.project, 'README.md', '# A project\n\nMore.\n');
    main('add', 'src/main.ts', 'both.txt', 'README.md');
    main('commit', '-m', 'Their side');
    attempt(inside('conflicts', 5), 'merge', 'main');

    write(folders.detached, 'one.txt', '1\n');
    inside('detached')('add', '.');
    inside('detached', 6)('commit', '-m', 'Before it is detached');
    inside('detached')('checkout', '--detach');
    write(folders.detached, 'one.txt', '2\n');

    inside('submodule')('submodule', 'add', places.second.replaceAll('\\', '/'), 'part');
    // The folder of the program would be in the commit.
    inside('submodule')('config', '-f', '.gitmodules', 'submodule.part.url', '../second-project');
    inside('submodule')('add', '.gitmodules');
    inside('submodule', 7)('commit', '-m', 'Add a part');
    const part = path.join(folders.submodule, 'part');
    write(part, 'more.txt', 'more\n');
    const partGit = gitIn(places.home, part, 8);
    partGit('-c', 'user.name=compare', '-c', 'user.email=compare@example.invalid', 'add', '.');
    partGit('-c', 'user.name=compare', '-c', 'user.email=compare@example.invalid', 'commit', '-m', 'More in the part');

    // A repository with no commit yet, which no task has.
    const plain = gitIn(places.home, places.plain);
    plain('init', '-b', 'main');
    write(places.plain, 'staged.txt', 'staged\n');
    plain('add', 'staged.txt');
  },
  read: step(async ({ api, ask, places, taskOf, inputOf, readChanges }) => {
    const project = await api.projects.getCurrent();
    for (const title of ['kinds', 'conflicts', 'detached', 'submodule', 'clean']) {
      const task = await taskOf(title);
      await readChanges(title, inputOf(task));
      await ask(`${title}: what the task changed`, () => api.git.taskChanges({ projectId: project.id, taskId: task.id }));
    }
    await readChanges('no worktree', { projectPath: places.project, baseBranch: 'main' });
    await readChanges('no commit yet', { projectPath: places.plain, baseBranch: 'main' });
    await readChanges('a base that is not there', { ...inputOf(await taskOf('clean')), baseBranch: 'nowhere' });

    const kinds = inputOf(await taskOf('kinds'));
    for (const filePath of ['big.txt', 'src/new-name.ts', 'src/moved.ts', 'twice.ts', 'picture.png', 'new/untracked one.txt', 'a folder/größe 日本.txt', 'not-there.txt']) {
      await ask(`history of ${filePath}`, () => api.git.fileHistory({ ...kinds, filePath }));
      await ask(`blame of ${filePath}`, () => api.git.blame({ ...kinds, filePath }));
    }
    await ask('a short history', () => api.git.commitGraph({ ...kinds, maxCommits: 1, baseContextCount: 1 }));
    await ask('one commit of a file', () => api.git.fileHistory({ ...kinds, filePath: 'big.txt', maxCommits: 1 }));
    await ask('a commit that is not there', () => api.git.diffFiles({ ...kinds, commitOid: '0123456789012345678901234567890123456789' }));
    await ask('branches', () => api.git.listBranches());
    for (const ref of ['main', 'v1', 'work/kinds', 'nowhere', '', '--all', 'HEAD']) await ask(`what is ${ref || 'an empty name'}`, () => api.git.resolveRef(ref));
    await ask('is Git there', async () => ({ ...await api.git.detect(), path: null }));
  }),
};

const gitActions = {
  name: 'git-actions',
  write: step(async ({ makeTasks }) => makeTasks(['commit', 'staged', 'hook', 'behind', 'diverged', 'base'])),
  between: (places) => {
    const remote = path.join(path.dirname(places.project), 'remote.git');
    const project = gitIn(places.home, places.project, 1);
    const folders = worktreesOf(places);
    const inside = (title, minute) => gitIn(places.home, folders[title], minute);
    gitIn(places.home, path.dirname(places.project))('clone', '--bare', places.project, remote);
    gitIn(places.home, remote)('config', 'core.logAllRefUpdates', 'false');
    project('remote', 'add', 'origin', remote.replaceAll('\\', '/'));
    project('fetch', 'origin');

    for (const title of ['commit', 'staged']) {
      write(folders[title], 'src/main.ts', 'export const one = 10;\n');
      write(folders[title], 'new one.txt', 'new\n');
      write(folders[title], 'third.txt', 'third\n');
      write(folders[title], 'README.md', '# Changed\n');
    }
    write(folders.hook, 'one.txt', 'one\n');
    // A hook that refuses one task's commit, with words of its own.
    write(path.join(places.project, '.git', 'hooks'), 'pre-commit', '#!/bin/sh\ncase "$(git branch --show-current)" in work/hook) echo "the hook says no" >&2; exit 1;; esac\n');

    // The remote has a commit of the same branch that the worktree lacks.
    for (const title of ['behind', 'diverged']) {
      inside(title)('push', 'origin', `work/${title}`);
      const other = path.join(places.home, `other-${title}`);
      gitIn(places.home, places.home)('clone', '-b', `work/${title}`, remote, other);
      write(other, 'theirs.txt', 'theirs\n');
      const git = gitIn(places.home, other, 2);
      git('add', '.');
      git('-c', 'user.name=other', '-c', 'user.email=other@example.invalid', 'commit', '-m', 'Theirs');
      git('push', 'origin', `work/${title}`);
    }
    write(folders.diverged, 'ours.txt', 'ours\n');
    inside('diverged')('add', '.');
    inside('diverged', 3)('commit', '-m', 'Ours');

    // The base has moved on at the remote alone.
    const other = path.join(places.home, 'other-main');
    gitIn(places.home, places.home)('clone', remote, other);
    write(other, 'from-the-base.txt', 'base\n');
    const git = gitIn(places.home, other, 4);
    git('add', '.');
    git('-c', 'user.name=other', '-c', 'user.email=other@example.invalid', 'commit', '-m', 'The base moves on');
    git('push', 'origin', 'main');
  },
  mend: step(async ({ api, ask, places, taskOf, inputOf, target, readTask }) => {
    const task = await taskOf('commit');
    const files = (name, one = task) => ask(name, () => api.git.diffFiles({ ...inputOf(one), scope: 'staged' }));
    const act = (name, one, input) => ask(name, () => api.git.stageFiles(target(one), input));
    await act('stage one', task, { paths: ['new one.txt'], staged: true });
    await files('after one');
    await act('stage all', task, { paths: 'all', staged: true });
    await files('after all');
    await act('unstage one', task, { paths: ['README.md'], staged: false });
    await files('after unstaging one');
    await act('unstage all', task, { paths: 'all', staged: false });
    await files('after unstaging all');
    await act('stage what is not there', task, { paths: ['nowhere.txt'], staged: true });
    await act('stage a file outside', task, { paths: ['../../outside.txt'], staged: true });
    await act('stage nothing', task, { paths: [], staged: true });

    for (const path of ['README.md', 'new one.txt', 'nowhere.txt', '../outside.txt']) {
      const snapshot = await ask(`snapshot of ${path}`, () => api.git.fileSnapshot(target(task), path));
      await ask(`discard ${path} with a wrong mark`, () => api.git.discardFile(target(task), { path, expectedObjectId: '0123456789012345678901234567890123456789' }));
      await ask(`discard ${path}`, () => api.git.discardFile(target(task), { path, expectedObjectId: snapshot?.objectId ?? null }));
    }
    await ask('after the discards', () => api.git.diffFiles({ ...inputOf(task), scope: 'working' }));

    const commit = (name, one, input) => ask(name, () => api.git.commit(target(one), { pushAfter: false, ...input }));
    await commit('commit with no message', task, { message: '  ' });
    await commit('commit all', task, { message: 'The subject\n\nA body with "quotes", an é and\n# a line with a cross' });
    await commit('commit nothing', task, { message: 'Nothing' });
    const staged = await taskOf('staged');
    await act('stage one of four', staged, { paths: ['third.txt'], staged: true });
    await commit('commit what is staged', staged, { message: 'Only the third', pushAfter: true });
    await ask('what is left', () => api.git.diffFiles({ ...inputOf(staged), scope: 'working' }));
    await commit('a hook refuses', await taskOf('hook'), { message: 'Refused' });

    await ask('publish', () => api.git.push(target(task)));
    await ask('push with nothing to push', () => api.git.push(target(task)));
    await ask('push what is behind', async () => api.git.push(target(await taskOf('behind'))));
    await ask('push what went another way', async () => api.git.push(target(await taskOf('diverged'))));
    await ask('pull a pull request that is not there', () => api.git.pullPullRequest(target(task)));
    await ask('a pull request for a folder', () => api.git.createPullRequest(target(task), { title: 'T', body: 'B', baseBranch: 'main', draft: false }));
    await ask('an action of no task', () => api.git.commit({ kind: 'task', taskId: 'none' }, { message: 'x', pushAfter: false }));
    await ask('an action of no terminal', () => api.git.commit({ kind: 'terminal', slot: 'none' }, { message: 'x', pushAfter: false }));

    const base = await taskOf('base');
    await ask('update from the base', () => api.tasks.updateFromBase({ taskId: base.id }));
    await ask('update once more', () => api.tasks.updateFromBase({ taskId: base.id }));
    await ask('update with changes in the way', async () => api.tasks.updateFromBase({ taskId: staged.id }));
    await ask('another base', () => api.tasks.switchBranch({ taskId: base.id, newBaseBranch: 'work/commit' }));
    await ask('against the other base', () => api.git.diffFiles({ ...inputOf({ ...base, base_branch: 'work/commit' }), scope: 'branch' }));
    await ask('a base that is not there', () => api.tasks.switchBranch({ taskId: base.id, newBaseBranch: 'nowhere' }));
    await ask('update from it', () => api.tasks.updateFromBase({ taskId: base.id }));
    await ask('a task that is not there', () => api.tasks.updateFromBase({ taskId: 'none' }));

    const comment = { file: 'src/main.ts', lines: '1-2', view: 'working', commit: null, diff: '-one\n+two', comment: 'Why "two"?\nAnd an é.' };
    await ask('a comment with no agent', () => api.tasks.sendChangesComment(task.id, comment));
    await ask('a comment about a commit', () => api.tasks.sendChangesComment(task.id, { ...comment, view: 'commit', commit: '0123456789', comment: 'Second' }));
    await ask('an empty comment', () => api.tasks.sendChangesComment(task.id, { ...comment, comment: ' ' }));
    await ask('how the window was left', () => api.tasks.setDetailViewState(task.id, { dividerRatio: 0.4, changesOpen: true, changesViewMode: 'split', changesSelectedFile: 'src/main.ts', changesScope: 'branch', changesViewedFiles: ['README.md'], changesFileTreeWidth: 222, changesHistoryHeight: 99 }));
    await ask('warm the remotes', () => api.git.prefetchRemotes(task.worktree_path));
    for (const title of ['commit', 'staged', 'hook', 'behind', 'diverged', 'base']) {
      await ask(`${title}: work state`, async () => api.git.workState(inputOf(await taskOf(title))).then(forThePage));
      await readTask(`${title}: row`, title);
    }
  }),
  read: step(async ({ api, ask, taskOf, inputOf, readTask }) => {
    for (const title of ['commit', 'staged', 'hook', 'behind', 'diverged', 'base']) {
      const task = await taskOf(title);
      await ask(`${title}: history`, () => api.git.commitGraph(inputOf(task)));
      await ask(`${title}: work state`, () => api.git.workState(inputOf(task)).then(forThePage));
      await ask(`${title}: pending`, () => api.git.checkPendingChanges({ checkPath: task.worktree_path, taskId: task.id, autoCleanup: true }));
      await readTask(`${title}: row`, title);
    }
    await ask('how a window was left', async () => inOrder((await taskOf('commit')).detail_view_state));
  }),
};

/** The pull requests that both played hosts have, by the branch they come from. */
const REQUESTS = [
  { number: 11, title: 'failing', build: 'failed' },
  { number: 12, title: 'conflict', conflicted: true },
  { number: 13, title: 'merged', state: 'merged' },
  { number: 14, title: 'draft', draft: true },
  { number: 15, title: 'twice', state: 'closed' },
  { number: 16, title: 'twice', build: 'running' },
  { number: 17, title: 'fork', isFork: true },
  { number: 18, title: 'ready', build: 'success' },
];
const HOST_TASKS = ['created', 'refused', 'failing', 'conflict', 'merged', 'draft', 'twice', 'fork', 'ready', 'none', 'broken'];

/** What both hosts are asked for. Only the sign-in and the address of a pull request differ. */
const hostSection = (name, host) => ({
  name,
  start: (places) => startHost(places, host),
  write: step(`async ({ makeTasks }) => makeTasks(${JSON.stringify(HOST_TASKS)})`),
  between: (places) => {
    const folders = worktreesOf(places);
    gitIn(places.home, places.project)('remote', 'add', 'origin', `${places.server}${host.gitPath}`);
    for (const [place, title] of HOST_TASKS.entries()) {
      write(folders[title], `${title}.txt`, `${title}\n`);
      const git = gitIn(places.home, folders[title], place);
      git('add', '.');
      git('commit', '-m', `Work of ${title}`);
      if (['created', 'refused'].includes(title)) continue;
      // Into the host's folder, since its server is this program, which waits for Git here.
      git('push', path.join(places.home, 'hosts', host.gitPath), `work/${title}`);
      git('update-ref', `refs/remotes/origin/work/${title}`, 'HEAD');
    }
  },
  mend: `async (given) => (${step(async ({ api, ask, places, taskOf, inputOf, target, readTask, connect, requestUrl }) => {
    const created = await taskOf('created');
    const state = (when, one = created) => ask(`work state, ${when}`, () => api.git.workState(inputOf(one)).then(forThePage));
    const pull = (title, draft = false) => ({ title, body: 'The body\n\n- with "quotes" and an é', baseBranch: 'main', draft });
    const heard = new Set();
    api.tasks.onPrLinkChanged((...values) => heard.add(JSON.stringify(values)));
    await state('signed out');
    await ask('look signed out', () => api.tasks.resolvePr(created.id));
    await ask('create signed out', () => api.git.createPullRequest(target(created), pull('T')));
    await ask('which sign-ins are missing', () => api.git.prSignInsMissing([requestUrl(11), 'https://github.com/a/b/pull/1', 'not an address']));
    // Refused in both, it would leave nothing to compare after it.
    if (await ask('sign in', () => connect(api, places)) === null) throw new Error('nobody could sign in');
    await ask('which are missing now', () => api.git.prSignInsMissing([requestUrl(11)]));
    await state('signed in');
    await ask('publish', () => api.git.push(target(created)));
    await ask('create', () => api.git.createPullRequest(target(created), pull('A new one')));
    await readTask('just created: row', 'created');
    await ask('create it again', () => api.git.createPullRequest(target(created), pull('A new one')));
    const refused = await taskOf('refused');
    await ask('publish the refused one', () => api.git.push(target(refused)));
    await ask('a create that the host refuses', () => api.git.createPullRequest(target(refused), pull('Refused', true)));
    for (const title of ['failing', 'conflict', 'merged', 'draft', 'twice', 'fork', 'ready', 'none', 'broken', 'created']) {
      const task = await taskOf(title);
      // The app looks for one by itself too, such as after a push, and may have found this one a moment before.
      await ask(`${title}: look for it`, async () => {
        const found = await api.tasks.resolvePr(task.id);
        return { ...found, reason: /^(linked|unchanged)$/.test(found.reason) ? 'linked, now or before' : found.reason };
      });
      await readTask(`${title}: row`, title);
      await ask(`${title}: checks`, () => api.tasks.listPrChecks(task.id));
      await state(title, await taskOf(title));
    }
    await ask('send the checks', async () => api.tasks.sendPrChecks((await taskOf('failing')).id));
    await ask('send checks that are fine', async () => api.tasks.sendPrChecks((await taskOf('ready')).id));
    await ask('bring in the newer head of the fork', async () => api.git.pullPullRequest(target(await taskOf('fork'))));
    await ask('link one by its address', async () => api.tasks.update({ id: (await taskOf('none')).id, pr_url: requestUrl(18), pr_number: 18 }));
    await ask('look at the linked one', async () => api.tasks.resolvePr((await taskOf('none')).id));
    await readTask('linked: row', 'none');
    await ask('a changed link was told', async () => [...heard]);
  })})({ ...given, connect: ${host.connect}, requestUrl: (${host.requestUrl})(given.places) })`,
  read: step(async ({ api, ask, taskOf, inputOf, readTask }) => {
    for (const title of ['created', 'refused', 'failing', 'conflict', 'merged', 'draft', 'twice', 'fork', 'ready', 'none', 'broken']) {
      const task = await taskOf(title);
      await readTask(`${title}: row`, title);
      await ask(`${title}: history`, () => api.git.commitGraph(inputOf(task)));
      await ask(`${title}: pending`, () => api.git.checkPendingChanges({ checkPath: task.worktree_path, taskId: task.id, autoCleanup: true, prNumber: task.pr_number, prState: task.pr_state, prUrl: task.pr_url }));
    }
  }),
});

const gitlab = hostSection('gitlab', {
  gitPath: '/acme/web.git',
  forkPath: '/someone/web.git',
  connect: (api, places) => api.backlog.gitlab.connectToken({ site: places.server, token: 'made-up-token' }),
  requestUrl: (places) => (number) => `${places.server}/acme/web/-/merge_requests/${number}`,
  answer: (url, method, body, host) => {
    const project = '/api/v4/projects/acme%2Fweb';
    const request = (one) => ({
      iid: one.number, state: one.state === 'closed' || one.state === 'merged' ? one.state : 'opened', draft: !!one.draft, title: one.title,
      source_branch: `work/${one.title}`, target_branch: 'main', source_project_id: one.isFork ? 9 : 7, target_project_id: 7,
      web_url: `${host.address}/acme/web/-/merge_requests/${one.number}`, updated_at: `2026-11-20T11:${one.number}:00.000Z`,
      sha: host.head(one), merge_commit_sha: one.state === 'merged' ? 'c'.repeat(40) : null, allow_collaboration: true,
      detailed_merge_status: one.conflicted ? 'conflict' : one.draft ? 'draft_status' : one.build === 'running' ? 'ci_still_running' : one.state ? 'not_open' : 'mergeable',
      has_conflicts: !!one.conflicted,
      head_pipeline: one.build ? { id: 100 + one.number, status: one.build, web_url: `${host.address}/acme/web/-/pipelines/${100 + one.number}` } : null,
    });
    const { pathname } = url;
    if (pathname === '/api/v4/user') return [200, { id: 1, username: 'dev', name: 'Dev' }];
    if (pathname === '/api/v4/personal_access_tokens/self') return [200, { id: 1, scopes: ['api'] }];
    if (pathname === project) return [200, { id: 7, path_with_namespace: 'acme/web' }];
    if (pathname === '/api/v4/projects/9') return [200, { id: 9, path_with_namespace: 'someone/web', permissions: { project_access: null, group_access: null } }];
    if (pathname === `${project}/merge_requests` && method === 'POST') {
      if (body.source_branch !== 'work/created') return [409, { message: ['Another open merge request already exists for this source branch: !5'] }];
      const made = host.make('created');
      return [201, request(made)];
    }
    if (pathname === `${project}/merge_requests`) {
      const branch = url.searchParams.get('source_branch');
      if (branch === 'work/broken') return [502, { message: 'Bad gateway' }];
      return [200, host.requests.filter((one) => `work/${one.title}` === branch).map(request)];
    }
    const [, number] = /\/merge_requests\/(\d+)$/.exec(pathname) ?? [];
    const found = host.requests.find((one) => one.number === Number(number));
    if (found) return [200, request(found)];
    if (/\/pipelines\/111\/jobs$/.test(pathname)) {
      const job = (id, name, status, more = {}) => ({ id, name, stage: 'test', status, web_url: `${host.address}/acme/web/-/jobs/${id}`, allow_failure: false, ...more });
      return [200, [job(1, 'lint', 'success'), job(2, 'unit', 'failed'), job(3, 'may fail', 'failed', { allow_failure: true }), job(4, 'by hand', 'manual'), job(5, 'later', 'created')]];
    }
    if (/\/pipelines\/\d+\/(jobs|bridges)$/.test(pathname)) return [200, []];
    if (/\/jobs\/2\/trace$/.test(pathname)) return [200, 'section_start:1:run\r\u001b[0Krunning\n\u001b[31mexpected 1, got 2\u001b[0m\nerror: exit 1\n'];
    if (/\/repository\/commits\/[0-9a-f]+\/merge_requests$/.test(pathname)) return [200, []];
    return [404, { message: '404 Not Found' }];
  },
});

const bitbucket = hostSection('bitbucket', {
  gitPath: '/scm/web/app.git',
  forkPath: '/scm/~someone/app.git',
  connect: (api, places) => api.backlog.bitbucket.connectToken({ site: places.server, token: 'made-up-token' }),
  requestUrl: (places) => (number) => `${places.server}/projects/WEB/repos/app/pull-requests/${number}`,
  answer: (url, method, body, host) => {
    const repository = '/rest/api/1.0/projects/web/repos/app';
    const states = { merged: 'MERGED', closed: 'DECLINED' };
    const request = (one) => ({
      id: one.number, title: one.title, state: states[one.state] ?? 'OPEN', draft: !!one.draft, updatedDate: 1795000000000 + one.number * 1000,
      fromRef: { id: `refs/heads/work/${one.title}`, displayId: `work/${one.title}`, latestCommit: host.head(one), repository: { slug: 'app', project: { key: one.isFork ? '~someone' : 'WEB' } } },
      toRef: { id: 'refs/heads/main', displayId: 'main', latestCommit: 'b'.repeat(40), repository: { slug: 'app', project: { key: 'WEB' } } },
      links: { self: [{ href: `${host.address}/projects/WEB/repos/app/pull-requests/${one.number}` }] },
      properties: one.state === 'merged' ? { mergeCommit: { id: 'c'.repeat(40) } } : {},
    });
    const pathname = url.pathname.replace('/projects/WEB/', '/projects/web/');
    const byHead = (sha) => host.requests.find((one) => host.head(one) === sha);
    if (pathname === '/rest/api/1.0/application-properties') return [200, { version: '8.19.0', buildNumber: '1', displayName: 'Bitbucket' }];
    if (pathname === '/rest/api/1.0/inbox/pull-requests/count') return [200, { count: 0 }];
    if (pathname === repository) return [200, { slug: 'app', name: 'app', project: { key: 'WEB' } }];
    if (pathname === `${repository}/pull-requests` && method === 'POST') {
      if (body.fromRef?.id !== 'refs/heads/work/created') return [409, { errors: [{ message: 'Only one pull request may be open for a given source and target branch' }] }];
      return [201, request(host.make('created'))];
    }
    if (pathname === `${repository}/pull-requests`) {
      const branch = url.searchParams.get('at');
      if (branch === 'refs/heads/work/broken') return [502, { errors: [{ message: 'Bad gateway' }] }];
      const values = host.requests.filter((one) => `refs/heads/work/${one.title}` === branch).map(request);
      return [200, { values, size: values.length, isLastPage: true, limit: 100, start: 0 }];
    }
    const [, number, part] = /\/pull-requests\/(\d+)(\/merge)?$/.exec(pathname) ?? [];
    const found = host.requests.find((one) => one.number === Number(number));
    if (found && part) return [200, { canMerge: !found.conflicted && found.build !== 'running' && !found.draft, conflicted: !!found.conflicted, vetoes: [] }];
    if (found) return [200, request(found)];
    const [, statsOf] = /\/rest\/build-status\/1\.0\/commits\/stats\/(.+)$/.exec(pathname) ?? [];
    if (statsOf) {
      const build = byHead(statsOf)?.build;
      return [200, { successful: build === 'success' ? 1 : 0, failed: build === 'failed' ? 1 : 0, inProgress: build === 'running' ? 1 : 0, cancelled: 0 }];
    }
    const [, buildsOf] = /\/rest\/build-status\/1\.0\/commits\/([^/]+)$/.exec(pathname) ?? [];
    if (buildsOf) {
      const values = byHead(buildsOf)?.build === 'failed'
        ? [{ key: 'lint', name: 'Lint', state: 'SUCCESSFUL', url: `${host.address}/ci/1` }, { key: 'unit', name: null, state: 'FAILED', url: `${host.address}/ci/2` }, { key: 'slow', name: 'Slow', state: 'INPROGRESS', url: null }]
        : [];
      return [200, { values, size: values.length, isLastPage: true }];
    }
    if (/\/commits\/[0-9a-f]+\/pull-requests$/.test(pathname)) return [200, { values: [], size: 0, isLastPage: true }];
    return [404, { errors: [{ message: 'Not found' }] }];
  },
});

/** GitHub and Azure DevOps, with neither `gh` nor `az` on this path, and a proxy that nothing answers. */
const otherHosts = {
  name: 'other-hosts',
  write: step(async ({ makeTasks }) => makeTasks(['one'])),
  between: (places) => {
    const git = gitIn(places.home, places.project);
    git('config', 'http.proxy', 'http://127.0.0.1:9');
    git('remote', 'add', 'origin', 'https://github.com/acme/web.git');
    const { one } = worktreesOf(places);
    write(one, 'one.txt', '1\n');
    gitIn(places.home, one)('add', '.');
    gitIn(places.home, one, 1)('commit', '-m', 'One');
  },
  mend: step(async ({ api, ask, places, taskOf, inputOf, target, readTask }) => {
    const task = await taskOf('one');
    for (const [host, url] of [['github', 'https://github.com/acme/web/pull/7'], ['azure', 'https://dev.azure.com/acme/web/_git/web/pullrequest/7'], ['nobody', 'https://example.invalid/pull/7']]) {
      await ask(`${host}: link`, () => api.tasks.update({ id: task.id, pr_url: url, pr_number: 7 }));
      await ask(`${host}: look`, () => api.tasks.resolvePr(task.id));
      await ask(`${host}: checks`, () => api.tasks.listPrChecks(task.id));
      await ask(`${host}: send the checks`, () => api.tasks.sendPrChecks(task.id));
      await ask(`${host}: sign-in`, () => api.git.prSignInsMissing([url]));
      await readTask(`${host}: row`, 'one');
    }
    const ofProject = (when) => ask(`settings of the project, ${when}`, () => api.config.getProjectOverridesByPath(places.project));
    await ofProject('before');
    await ask('set them by the folder', () => api.config.setProjectOverridesByPath(places.project, { git: { defaultBaseBranch: 'main', worktreesEnabled: true, autoCleanup: false } }));
    await ofProject('after');
    await ask('set them for a folder that is no project', () => api.config.setProjectOverridesByPath(places.plain, { git: { autoCleanup: false } }));
    await ask('unlink', () => api.tasks.update({ id: task.id, pr_url: null, pr_number: null }));
    await ask('look for one', () => api.tasks.resolvePr(task.id));
    await ask('create', () => api.git.createPullRequest(target(task), { title: 'T', body: 'B', baseBranch: 'main', draft: false }));
    await ask('work state', () => api.git.workState(inputOf(task)).then(forThePage));
    await ask('history', () => api.git.commitGraph(inputOf(task)));
  }),
  read: step(async ({ readTask }) => readTask('row', 'one')),
};

const SESSIONS = {
  long: { id: '5e551011-0000-4000-8000-000000000001', agent: 'a6e47000-0000-4000-8000-000000000001', title: 'talk', started: '2026-11-20T10:00:00.000Z', type: 'claude_agent' },
  short: { id: '5e551011-0000-4000-8000-000000000002', agent: 'a6e47000-0000-4000-8000-000000000002', title: 'talk', started: '2026-11-20T18:00:00.000Z', type: 'claude_agent' },
  codex: { id: '5e551011-0000-4000-8000-000000000003', agent: 'a6e47000-0000-4000-8000-000000000003', title: 'other', started: '2026-11-20T19:00:00.000Z', type: 'codex_agent' },
  lost: { id: '5e551011-0000-4000-8000-000000000004', agent: 'a6e47000-0000-4000-8000-000000000004', title: 'lost', started: '2026-11-20T20:00:00.000Z', type: 'claude_agent' },
};

/** A made-up conversation of Claude, with every kind of turn. The 2,000 newest are read from it, the rest from the archive. */
function longConversation() {
  const lines = [];
  const at = (turn) => new Date(Date.UTC(2026, 10, 20, 10, 0, 0) + turn * 20_000).toISOString();
  const model = 'claude-opus-4-8';
  const say = (type, turn, message, more = {}) => lines.push(JSON.stringify({ type, uuid: `turn-${turn}`, timestamp: at(turn), message: { role: type, ...(type === 'assistant' ? { model } : {}), ...message }, ...more }));
  for (let turn = 0; turn < 3000; turn += 6) {
    say('user', turn, { content: turn === 300 ? 'Where is the zeppelin parked?' : `Question ${turn}: please change **file ${turn}**.\n\nAnd say why.` });
    say('assistant', turn + 1, { content: [{ type: 'thinking', thinking: `I think about ${turn}.`, signature: 's' }] });
    say('assistant', turn + 2, { content: [{ type: 'text', text: `Answer ${turn}.\n\n\`\`\`ts\nconst value = ${turn};\n\`\`\`\n\n| a | b |\n|---|---|\n| 1 | 2 |` }] });
    say('assistant', turn + 3, { content: [{ type: 'tool_use', id: `tool-${turn}`, name: turn % 12 === 0 ? 'Edit' : 'Bash', input: turn % 12 === 0 ? { file_path: `src/${turn}.ts`, old_string: 'one\ntwo', new_string: 'one\n2' } : { command: `echo ${turn}`, description: 'Say it' } }] });
    say('user', turn + 4, { content: [{ type: 'tool_result', tool_use_id: `tool-${turn}`, content: `done ${turn}`, is_error: turn % 18 === 0 }] });
    say('assistant', turn + 5, { content: [{ type: 'text', text: `That was ${turn}.` }] });
  }
  return lines.join('\n').concat('\n');
}

const conversations = {
  name: 'conversations',
  write: step(async ({ makeTasks }) => makeTasks(['talk', 'other', 'lost', 'silent'])),
  between: (places) => {
    const { data, user } = homeFolders(places.home);
    const [file] = fs.readdirSync(path.join(data, 'projects')).filter((name) => name.endsWith('.db')).filter((name) => {
      const database = new DatabaseSync(path.join(data, 'projects', name), { readOnly: true });
      const { count } = database.prepare('SELECT count(*) AS count FROM tasks').get();
      database.close();
      return count > 0;
    });
    const database = new DatabaseSync(path.join(data, 'projects', file));
    const taskOf = (title) => database.prepare('SELECT id, worktree_path FROM tasks WHERE title = ?').get(title);
    const add = database.prepare(`INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, permission_mode, prompt, status, exit_code, started_at, exited_at, transcript_path)
      VALUES (?, ?, ?, ?, ?, ?, 'default', ?, 'exited', 0, ?, ?, ?)`);
    for (const [name, session] of Object.entries(SESSIONS)) {
      const task = taskOf(session.title);
      const claude = path.join(user, '.claude', 'projects', task.worktree_path.replace(/[^a-zA-Z0-9]/g, '-'), `${session.agent}.jsonl`);
      const codex = path.join(user, '.codex', 'sessions', '2026', '11', '20', `rollout-2026-11-20T19-00-00-${session.agent}.jsonl`);
      const transcript = session.type === 'codex_agent' ? codex : claude;
      const fixtures = path.join(import.meta.dirname, '..', '..', '..', 'tests', 'fixtures');
      const content = { long: longConversation, short: () => fs.readFileSync(path.join(fixtures, 'claude-real-session.jsonl')), codex: () => fs.readFileSync(path.join(fixtures, 'codex-real-rollout.jsonl')) }[name];
      if (content) {
        // The port looks for an agent's files in a home of its own, inside its data folder.
        for (const home of [user, path.join(data, 'home')]) {
          const file = path.join(home, path.relative(user, transcript));
          write(path.dirname(file), path.basename(file), content());
        }
      }
      const ended = new Date(Date.parse(session.started) + 3_600_000).toISOString();
      add.run(session.id, task.id, session.type, session.agent, 'agent', task.worktree_path, `Work on ${session.title}`, session.started, ended, transcript);
    }
    database.prepare("INSERT INTO handoffs (id, task_id, from_session_id, to_session_id, from_agent, to_agent, trigger, created_at) VALUES (?, ?, ?, ?, 'claude', 'codex', 'column_transition', ?)")
      .run('4a4d0ff0-0000-4000-8000-000000000001', taskOf('talk').id, SESSIONS.long.id, SESSIONS.short.id, '2026-11-20T17:59:00.000Z');
    database.close();
  },
  read: `async (given) => (${step(async ({ api, ask, taskOf, sessions }) => {
    for (const title of ['talk', 'other', 'lost', 'silent']) {
      const task = await taskOf(title);
      await ask(`${title}: sessions`, () => api.transcripts.listSessions(task.id));
      await ask(`${title}: handoffs`, () => api.handoffs.list(task.id));
    }
    const whole = {};
    for (const [name, { id }] of Object.entries(sessions)) {
      whole[name] = await ask(`${name}: read it`, () => api.transcripts.get({ sessionId: id }));
      await ask(`${name}: nothing new`, () => api.transcripts.get({ sessionId: id, knownRevision: whole[name]?.revision }));
      await ask(`${name}: how it lies in time`, () => api.transcripts.timeline({ conversationId: sessions[name].agent }));
    }
    await ask('one that is not there', () => api.transcripts.get({ sessionId: 'none' }));
    const conversationId = sessions.long.agent;
    const { totalPosition } = whole.long?.conversations?.find((one) => one.conversationId === conversationId) ?? { totalPosition: 0 };
    const page = await ask('the page around the middle', () => api.transcripts.page({ conversationId, direction: 'around', position: Math.floor(totalPosition / 2) }));
    for (const direction of ['before', 'after']) {
      let cursor = direction === 'before' ? page?.startCursor : page?.endCursor;
      for (let turn = 1; turn <= 3 && cursor; turn += 1) {
        const next = await ask(`page ${turn} ${direction} it`, () => api.transcripts.page({ conversationId, direction, cursor, sourceToken: page.sourceToken }));
        cursor = direction === 'before' ? next?.startCursor : next?.endCursor;
      }
    }
    await ask('a page of nothing', () => api.transcripts.page({ conversationId: 'none', direction: 'around', position: 0 }));
    await ask('a page with a bad mark', () => api.transcripts.page({ conversationId, direction: 'before', cursor: 'nonsense' }));
    for (const turnUuid of ['turn-300', 'turn-2999', 'no-such-turn']) await ask(`where is ${turnUuid}`, () => api.transcripts.locate({ sessionId: conversationId, turnUuid }));
    const project = await api.projects.getCurrent();
    const search = (query, more = {}) => api.search.everything({ query, scope: 'current', currentProjectId: project.id, ...more });
    // The index is written some seconds after the start.
    let isFound = false;
    for (let turn = 0; turn < 60 && !isFound; turn += 1) {
      isFound = (await search('zeppelin')).length > 0;
      if (!isFound) await new Promise((resolve) => setTimeout(resolve, 1000));
    }
    if (!isFound) throw new Error('the index never had the words');
    for (const query of ['zeppelin', 'zeppelin parked', 'Answer 1200', 'talk', 'nothing-of-this-kind', '"', '']) await ask(`search ${query || 'for nothing'}`, () => search(query));
    await ask('search every project', () => search('zeppelin', { scope: 'all' }));
    await ask('a page after the pages were read from another file', () => api.transcripts.page({ conversationId, direction: 'before', cursor: page?.startCursor, sourceToken: 'another' }));
  })})({ ...given, sessions: ${JSON.stringify(SESSIONS)} })`,
};

export const TASK_WINDOW_SECTIONS = [changes, gitActions, gitlab, bitbucket, otherHosts, conversations];

/**
 * A host of pull requests on 127.0.0.1. Its repository and the fork are bare folders of this home, which `git
 * http-backend` serves. `asked` keeps every question in its order, but Git's own.
 */
function startHost(places, host) {
  const hosts = path.join(places.home, 'hosts');
  const made = [];
  for (const address of [host.gitPath, host.forkPath]) {
    const folder = path.join(hosts, address);
    fs.mkdirSync(path.dirname(folder), { recursive: true });
    gitIn(places.home, hosts)('clone', '--bare', places.project, folder);
    gitIn(places.home, folder)('config', 'http.receivepack', 'true');
  }
  // The fork has one commit more than the worktree will have.
  const fork = path.join(places.home, 'fork-work');
  gitIn(places.home, places.home)('clone', path.join(hosts, host.forkPath), fork);
  const git = gitIn(places.home, fork, 30);
  git('checkout', '-b', 'work/fork');
  write(fork, 'from the fork.txt', 'fork\n');
  git('add', '.');
  git('-c', 'user.name=someone', '-c', 'user.email=someone@example.invalid', 'commit', '-m', 'From the fork');
  git('push', 'origin', 'work/fork');

  const headOf = (address, title) => {
    try {
      return gitIn(places.home, path.join(hosts, address))('rev-parse', '--verify', `refs/heads/work/${title}`).trim();
    } catch {
      return 'a'.repeat(40);
    }
  };
  const asked = [];
  const server = http.createServer((request, response) => {
    const url = new URL(request.url, 'http://host.invalid');
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => {
      const bytes = Buffer.concat(chunks);
      if (/\.git\/(info\/refs|git-upload-pack|git-receive-pack)$/.test(url.pathname)) return serveGit(places.home, hosts, request, url, bytes, response);
      const { authorization = null } = request.headers;
      const body = bytes.length > 0 ? JSON.parse(bytes.toString('utf8')) : null;
      asked.push({ method: request.method, address: request.url, authorization, body });
      const isOpen = url.pathname === '/rest/api/1.0/application-properties';
      const [status, answer] = !isOpen && authorization !== 'Bearer made-up-token'
        ? [401, { message: '401 Unauthorized' }]
        : host.answer(url, request.method, body, {
          address: `http://127.0.0.1:${server.address().port}`,
          requests: [...REQUESTS, ...made],
          head: (one) => headOf(one.isFork ? host.forkPath : host.gitPath, one.title),
          make: (title) => {
            const one = made.find((other) => other.title === title) ?? { number: 21, title };
            if (!made.includes(one)) made.push(one);
            return one;
          },
        });
      response.writeHead(status, { 'content-type': typeof answer === 'string' ? 'text/plain' : 'application/json', 'x-next-page': '', 'x-ausername': 'dev' });
      response.end(typeof answer === 'string' ? answer : JSON.stringify(answer));
    });
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve({
      port: server.address().port,
      asked,
      close: () => { server.closeAllConnections(); server.close(); },
    }));
  });
}

/** One request of Git, answered by Git's own program for that, which speaks CGI. */
function serveGit(home, hosts, request, url, body, response) {
  const child = spawn('git', ['http-backend'], {
    env: {
      ...buildEnvironment(home),
      GIT_PROJECT_ROOT: hosts,
      GIT_HTTP_EXPORT_ALL: '1',
      PATH_INFO: decodeURIComponent(url.pathname),
      QUERY_STRING: url.search.slice(1),
      REQUEST_METHOD: request.method,
      REMOTE_ADDR: '127.0.0.1',
      CONTENT_TYPE: request.headers['content-type'] ?? '',
      CONTENT_LENGTH: String(body.length),
      HTTP_CONTENT_ENCODING: request.headers['content-encoding'] ?? '',
      GIT_PROTOCOL: request.headers['git-protocol'] ?? '',
    },
    stdio: ['pipe', 'pipe', 'ignore'],
  });
  const chunks = [];
  child.stdout.on('data', (chunk) => chunks.push(chunk));
  child.on('close', () => {
    const answer = Buffer.concat(chunks);
    const end = answer.indexOf('\r\n\r\n');
    const headers = Object.fromEntries(answer.subarray(0, Math.max(end, 0)).toString('utf8').split('\r\n').filter(Boolean).map((line) => [line.slice(0, line.indexOf(':')), line.slice(line.indexOf(':') + 1).trim()]));
    const { Status: status = '200', ...others } = headers;
    response.writeHead(Number.parseInt(status, 10), others);
    response.end(answer.subarray(end + 4));
  });
  child.stdin.on('error', () => {});
  child.stdin.end(body);
}
