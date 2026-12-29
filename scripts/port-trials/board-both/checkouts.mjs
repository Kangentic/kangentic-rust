/**
 * What board-both.mjs asks of worktrees: which files are copied and linked into one, where its branch starts, what is
 * refused, and what is left after it goes. Each step gives the names and the contents that stand in the worktrees.
 */
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';

/** Both runs make the same commit, so its id has to be the same too. */
const DAY = '2026-01-02T00:00:00Z';
/** With none of this computer's own Git settings. */
const git = (run, at, ...words) => execFileSync('git', ['-C', at, ...words], {
  encoding: 'utf8', windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'], env: { ...run.environment, GIT_AUTHOR_DATE: DAY, GIT_COMMITTER_DATE: DAY },
}).trim();

/** Files with their contents, and links with the folder they lead to. Nothing behind a link is read. */
function inside(root, project) {
  const found = [];
  const walk = (folder, name) => {
    for (const entry of fs.readdirSync(folder).sort()) {
      const at = path.join(folder, entry);
      const shown = name ? `${name}/${entry}` : entry;
      const kind = fs.lstatSync(at);
      if (kind.isSymbolicLink()) found.push(`${shown} -> ${path.relative(project, fs.realpathSync(at)).replaceAll('\\', '/')}`);
      else if (kind.isDirectory()) walk(at, shown);
      else if (entry !== '.git') found.push(`${shown}: ${fs.readFileSync(at, 'utf8')}`);
    }
  };
  walk(root, '');
  return found;
}

/** Each worktree by its branch: its commit, what Git says of it, the settings it has of its own, and what stands in it. */
function checkouts(run) {
  const root = path.join(run.project, '.kangentic', 'worktrees');
  if (!fs.existsSync(root)) return {};
  return Object.fromEntries(fs.readdirSync(root).sort().map((folder) => {
    const at = path.join(root, folder);
    const own = path.join(git(run, at, 'rev-parse', '--absolute-git-dir'), 'config.worktree');
    return [folder, {
      branch: git(run, at, 'branch', '--show-current'),
      commit: git(run, at, 'rev-parse', 'HEAD'),
      status: git(run, at, 'status', '--porcelain'),
      settings: fs.existsSync(own) ? fs.readFileSync(own, 'utf8').split(/\r?\n/).map((line) => line.trim()).filter(Boolean).sort() : [],
      files: inside(at, run.project),
    }];
  }));
}

/** Runs in the page: a task in Executing that gets a worktree, or the words of the refusal. */
async function make({ title, base, branch }) {
  const api = window.electronAPI;
  const lane = (await api.swimlanes.list()).find(({ name }) => name === 'Executing').id;
  try {
    const task = await api.tasks.create({ title, description: '', swimlane_id: lane, useWorktree: false, ...(branch ? { customBranchName: branch } : {}) });
    await api.tasks.switchBranch({ taskId: task.id, newBaseBranch: base, enableWorktree: true });
    return 'made';
  } catch (error) {
    return error.message;
  }
}

const makes = (title, base, branch) => async (hand, run) => {
  const said = await hand.page.evaluate(make, { title, base, branch });
  await sleep(1500);
  return { answers: { said, checkouts: checkouts(run) } };
};
const asks = (work, wait = 3000) => async (hand, run) => {
  const said = await hand.page.evaluate(work);
  await sleep(wait);
  return { answers: { said: said ?? null, checkouts: checkouts(run) } };
};

/** Runs in the page: `kind` for each task with one of these titles. */
const each = (titles, work) => new Function(`return (async () => {
  const api = window.electronAPI;
  const lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
  const said = [];
  for (const title of ${JSON.stringify(titles)}) {
    const task = (await api.tasks.list()).find((one) => one.title === title);
    try { said.push((await (${work})(api, task, lanes)) ?? null); } catch (error) { said.push(error.message); }
  }
  return said.map((one) => (one && one.title ? one.title : one));
})()`);

export const CHECKOUTS = [
  ['files to copy, folders to link', async (hand, run) => {
    const write = (name, text) => {
      fs.mkdirSync(path.dirname(path.join(run.project, name)), { recursive: true });
      fs.writeFileSync(path.join(run.project, name), text);
    };
    write('.gitignore', 'node_modules/\ncache/\n*.env\nsecrets/\n');
    write('.claude/commands/say.md', 'Say it\n');
    write('.claude/settings.json', '{}\n');
    write(`${'long-name-'.repeat(12)}/${'and-another-'.repeat(8)}.txt`, 'deep\n');
    git(run, run.project, 'config', 'core.longpaths', 'true');
    git(run, run.project, 'add', '.');
    git(run, run.project, '-c', 'user.name=board-both', '-c', 'user.email=board-both@example.invalid', '-c', 'commit.gpgsign=false', 'commit', '-q', '-m', 'more files');
    write('one.env', 'ONE=1\n');
    write('src/two.env', 'TWO=2\n');
    write('secrets/deep/three.txt', '3\n');
    write('node_modules/thing/index.js', 'module.exports = 1;\n');
    write('cache/kept.bin', 'kept\n');
    write('not-asked-for.log', 'x\n');
    await run.giveBridge();
    await hand.page.evaluate(async () => {
      const git = { copyFiles: ['one.env', 'src/*.env', 'secrets/**', '../outside.txt', 'none.txt'], linkNodeModules: true, linkFolders: ['cache', 'not-there'] };
      await window.electronAPI.config.setProjectOverrides({ git });
    });
    await sleep(1500);
  }],
  ['from the default branch', makes('From main', 'main')],
  ['from another branch', makes('From feature', 'feature')],
  ['from a tag', makes('From a tag', 'v1')],
  ['with a branch name of its own', makes('Named by hand', 'main', 'mine/by-hand')],
  ['the same branch name once more', makes('Named by hand too', 'main', 'mine/by-hand')],
  ['the same title once more', makes('From main', 'main')],
  ['from what is not there', makes('From nowhere', 'nowhere')],
  ['work in two of them', async (hand, run) => {
    const root = path.join(run.project, '.kangentic', 'worktrees');
    const [first, second] = fs.readdirSync(root).sort();
    fs.writeFileSync(path.join(root, first, 'src', 'one.ts'), 'export const one = 11;\n');
    fs.writeFileSync(path.join(root, second, 'new.txt'), 'new\n');
    return { answers: { checkouts: checkouts(run) } };
  }],
  ['one deleted, one back to To Do, one finished', async (hand, run) => {
    const work = 'async (api, task, lanes) => task.title === "From feature" ? api.tasks.delete(task.id) : api.tasks.move({ taskId: task.id, targetSwimlaneId: task.title === "From a tag" ? lanes["To Do"] : lanes.Done, targetPosition: 0 })';
    const found = await asks(each(['From feature', 'From a tag', 'Named by hand'], work), 6000)(hand, run);
    // What the links led to has to be there still.
    found.answers.kept = ['node_modules/thing/index.js', 'cache/kept.bin'].filter((name) => fs.existsSync(path.join(run.project, name)));
    return found;
  }],
  ['the finished one restored', asks(async () => {
    const api = window.electronAPI;
    const lane = (await api.swimlanes.list()).find(({ name }) => name === 'Testing').id;
    const [task] = await api.tasks.listArchived();
    await api.tasks.unarchive({ id: task.id, targetSwimlaneId: lane });
  }, 5000)],
];
