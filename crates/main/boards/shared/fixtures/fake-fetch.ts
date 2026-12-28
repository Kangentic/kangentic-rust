// Stands in for the network: answers each request with the next answer, and keeps what was asked.
import type { ExternalIssue, ImportFetchResult } from '../../../../../src/shared/types';

export type Answer = [status: number, body: string, headers?: Record<string, string>];

export async function withAnswers<T>(answers: Answer[], work: () => Promise<T>): Promise<{ requests: unknown[]; steps: T }> {
  const requests: unknown[] = [];
  const left = [...answers];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: RequestInit = {}) => {
    requests.push({
      method: init.method ?? 'GET', url: String(url), headers: Object.entries(init.headers ?? {}), body: init.body ?? null,
    });
    const answer = left.shift();
    if (!answer) throw new Error('the recording has no answer for this request');
    return new Response(answer[1], { status: answer[0], headers: answer[2] });
  }) as typeof fetch;
  try {
    return { requests, steps: await work() };
  } finally {
    globalThis.fetch = real;
  }
}

// What a step answered, or what it failed with. The engine's own texts are no part of the behavior.
export async function outcomeOf(step: () => unknown): Promise<unknown> {
  try {
    return { answer: (await step()) ?? null };
  } catch (error) {
    const { name, message, status, code, retryAfterMs, field } = error as Error & Record<string, unknown>;
    const isEngineText = ['TypeError', 'SyntaxError', 'RangeError'].includes(name);
    return { failure: { name, message: isEngineText ? '' : message, status, code: code ?? field, retryAfterMs } };
  }
}

// The issues with their fields in the order the shared type declares them. They are only ever sent to a screen.
export function inOrder(result: ImportFetchResult): ImportFetchResult {
  const issues = result.issues.map((issue): ExternalIssue => ({
    externalId: issue.externalId, externalSource: issue.externalSource, externalUrl: issue.externalUrl, title: issue.title, body: issue.body,
    labels: issue.labels, assignee: issue.assignee, state: issue.state, stateCategory: issue.stateCategory, workItemType: issue.workItemType,
    displayId: issue.displayId, priority: issue.priority, dueDate: issue.dueDate, stateOrder: issue.stateOrder, createdAt: issue.createdAt,
    updatedAt: issue.updatedAt, alreadyImported: issue.alreadyImported, attachmentCount: issue.attachmentCount, fileAttachments: issue.fileAttachments,
  }));
  return { ...result, issues };
}
