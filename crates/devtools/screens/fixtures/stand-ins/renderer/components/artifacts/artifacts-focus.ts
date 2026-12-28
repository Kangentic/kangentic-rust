// Another crate has the Artifacts view. A recording writes down that it was asked for.
export function openArtifactsView(taskId: string, onlyLocalArtifactId: string | null): void {
  (window as unknown as { openArtifactsView(taskId: string, artifactId: string | null): void }).openArtifactsView(taskId, onlyLocalArtifactId);
}
