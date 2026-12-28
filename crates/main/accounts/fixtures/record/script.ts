/**
 * What the recordings of the parts that run on their own share: a stand-in for all that is outside such a part, which
 * writes down each call and can hold one back or fail it, and a source of made-up scripts that is the same each time.
 */

/** Lets everything that is ready run. */
export async function settle(): Promise<void> {
  for (let turn = 0; turn < 12; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

export class Outside {
  told: unknown[] = [];
  private answers: Array<[number, unknown]> = [];
  private asked = 0;
  private readonly held = new Map<string, Array<() => void>>();
  private readonly failing = new Set<string>();

  hold(name: string): void {
    if (!this.held.has(name)) this.held.set(name, []);
  }

  /** Lets the first call that is held back go on. */
  release(name: string): void {
    this.held.get(name)?.shift()?.();
  }

  /** Lets all go on that is held back, and holds nothing back any more. */
  releaseAll(): void {
    const waiting = [...this.held.values()].flat();
    this.held.clear();
    for (const go of waiting) go();
  }

  /** The next call of this name fails. */
  fail(name: string): void {
    this.failing.add(name);
  }

  /** Fails when the call of this name was to fail. */
  check(name: string): void {
    if (this.failing.delete(name)) throw new Error(`${name} failed`);
  }

  now<Answer>(name: string, values: unknown[], answer: () => Answer): Answer {
    this.told.push([name, ...values]);
    this.check(name);
    return answer();
  }

  async later<Answer>(name: string, values: unknown[], answer: () => Answer): Promise<Answer> {
    this.told.push([name, ...values]);
    const held = this.held.get(name);
    if (held) await new Promise<void>((resolve) => { held.push(resolve); });
    this.check(name);
    return answer();
  }

  /** Keeps what a call of the part itself answers, whenever that comes. */
  answer(ask: () => Promise<unknown>): void {
    const number = this.asked;
    this.asked += 1;
    const failed = (error: unknown): void => { this.answers.push([number, { failed: (error as Error).message }]); };
    try {
      ask().then((value) => { this.answers.push([number, value ?? null]); }, failed);
    } catch (error) {
      failed(error);
    }
  }

  /** What happened since the last time, with the answers in the order they were asked for. */
  take(): { told: unknown[]; answers: unknown[] } {
    const taken = { told: this.told, answers: this.answers.sort(([left], [right]) => left - right) };
    this.told = [];
    this.answers = [];
    return taken;
  }
}

/** Made-up choices, the same for the same seed. */
export class Choices {
  constructor(private state: number) {}

  below(limit: number): number {
    this.state = (Math.imul(this.state, 1_664_525) + 1_013_904_223) >>> 0;
    return Math.floor((this.state / 0x1_0000_0000) * limit);
  }

  chance(percent: number): boolean {
    return this.below(100) < percent;
  }

  one<Item>(items: readonly Item[]): Item {
    return items[this.below(items.length)];
  }

  /** The step of one of the makers, each as likely as its weight. */
  weighted<Step>(makers: ReadonlyArray<readonly [number, () => Step]>): Step {
    let left = this.below(makers.reduce((sum, [weight]) => sum + weight, 0));
    for (const [weight, make] of makers) {
      if (left < weight) return make();
      left -= weight;
    }
    throw new Error('no step');
  }
}

/** Scripts made up from the seeds 1 to `count`. */
export function scripts<Input>(count: number, make: (choices: Choices) => Input): Input[] {
  return Array.from({ length: count }, (_, index) => make(new Choices((index + 1) * 7_919)));
}
