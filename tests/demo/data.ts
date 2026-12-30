/**
 * What the demo's tests in Rust need of the scenes and the sample install (`crates/port-tools/screen-tests/tests/demo/`). They
 * never take it from the page they look at: a build with an old list of scenes would then pass. `demo/tests.mjs` runs this file
 * and hands them the answer as JSON.
 */
import { SCENES, PLANNED_BILLING_PAGE } from '../captures/scenes';
import * as dataset from '../captures/helpers/demo-dataset';
import { DEMO_COMPLETED_TASK_REPORT, DEMO_COMPLETED_TASK_SUMMARY } from '../captures/helpers/demo-task-report';
import { DEMO_BROWSER_ANNOTATION_ELEMENTS } from '../captures/helpers/demo-browser-annotations';
import { readAppVersion } from '../captures/helpers/demo-scrollback';
import { NO_GPU_FALLBACKS } from '../captures/helpers/scene-page';
import { BENIGN_RENDERER_ERRORS } from '../../demo/from-app/benign-page-errors';
import { formatCost, formatSpan } from '../../demo/from-app/format-session';
import INVOICE_PDF_PLAN from '../captures/fixtures/demo/workflow-plans/wf-cw-invoice-pdf.json';

/** In a pattern without its slashes, a word is found as it stands. */
function wordsOf(pattern: RegExp): string {
  if (!/^[\w ]+$/.test(pattern.source) || pattern.flags !== '') throw new Error(`${String(pattern)} is more than some words`);
  return pattern.source;
}

const activity = DEMO_COMPLETED_TASK_REPORT.activity;
if (!activity) throw new Error('The seeded report of a completed task has no activity');

export const DATA = {
  scenes: SCENES,
  projects: dataset.DEMO_PROJECTS,
  lanes: dataset.DEMO_LANES_BY_PROJECT,
  tasks: dataset.DEMO_TASKS,
  sceneTasks: dataset.DEMO_SCENE_TASKS,
  sessions: dataset.DEMO_SESSIONS,
  hosts: dataset.DEMO_SSH_HOSTS,
  hostAgentVersions: dataset.DEMO_HOST_AGENT_VERSIONS,
  archivedSummaries: dataset.DEMO_ARCHIVED_SUMMARIES,
  annotations: DEMO_BROWSER_ANNOTATION_ELEMENTS,
  plan: INVOICE_PDF_PLAN,
  /** What the completed task scenes show, as the app writes it. */
  completedTask: {
    cost: formatCost(DEMO_COMPLETED_TASK_SUMMARY.costUsd),
    active: formatSpan(activity.activeMs),
    waiting: formatSpan(activity.waitingMs),
    changedFiles: DEMO_COMPLETED_TASK_SUMMARY.filesChanged,
    columns: DEMO_COMPLETED_TASK_REPORT.route.length,
    visits: DEMO_COMPLETED_TASK_REPORT.route.reduce((sum, column) => sum + column.visits.length, 0),
    conversations: DEMO_COMPLETED_TASK_REPORT.conversations.length,
    runs: DEMO_COMPLETED_TASK_REPORT.conversations.reduce((sum, conversation) => sum + conversation.runs.length, 0),
    agents: DEMO_COMPLETED_TASK_REPORT.agents.length,
  },
  appVersion: readAppVersion(),
  withoutGraphics: NO_GPU_FALLBACKS,
  benignErrors: BENIGN_RENDERER_ERRORS.map(wordsOf),
  /** The names that the sample install has for its projects, tasks and sessions, and one task of a plan. */
  ids: {
    PLANNED_BILLING_PAGE,
    ...Object.fromEntries(Object.entries(dataset).filter(([name, value]) => /^(PROJECT|TASK|SESSION)_/.test(name) && typeof value === 'string')),
  },
};
