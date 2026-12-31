import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

// What the skills that talk to GitHub may tell an agent to run. An agent types their commands as they stand, so a command without
// the repository could reach the desktop repo, and one that forces a merge or a push would do it. Tier: Unit.

const SKILLS = path.resolve(__dirname, '../../.claude/skills');
const REPOSITORY = '--repo Kangentic/kangentic-rust';
const NAMES = ['pull-request', 'merge-pull-request', 'run-on-github'].filter((name) => fs.existsSync(path.join(SKILLS, name)));

const readSkill = (name: string): string => fs.readFileSync(path.join(SKILLS, name, 'SKILL.md'), 'utf8').replace(/\r\n/g, '\n');

/** The commands a text shows: each `code` and each line of a code block, on one line. */
function commandsIn(text: string): string[] {
  const blocks = [...text.matchAll(/```\w*\n([\s\S]*?)```/g)].flatMap((match) => match[1].split('\n'));
  const spans = [...text.replace(/```[\s\S]*?```/g, '').matchAll(/`([^`]+)`/g)].map((match) => match[1]);
  return [...blocks, ...spans].map((command) => command.replace(/\s+/g, ' ').trim()).filter(Boolean);
}

/** Those that act on a repository. `gh pr view` alone is the name of a command and not one to run. */
function withoutRepository(text: string): string[] {
  return commandsIn(text)
    .filter((command) => /^gh (pr|run|workflow|issue|label) [\w-]+ (?!--required$)/.test(command))
    .filter((command) => !command.includes(REPOSITORY));
}

/** What the settings refuse, or should: a merge or a push past a check, and calls that name no repository a reader can see. */
function forbidden(text: string): string[] {
  return commandsIn(text).filter((command) => (/^gh /.test(command) && / --admin\b/.test(command))
    || /^gh (api|repo|release|secret|variable|cache|workflow (enable|disable)|run delete)\b/.test(command)
    // A merge commit, and a merge that GitHub does by itself later, on a commit whose checks nobody read.
    || (/^gh pr merge\b/.test(command) && / --(merge|auto)\b/.test(command))
    || (/^git push\b/.test(command) && / (--force(?!-with-lease)|-f|--mirror|--all|--tags)\b/.test(command))
    // One of `main`, by its name or as the source branch, one that forces by a plus, and one from another checkout.
    || (/^git push\b/.test(command) && /[ :](main|refs\/heads\/main|<sourceBranch>)( |$)| \+/.test(command))
    || /^git -C \S+ push\b/.test(command));
}

describe('the skills that talk to GitHub', () => {
  it('are there', () => {
    expect(NAMES).toEqual(['pull-request', 'merge-pull-request', 'run-on-github']);
  });

  it.each(NAMES)('%s names our repository in every gh command', (name) => {
    const text = readSkill(name);
    expect(commandsIn(text).filter((command) => command.includes(REPOSITORY)).length, 'the reader finds none, so it proves nothing').toBeGreaterThan(0);
    expect(withoutRepository(text)).toEqual([]);
  });

  it.each(NAMES)('%s never names the desktop repo', (name) => {
    expect(readSkill(name)).not.toMatch(/Kangentic\/kangentic(?!-rust)\b/i);
  });

  it.each(NAMES)('%s asks for nothing that goes past a check', (name) => {
    expect(forbidden(readSkill(name))).toEqual([]);
  });

  it('scans the commits before each push', () => {
    const scan = 'cargo tools public-scan origin/<sourceBranch>..HEAD';
    // Each step that pushes has the command, or names the step that does.
    const before = (name: string, heading: string, push: string): string => {
      const text = readSkill(name);
      const step = text.slice(text.indexOf(heading));
      expect(text, heading).toContain(heading);
      expect(step, heading).toContain(push);
      return step.slice(0, step.indexOf(push));
    };
    expect(before('pull-request', '## Step 4 - Push', '`git push origin HEAD:<branch>')).toContain(scan);
    expect(before('pull-request', '5. Run Step 0 again', '`git push origin HEAD:<branch>')).toMatch(/run the scan of\s+Step 4/);
    expect(before('merge-pull-request', '- **A wrong sentence', '`git push origin HEAD:<prHead>')).toContain('scan as Step 2 item 2 says');
    expect(before('merge-pull-request', '## Step 2 - Re-verify', '`git push origin HEAD:<prHead>')).toContain(scan);
  });

  it('merges in the Merge column alone', () => {
    expect(commandsIn(readSkill('pull-request')).filter((command) => command.startsWith('gh pr merge'))).toEqual([]);
  });

  it('takes a skipped check for a green one, but not the one that a merge needs', () => {
    // On a pull request some jobs of rust-ci.yml are always skipped. Counting them as missing would merge nothing.
    const merge = readSkill('merge-pull-request').replace(/\s+/g, ' ');
    expect(merge).toContain('**Require EVERY check in the rollup to be green**');
    expect(merge).toContain('Green is SUCCESS, or SKIPPED');
    expect(merge).toContain('`Complete` itself has to read SUCCESS');
    // tests/unit/port-ci-watch.test.ts holds the same for the script that `/pull-request` waits with.
    expect(readSkill('pull-request')).toContain('node scripts/port-ci/watch.mjs pr <pr>');
  });

  it('gives no branch a name that the settings refuse', () => {
    expect(readSkill('pull-request')).toContain('It never ends in the letters `main`');
  });

  it('merges only the commit whose checks it read', () => {
    const merges = commandsIn(readSkill('merge-pull-request')).filter((command) => /^gh pr merge </.test(command));
    expect(merges.length).toBeGreaterThan(2);
    for (const command of merges) expect(command).toContain('--match-head-commit <testedHead>');
  });
});

// How many cards can work side by side depends on it: a whole check takes in every crate that uses a changed one.
describe('what a card checks on this computer', () => {
  const textOf = (file: string): string => fs.readFileSync(path.resolve(__dirname, '../..', file), 'utf8');
  const wholeChecks = (file: string): string[] => textOf(file).match(/node scripts\/port-check\.mjs[^`]*/g) ?? [];

  it.each(['AGENTS.md', '.claude/skills/code-review/SKILL.md', '.claude/skills/port-module/SKILL.md'])('%s never asks for the crates that use a changed one', (file) => {
    const calls = wholeChecks(file);
    expect(calls.length).toBeGreaterThan(0);
    for (const call of calls) expect(call).toMatch(/ --(own|short)$/);
  });

  // The pull request plays all of it a moment later.
  it('is the short steps in a review, and nothing before the push', () => {
    expect(wholeChecks('.claude/skills/code-review/SKILL.md')[0]).toMatch(/ --short$/);
    expect(wholeChecks('.claude/skills/pull-request/SKILL.md').filter((call) => / /.test(call.replace('node ', '')))).toEqual([]);
    expect(wholeChecks('kangentic.json')).toEqual([]);
  });

  it('says in one place how much an agent compiles, and the others point there', () => {
    expect(textOf('.claude/skills/port-module/SKILL.md')).toContain('## 5. Check and commit');
    for (const file of ['AGENTS.md', '.claude/skills/code-review/SKILL.md', '.claude/skills/scaffold-feature/SKILL.md']) expect(textOf(file), file).toMatch(/`port-module` \(section 5\)/);
    // Executing writes it, and a review reads it.
    for (const file of ['.claude/skills/port-module/SKILL.md', '.claude/skills/code-review/SKILL.md']) expect(textOf(file), file).toContain('`Checked here: ');
  });
});

it('fails a pull request when the scan of its commits is gone', () => {
  const workflow = fs.readFileSync(path.resolve(__dirname, '../../.github/workflows/rust-ci.yml'), 'utf8');
  expect(workflow).toMatch(/if: github\.event_name == 'pull_request'\r?\n(?: +\S.*\r?\n)+? +run: cargo tools public-scan /);
});

describe('the readers', () => {
  it('find a command without the repository, over two lines too', () => {
    expect(withoutRepository('Run `gh pr view <pr>\n  --json state`, then `gh pr checks`.')).toEqual(['gh pr view <pr> --json state']);
    expect(withoutRepository('```\ngh run view 1 --log-failed\n```')).toEqual(['gh run view 1 --log-failed']);
    expect(withoutRepository(`\`gh pr view 1 ${REPOSITORY}\``)).toEqual([]);
  });

  it('find what goes past a check', () => {
    expect(forbidden('`gh pr merge 1 --admin` `git push --force origin x` `git push origin HEAD:x --force-with-lease` `gh api user`'))
      .toEqual(['gh pr merge 1 --admin', 'git push --force origin x', 'gh api user']);
    const refused = ['gh pr merge 1 --merge', 'gh pr merge 1 --rebase --auto', 'git push origin main', 'git push origin HEAD:main', 'git push origin HEAD:refs/heads/main',
      'git push origin <sourceBranch>', 'git push origin +HEAD:x', 'git -C <projectRoot> push origin x'];
    expect(forbidden(refused.map((command) => `\`${command}\``).join(' '))).toEqual(refused);
    expect(forbidden('`git push origin HEAD:fix/main-window --force-with-lease` `git push origin --delete <branch>` `gh pr merge 1 --rebase --delete-branch`')).toEqual([]);
  });
});
