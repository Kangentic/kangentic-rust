/**
 * What the demo's tests in Rust need of the scenes and the sample install (`crates/port-tools/screen-tests/tests/demo/`). They
 * never take it from the page they look at: a build with an old list of scenes would then pass. `demo/tests.mjs` runs this file
 * and hands them the answer as JSON.
 */
import fs from 'node:fs';
import path from 'node:path';
import { parsePoFile } from '@lingui/format-po';
import {
  ARTIFACT_VIEWER_FRAME, PLANNED_BILLING_PAGE, PLANNED_HEADER_TOGGLE, SCENES, WORKFLOW_AGENT_TERMINAL, WORKFLOW_DARK_MODE, WORKFLOW_DARK_MODE_REQUEST,
} from '../captures/scenes';
import * as dataset from '../captures/helpers/demo-dataset';
import { DEMO_COMPLETED_TASK_REPORT, DEMO_COMPLETED_TASK_SUMMARY } from '../captures/helpers/demo-task-report';
import { DEMO_BROWSER_ANNOTATION_ELEMENTS } from '../captures/helpers/demo-browser-annotations';
import { readAppVersion } from '../captures/helpers/demo-scrollback';
import { NO_GPU_FALLBACKS } from '../captures/helpers/scene-page';
import { BENIGN_RENDERER_ERRORS } from '../../demo/from-app/benign-page-errors';
import { formatCost, formatSpan } from '../../demo/from-app/format-session';
import { SEND_TURN_TIMEOUT_MS } from '../../demo/send-turn';
import INVOICE_PDF_PLAN from '../captures/fixtures/demo/workflow-plans/wf-cw-invoice-pdf.json';

/** In a pattern without its slashes, a word is found as it stands. */
function wordsOf(pattern: RegExp): string {
  if (!/^[\w ]+$/.test(pattern.source) || pattern.flags !== '') throw new Error(`${String(pattern)} is more than some words`);
  return pattern.source;
}

/**
 * The German text of each English one that a window shows, where the two differ. `src-main.po` has the texts of the core, which no
 * window loads. A text with a context can have another German one in each place, so it is left out.
 */
function germanTexts(): Record<string, string> {
  const folder = path.join(process.cwd(), 'crates', 'shared', 'i18n', 'locales', 'de');
  const texts = new Map<string, string>();
  for (const file of fs.readdirSync(folder)) {
    if (!file.endsWith('.po') || file === 'src-main.po') continue;
    for (const item of parsePoFile(fs.readFileSync(path.join(folder, file), 'utf8')).items) {
      const german = item.msgstr[0] ?? '';
      if (item.obsolete || item.msgctxt !== null || german === '' || german === item.msgid || texts.has(item.msgid)) continue;
      texts.set(item.msgid, german);
    }
  }
  return Object.fromEntries(texts);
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
  hostAgentModels: dataset.DEMO_HOST_AGENT_MODELS,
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
  german: germanTexts(),
  withoutGraphics: NO_GPU_FALLBACKS,
  benignErrors: BENIGN_RENDERER_ERRORS.map(wordsOf),
  /** How long the player waits for a recorded turn of an agent. */
  sendTurnTimeout: SEND_TURN_TIMEOUT_MS,
  /** The names that the sample install has for its projects, tasks and sessions, and some that the scenes have. */
  ids: {
    ARTIFACT_VIEWER_FRAME, PLANNED_BILLING_PAGE, PLANNED_HEADER_TOGGLE, WORKFLOW_AGENT_TERMINAL, WORKFLOW_DARK_MODE, WORKFLOW_DARK_MODE_REQUEST,
    ...Object.fromEntries(Object.entries(dataset).filter(([name, value]) => /^(PROJECT|TASK|SESSION)_/.test(name) && typeof value === 'string')),
  },
};
