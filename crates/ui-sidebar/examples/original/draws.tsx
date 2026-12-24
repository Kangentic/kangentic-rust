/**
 * The originals a walk can draw, and how a walk's state gets into their stores. The page of the walks uses it, and so
 * does `fixtures/record/markup.ts`, which draws the start of every walk without a browser.
 */
import type { ReactNode } from 'react';
import { ProjectSidebar } from '../../../../src/renderer/components/sidebar/ProjectSidebar';
import { useBoardStore } from '../../../../src/renderer/stores/board-store';
import { useConfigStore } from '../../../../src/renderer/stores/config-store';
import { useProjectStore } from '../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../src/renderer/stores/session-store';
import { useSshStore } from '../../../../src/renderer/stores/ssh-store';
import { useToastStore } from '../../../../src/renderer/stores/toast-store';
import type { State } from '../../../../scripts/port-walk';

export function fill(state: State) {
  const has = (name: string) => name in state;
  if (has('projects')) useProjectStore.setState({ projects: state.projects as never });
  if (has('groups')) useProjectStore.setState({ groups: state.groups as never });
  if (has('open')) useProjectStore.setState(({ projects }) => ({ currentProject: projects.find(({ id }) => id === state.open) ?? null }));
  if (has('paused')) useProjectStore.getState().applyPausedTasks(state.paused as never);
  if (has('sessions')) useSessionStore.setState({ sessions: state.sessions as never });
  if (has('activity')) useSessionStore.setState({ sessionActivity: state.activity as never });
  if (has('hosts')) useSshStore.setState({ hosts: state.hosts as never });
}

export function startOver() {
  for (const store of [useBoardStore, useConfigStore, useProjectStore, useSessionStore, useSshStore, useToastStore]) {
    (store as { setState: (state: unknown, replace: true) => void }).setState((store as { getInitialState: () => unknown }).getInitialState(), true);
  }
}

export type Props = Record<string, unknown>;
/** Writes down that a component called one of its callbacks. */
export type Tell = (name: string) => (value?: unknown) => void;

export const DRAWS: Record<string, (given: { props: Props; tell: Tell }) => ReactNode> = {
  sidebar: ({ tell }) => <ProjectSidebar onToggleSidebar={() => tell('hide')()} />,
};
