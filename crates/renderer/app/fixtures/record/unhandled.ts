// What a scene leaves unhandled: the promises that failed with nobody waiting for them.

let heard: string[] | null = null;
process.on('unhandledRejection', (reason) => {
  if (!heard) throw reason;
  heard.push(reason instanceof Error ? reason.message : String(reason));
});

/** Node tells of them between two turns of its loop, and a scene is one turn. So they are a last answer of their own. */
export async function withUnhandled(scene: () => Promise<unknown[]>): Promise<unknown[]> {
  heard = [];
  try {
    const answers = await scene();
    await new Promise((resolve) => { setImmediate(resolve); });
    return heard.length > 0 ? [...answers, ['unhandled', ...heard]] : answers;
  } finally {
    heard = null;
  }
}
