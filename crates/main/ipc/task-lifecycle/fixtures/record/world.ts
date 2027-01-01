// The app around the original, made of answers that each recording gives. Whatever is asked of it is written down
// under a name, and `src/tests/world.rs` has the same for the port.
import Database from 'better-sqlite3';
import { projectDbs } from '../../../../../../src/main/db/database';
import { runProjectMigrations } from '../../../../../../src/main/db/migrations';
import { handlerStepReporter } from '../../../../../../src/main/ipc/helpers/handler-step-report';
import type { IpcContext } from '../../../../../../src/main/ipc/ipc-context';
import type { Log } from '../../../../automations/fixtures/record/steps';

/** What an answer can be instead of plain data. */
type Told =
  | { $throws: string }
  /** One after the other. The last one stays. */
  | { $each: unknown[] }
  /** By the first value that is asked with. */
  | { $by: Record<string, unknown> }
  /** So many milliseconds later. */
  | { $after: number; $value?: unknown };

export interface World {
  /** The project that is open. */
  open?: { id: string | null; path: string | null };
  projects?: Array<{ id: string; name?: string; path: string }>;
  windowGone?: boolean;
  /** By project: what its new database is filled with. The database `nowhere` is always there and has no tables. */
  sql?: Record<string, string[]>;
  /** The original is one that makes a home board, which takes an id of its own. */
  hasBoards?: true;
  answers?: Record<string, unknown | Told>;
}

const isTold = (answer: unknown, kind: string): answer is Record<string, unknown> => typeof answer === 'object' && answer !== null && kind in answer;

export class Fake {
  constructor(readonly world: World, readonly log: Log) {}

  private find(answer: unknown, first: unknown): unknown {
    if (isTold(answer, '$by')) return this.find((answer.$by as Record<string, unknown>)[String(first)], first);
    if (isTold(answer, '$each')) {
      const list = answer.$each as unknown[];
      return this.find(list.length > 1 ? list.shift() : list[0], first);
    }
    return answer;
  }

  /** Writes a question down, and answers it. */
  ask(name: string, ...values: unknown[]): unknown {
    this.log([name, ...values]);
    return this.quiet(name, values[0]);
  }

  /** Answers without writing it down. */
  quiet(name: string, first?: unknown): unknown {
    const answer = structuredClone(this.find(this.world.answers?.[name], first));
    if (isTold(answer, '$throws')) throw new Error(String(answer.$throws));
    return answer;
  }

  async later(name: string, ...values: unknown[]): Promise<unknown> {
    this.log([name, ...values]);
    let answer = this.find(this.world.answers?.[name], values[0]);
    if (isTold(answer, '$after')) {
      const { $after, $value } = answer;
      await new Promise((resolve) => { setTimeout(resolve, Number($after)); });
      answer = $value;
    }
    if (isTold(answer, '$throws')) throw new Error(String(answer.$throws));
    return structuredClone(answer);
  }
}

/** The databases of a world. */
export function openDatabases(world: World): void {
  projectDbs.clear();
  projectDbs.set('nowhere', new Database(':memory:'));
  for (const [project, statements] of Object.entries(world.sql ?? {})) {
    const db = new Database(':memory:');
    db.pragma('foreign_keys = ON');
    runProjectMigrations(db);
    for (const statement of statements) db.exec(statement);
    projectDbs.set(project, db);
  }
}

/** Removes a project, which closes its database. Who still has the database hears what better-sqlite3 says then, in a
 *  plain error, because `steps.ts` takes a TypeError for a mistake of the recorder. */
export function closeDatabase(projectId: string): void {
  const refuse = () => { throw new Error('The database connection is not open'); };
  Object.assign(projectDbs.get(projectId)!, { prepare: refuse, exec: refuse, pragma: refuse, transaction: refuse });
  projectDbs.delete(projectId);
}

interface Reporter { report: (error: unknown, options?: { tags?: object; detailTags?: object }) => unknown }

export const reportsTo = (log: Log, source: string): Reporter['report'] => (error, options) => {
  log(['report', source, error instanceof Error ? error.message : String(error), options?.tags ?? {}, options?.detailTags ?? {}]);
};

/** The `IpcContext`. `sessions` and `more` are what a recording needs beside the usual parts. */
export function contextOf(fake: Fake, sessions: Record<string, unknown> = {}, more: Record<string, unknown> = {}): IpcContext {
  const { world, log } = fake;
  Object.assign(handlerStepReporter, { report: reportsTo(log, 'handler_step') });
  return {
    currentProjectId: world.open?.id ?? null,
    currentProjectPath: world.open?.path ?? null,
    projectRepo: {
      getById: (id: string) => {
        if (id === 'broken') throw new Error('The projects cannot be read');
        return world.projects?.find((project) => project.id === id);
      },
    },
    mainWindow: {
      isDestroyed: () => world.windowGone ?? false,
      webContents: { id: 1, send: (channel: string, ...values: unknown[]) => { fake.ask('send', channel, ...values); } },
    },
    sessionManager: { listSessions: () => fake.quiet('sessions') ?? [], ...sessions },
    ...more,
  } as unknown as IpcContext;
}

type Stubs = Record<string, unknown>;

/** Puts functions in the place of the original's, for every caller, and gives what puts those back. `named` reads the
 *  names of `stubs` again. The recorder's bundle has every function in one place, so an assignment reaches them all. */
export function replace(stubs: Stubs, named: () => Stubs): () => void {
  const original = named();
  const assign = (values: Stubs) => {
    for (const name of Object.keys(stubs)) {
      (globalThis as Stubs).portStub = values[name];
      eval(`${name} = globalThis.portStub`);
      if (named()[name] !== values[name]) throw new ReferenceError(`${name} is not replaced.`);
    }
  };
  assign(stubs);
  return () => assign(original);
}
