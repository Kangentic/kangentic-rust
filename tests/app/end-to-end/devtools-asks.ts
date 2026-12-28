/**
 * What the two `devtools-*` specs of this folder share: an app that has the tools for developers on, and a question to
 * its inspection server. Each answer is kept beside the results of the run, so the two programs can be compared.
 */
import fs from 'node:fs';
import path from 'node:path';
import { cleanupTestDataDir, getTestDataDir } from './helpers';

/** What `/info` and the lockfile name. */
export interface Lockfile {
  pid: number;
  port: number;
}

export interface Answer {
  route: string;
  status: number;
  milliseconds: number;
  body: unknown;
}

/** True for a build of the original without the tools. The rig builds the port with them by the same word. */
export function hasNoTools(): boolean {
  const main = path.resolve(__dirname, '..', '..', '..', '.vite', 'build', 'index.js');
  return !fs.existsSync(main) || !fs.readFileSync(main, 'utf8').includes('preview.lock');
}

/** A data folder whose settings turn the server and its unsafe questions on. */
export function dataWithTools(suite: string, more: Record<string, unknown> = {}): string {
  cleanupTestDataDir(suite);
  const folder = getTestDataDir(suite);
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, 'config.json'), JSON.stringify({
    developer: { previewInspectionServer: true, activityDebugOverlay: true, previewEvalEnabled: true },
    git: { worktreesEnabled: false },
    ...more,
  }));
  return folder;
}

export function readLockfile(project: string): Lockfile | null {
  try {
    return JSON.parse(fs.readFileSync(path.join(project, '.kangentic', 'preview.lock'), 'utf8')) as Lockfile;
  } catch {
    return null;
  }
}

/** Asks one server, and keeps what it answered. */
export class Asked {
  readonly answers: Answer[] = [];

  constructor(private readonly port: number) {}

  /** A `GET` without `body`, and a `POST` with it. `route` can have its own question mark. */
  async ask(route: string, body?: unknown): Promise<Answer> {
    const begun = performance.now();
    const response = await fetch(`http://127.0.0.1:${this.port}${route}`, body === undefined ? undefined : {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
    const text = await response.text();
    let read: unknown = text;
    try {
      read = JSON.parse(text);
    } catch {
      // A picture or a page's own text.
    }
    const answer = { route, status: response.status, milliseconds: Math.round(performance.now() - begun), body: read };
    this.answers.push(answer);
    return answer;
  }

  /** The status of each question, by the name of its route. One that failed is not hidden by a later one that did not. */
  statuses(): Record<string, number> {
    const found: Record<string, number> = {};
    for (const { route, status } of this.answers) {
      const name = route.split('?')[0];
      if ((found[name] ?? 200) === 200) found[name] = status;
    }
    return found;
  }

  keep(name: string): void {
    const folder = process.env.PORT_SPEC_OUTPUT;
    if (folder) fs.writeFileSync(path.join(folder, `${name}.json`), `${JSON.stringify(this.answers, null, 2)}\n`);
  }
}
