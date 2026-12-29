/**
 * A saved artifact as its `artifact.json` holds it, the address of one version, and the row a task
 * lists it by. A copy of the app's own.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

export type LocalArtifactKind = 'page' | 'canvas';

export type LocalArtifactOriginalKind = 'web' | 'claude' | 'figma' | 'pdf' | 'image' | 'video' | 'audio' | 'text' | 'document' | 'file';

export type ArtifactNoteSender = 'owner' | 'task_agent';

export interface LocalArtifactOriginal {
  kind: LocalArtifactOriginalKind;
  /** The link it was saved from, for a web page, a claude.ai artifact or Figma. */
  url?: string;
  /** The file in `original/`, for anything saved there. Figma keeps only its link. */
  file?: string;
  /** A copy an agent can read, beside a file it cannot (a Word, Excel or PowerPoint file): `readable.md`. */
  readable?: string;
  /** An agent captured it as it stood (`kangentic_artifact_original`), so nothing loads the link over it. */
  captured?: true;
  /** The page opened but may not be the one the link means (it asks for a password, or gave no picture). Any later copy replaces it. */
  provisional?: true;
  /**
   * A sign-in or an error page saved in place of what the link names, by a build before #1470.
   * Nothing writes it now. With no version it counts as never copied (`neverCopied`).
   */
  standIn?: true;
  /** Bytes in `original/`. */
  bytes: number;
  savedAt: string;
}

export interface LocalArtifactVersion {
  number: number;
  /** UTC ISO 8601. */
  savedAt: string;
  /** Bytes in the version folder. */
  bytes: number;
  /** The one PDF this version is, by its file beside the page: the view opens it in Chromium's PDF viewer. */
  pdf?: string;
  /** What the owner asked for, one entry per note. Absent when nothing was recorded. */
  prompt?: string[];
  /**
   * Who sent each `prompt` entry, in the same order. Absent when the owner sent every one, so a
   * version saved before #1495 reads as the owner's.
   */
  promptFrom?: ArtifactNoteSender[];
  /** The record's list of senders could not be read, so nobody can say who sent `prompt`. Shown as the owner's. */
  promptFromUnknown?: true;
  /** The id of the column the task was in when this version was saved. Absent before #1495. */
  savedInLane?: string;
}

export type LocalArtifactPublishedForm = 'page' | 'canvas';

export interface LocalArtifactPublished {
  url: string;
  version: number;
  /** What the link opens. Absent on a page published before the form was recorded, which a publish never updates. */
  form?: LocalArtifactPublishedForm;
  /** The files it was last given, by path, so an update can take away what it no longer holds. Only the record has them. */
  files?: string[];
  accountId?: string;
  /** UTC ISO 8601. */
  publishedAt: string;
}

export interface LocalArtifact {
  id: string;
  taskId: string;
  name: string;
  /**
   * Set once a person or an agent named it. A link's copy without it takes the link's name, or
   * the page's title, each time its Original is taken again.
   */
  nameChosen?: true;
  kind: LocalArtifactKind;
  original: LocalArtifactOriginal | null;
  /** Oldest first. */
  versions: LocalArtifactVersion[];
  /** The number the next save takes. Only grows, so a deleted number never comes back. */
  nextVersion: number;
  /** Notes sent since the last new version, which takes them as its `prompt`. */
  pendingPrompt?: string[];
  /** Who sent each `pendingPrompt` entry, in the same order. Absent when the owner sent every one. */
  pendingPromptFrom?: ArtifactNoteSender[];
  /** As `promptFromUnknown`, for the waiting notes. */
  pendingPromptFromUnknown?: true;
  /** Where the Design agent last published it, and which version that was. Absent until a publish. */
  published?: LocalArtifactPublished;
  createdAt: string;
  updatedAt: string;
}

export interface LocalArtifactSummary {
  id: string;
  name: string;
  kind: LocalArtifactKind;
  /** The newest version, or null while only the Original exists. */
  latestVersion: number | null;
  originalKind: LocalArtifactOriginalKind | null;
  /** The link the Original was copied from, which pairs it with the task's link of that address. */
  originalUrl: string | null;
  /** Its page on the web and the version there, or null before a publish. */
  published: LocalArtifactPublished | null;
  createdAt: string;
  updatedAt: string;
}

/** The folder of what a person brought, beside a folder `v<N>` for each saved version. */
export const ORIGINAL_FOLDER = 'original';

function versionFolder(number: number): string {
  return `v${number}`;
}

/** A version's save time in base 36, or null when it does not parse. */
export function versionRevision(savedAt: string): string | null {
  const time = Date.parse(savedAt);
  return Number.isFinite(time) && time >= 0 ? Math.floor(time).toString(36) : null;
}

/** A version's segment in a served address: `v3`, or `v3.r<revision>`. */
export function versionUrlSegment(number: number, revision: string | null): string {
  return revision ? `${versionFolder(number)}.r${revision}` : versionFolder(number);
}

function latestVersion(artifact: Pick<LocalArtifact, 'versions'>): number | null {
  return artifact.versions.length > 0 ? artifact.versions[artifact.versions.length - 1].number : null;
}

/** A published page as the task row lists it: its file list stays in the artifact's own record. */
function summarizePublished(published: LocalArtifactPublished | undefined): LocalArtifactPublished | null {
  if (!published) return null;
  const { files: _files, ...listed } = published;
  return listed;
}

export function summarizeLocalArtifact(artifact: LocalArtifact): LocalArtifactSummary {
  return {
    id: artifact.id,
    name: artifact.name,
    kind: artifact.kind,
    latestVersion: latestVersion(artifact),
    originalKind: artifact.original?.kind ?? null,
    originalUrl: artifact.original?.url ?? null,
    published: summarizePublished(artifact.published),
    createdAt: artifact.createdAt,
    updatedAt: artifact.updatedAt,
  };
}
