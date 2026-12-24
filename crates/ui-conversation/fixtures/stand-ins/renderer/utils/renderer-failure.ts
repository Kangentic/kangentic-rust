// The module that sends reports asks for this, and no scene sends one.
export function setRendererFailureSink(): void {}

// A report is a line of the scene.
export function reportRendererFailure(area: string, operation: string, error: unknown): void {
  const { report } = window.electronAPI as unknown as { report: { failure: (...values: unknown[]) => void } };
  report.failure(area, operation, error instanceof Error ? error.message : String(error));
}
