// The previews of this computer. `kangentic-devtools` has recordings of how they are found, so here a recording says it.
interface Found { previewsResponding: { projectRoot: string; port: number }[]; previewInstances: unknown[] | string }
const found = globalThis as unknown as Found;

export const findRespondingPreviews = async () => found.previewsResponding;

export async function enumeratePreviewInstances(): Promise<unknown[]> {
  if (typeof found.previewInstances === 'string') throw new Error(found.previewInstances);
  return found.previewInstances;
}
