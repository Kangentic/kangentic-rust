// Notes which task's artifacts are removed.
export const removeTaskArtifacts = async (projectPath: string | null, taskId: string) => globalThis.recordedCalls.removeArtifacts(projectPath, taskId);

// Other modules name these as they load, and no command that is recorded asks for one.
export const [artifactPlaceFor, hostUnavailableRefusal, drawingsFsFor, taskDrawingsFor, designKitFsFor, artifactStoreFor, localArtifactEvents, refreshLocalArtifactIndex, removeTaskArtifactsOnDone] = [] as undefined[];
