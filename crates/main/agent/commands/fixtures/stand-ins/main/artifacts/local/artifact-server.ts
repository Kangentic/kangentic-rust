// The server of the artifact viewer: which files it would serve, and which of them it forgets.
type Read = (version: number | 'original', file: string) => Promise<Buffer | null>;
const registered = new Map<string, Read>();
const server = {
  register: (key: string, read: Read) => { registered.set(key, read); return key; },
  unregister: (key: string) => { registered.delete(key); },
  viewerUrl: ({ a: key }: { a: string }) => key,
  forgetVersion: (key: string, version: number) => { globalThis.recordedCalls.forgetVersion(key, version); },
};
export const getArtifactServer = async () => server;
export const runningArtifactServer = () => server;
export const artifactServerKey = (projectId: string, taskId: string, artifactId: string) => `${projectId}:${taskId}:${artifactId}`;
/** What the address of a viewer serves, while it does. */
export const servedAt = (url: string) => registered.get(url);

// Other modules name these as they load.
export const [ArtifactServer, STREAM_THRESHOLD_BYTES, requestedRange, contentTypeOf, artifactFileCsp, artifactPdfCsp, VIEWER_CSP, withBoardHeightReporter, entityTagOf, parseArtifactRequestPath, isAllowedHost, ARTIFACT_VIEWER_FOLDER, ARTIFACT_VIEWER_FILES, configureArtifactServer, closeArtifactServer] = [] as undefined[];
