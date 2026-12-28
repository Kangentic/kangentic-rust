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
    .filter((command) => /^gh (pr|run|workflow) [\w-]+ (?!--required$)/.test(command))
    .filter((command) => !command.includes(REPOSITORY));
}

/** What the settings refuse, or should: a merge or a push past a check, and calls that name no repository a reader can see. */
function forbidden(text: string): string[] {
  return commandsIn(text).filter((command) => (/^gh /.test(command) && / --admin\b/.test(command))
    || /^gh (api|repo|release|secret|variable|cache|workflow (enable|disable)|run delete)\b/.test(command)
    || (/^git push\b/.test(command) && / (--force(?!-with-lease)|-f|--mirror|--all|--tags)\b/.test(command)));
}

describe('the skills that talk to GitHub', () => {
  it('are there', () => {
    expect(NAMES).toEqual(expect.arrayContaining(['pull-request', 'merge-pull-request']));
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
    for (const name of ['pull-request', 'merge-pull-request']) expect(readSkill(name)).toContain('node scripts/public-scan.mjs origin/<sourceBranch>..HEAD');
  });

  it('merges only the commit whose checks it read', () => {
    const merges = commandsIn(readSkill('merge-pull-request')).filter((command) => /^gh pr merge </.test(command));
    expect(merges.length).toBeGreaterThan(2);
    for (const command of merges) expect(command).toContain('--match-head-commit <testedHead>');
  });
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
  });
});
