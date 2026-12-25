// Notes what would be reported, in place of a notice in a window.
const failures: unknown[] = ((globalThis as Record<string, unknown>).portWriteFailures ??= []) as unknown[];

export function reportSyncWriteFailure(error: unknown, source: string, extraTags: Record<string, string> = {}): void {
  failures.push({ code: (error as NodeJS.ErrnoException).code ?? null, source, tags: extraTags });
}

export function noteSyncWriteSuccess(): void {}

export function isRenameOntoHeldFile(): boolean {
  return false;
}
