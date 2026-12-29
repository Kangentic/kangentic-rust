/**
 * The step track of a card: the columns a task visits, each done, current, ahead or skipped, and the
 * board's two ends. A copy of the app's own functions, without the two arguments the demo never
 * gives `routeSteps`: when a task left each column, and where it waits for the user.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

/** The part of a column a route reads. */
export interface RouteColumn {
  id: string;
  position: number;
  role: 'todo' | 'done' | null;
  is_archived: boolean;
  is_ghost: boolean;
}

/** A column as a route step names it. */
export interface StepColumn extends RouteColumn {
  name: string;
  color: string;
  icon: string | null;
}

/** A task's own route. A null end is the open one: the first or the last column between To Do and Done. */
export interface RouteFields {
  route_start_swimlane_id: string | null;
  route_last_swimlane_id: string | null;
  skipped_swimlane_ids: string[];
}

export interface TaskPlaceFields {
  swimlane_id: string;
  archived_at: string | null;
}

export interface RouteStep {
  swimlaneId: string;
  name: string;
  color: string | null;
  icon: string | null;
  state: 'done' | 'current' | 'ahead' | 'skipped';
  finishedAt: string | null;
  wait: 'asked' | 'board' | null;
}

export interface ColumnEnd {
  swimlaneId: string;
  name: string;
  color: string | null;
  icon: string | null;
}

export interface BoardEnds {
  todo: ColumnEnd | null;
  done: ColumnEnd | null;
}

export type TaskPlace = 'todo' | 'working' | 'done';

/** A Monitor row's step track. */
export interface StepTrack {
  steps: RouteStep[];
  ends: BoardEnds | null;
  place: TaskPlace;
}

function byPosition<Column extends RouteColumn>(left: Column, right: Column): number {
  return left.position - right.position;
}

function onBoard(column: RouteColumn): boolean {
  return !column.is_archived && !column.is_ghost;
}

/** The columns any route can use: on the board, neither To Do nor Done, in board order. */
function routeCandidates<Column extends RouteColumn>(columns: readonly Column[]): Column[] {
  return columns
    .filter((column) => onBoard(column) && column.role !== 'todo' && column.role !== 'done')
    .sort(byPosition);
}

function doneColumn<Column extends RouteColumn>(columns: readonly Column[]): Column | null {
  return columns.find((column) => column.role === 'done' && !column.is_ghost) ?? null;
}

function todoColumn<Column extends RouteColumn>(columns: readonly Column[]): Column | null {
  return columns.find((column) => column.role === 'todo' && !column.is_ghost) ?? null;
}

/** The columns a task visits, in order. An end that names a column no longer on the board is the open end. */
function routeColumns<Column extends RouteColumn>(columns: readonly Column[], route: RouteFields): Column[] {
  const candidates = routeCandidates(columns);
  if (candidates.length === 0) return [];
  const startIndex = route.route_start_swimlane_id
    ? candidates.findIndex((column) => column.id === route.route_start_swimlane_id)
    : 0;
  const lastIndex = route.route_last_swimlane_id
    ? candidates.findIndex((column) => column.id === route.route_last_swimlane_id)
    : candidates.length - 1;
  const from = startIndex >= 0 ? startIndex : 0;
  const to = lastIndex >= 0 ? lastIndex : candidates.length - 1;
  if (to < from) return [];
  const skipped = new Set(route.skipped_swimlane_ids);
  return candidates.slice(from, to + 1).filter((column) => !skipped.has(column.id));
}

function step(column: StepColumn, state: RouteStep['state']): RouteStep {
  return { swimlaneId: column.id, name: column.name, color: column.color ?? null, icon: column.icon ?? null, state, finishedAt: null, wait: null };
}

/** A board's To Do and Done columns, the two ends a step track draws around the route. */
export function boardEnds(columns: readonly StepColumn[]): BoardEnds {
  const end = (column: StepColumn | null): ColumnEnd | null => (column
    ? { swimlaneId: column.id, name: column.name, color: column.color ?? null, icon: column.icon ?? null }
    : null);
  return { todo: end(todoColumn(columns)), done: end(doneColumn(columns)) };
}

/** Where a task is: not started (To Do), working, or done. */
export function taskPlace(columns: readonly RouteColumn[], task: TaskPlaceFields): TaskPlace {
  const column = columns.find((candidate) => candidate.id === task.swimlane_id);
  if (task.archived_at || column?.role === 'done') return 'done';
  return column?.role === 'todo' ? 'todo' : 'working';
}

/** One step per column a route can use. */
export function routeSteps(columns: readonly StepColumn[], task: RouteFields & TaskPlaceFields): RouteStep[] {
  const place = taskPlace(columns, task);
  const onRoute = new Set(routeColumns(columns, task).map((column) => column.id));
  const current = columns.find((column) => column.id === task.swimlane_id);
  return routeCandidates(columns).map((column) => {
    if (place === 'working' && current && column.id === current.id) return step(column, 'current');
    if (!onRoute.has(column.id)) return step(column, 'skipped');
    if (place === 'done') return step(column, 'done');
    if (place === 'working' && current && column.position < current.position) return step(column, 'done');
    return step(column, 'ahead');
  });
}
