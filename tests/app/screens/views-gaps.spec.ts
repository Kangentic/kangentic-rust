/**
 * The pages beside the board: the monitor, search, the workflow form, mentions, usage, workflows,
 * conversations and pop-outs. Without these a click can open the wrong task, a late answer can fill
 * the wrong field, or Escape can throw away the page a person is typing in.
 */
import { test, expect, type Page } from '@playwright/test';
import { loadApp, markSessionFirstOutput, settleFrames, writtenToSession } from './helpers';
import { openWorkflowOnPage, workflowRow } from './helpers/workflows-page';

test.describe.configure({ mode: 'parallel', timeout: 45_000 });
test.use({ viewport: { width: 1700, height: 1000 } });

const HERE = 'proj-gap-here';
const THERE = 'proj-gap-there';
const LONG_NAME = 'Gap There with a very long project name that goes on and on and on past every column width there is';

/** Two projects that each hold a task number 3, and one monitor row for the task of the second one. */
function seed(options: { thereName?: string } = {}): string {
  return `
    window.__mockMonitorRows = [{
      sessionId: 'sess-there', projectId: '${THERE}', projectName: 'Gap There', taskId: 'task-there',
      taskTitle: 'Far side task', outputPeek: [], displayId: 3, columnName: 'To Do', commandTerminalBranch: null,
      priority: 0, labels: [], prUrl: null, prNumber: null, prState: null, agentName: 'claude', modelDisplayName: null,
      effort: null, permissionMode: null, startedAt: new Date().toISOString(), exitedAt: null, status: 'running',
      activity: 'thinking', activityReason: null, lastEvent: null, contextPercent: null, isolated: false,
      isCommandTerminal: false,
    }];
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      [['${HERE}', 'Gap Here', '/mock/gap-here'], ['${THERE}', ${JSON.stringify(options.thereName ?? 'Gap There')}, '/mock/gap-there']]
        .forEach(function (row, index) {
          state.projects.push({ id: row[0], name: row[1], path: row[2], github_url: null, default_agent: 'claude', group_id: null, position: index, last_opened: ts, created_at: ts });
        });
      state.DEFAULT_SWIMLANES.forEach(function (swimlane, index) {
        state.swimlanes.push(Object.assign({}, swimlane, { id: 'lane-gap-' + index, position: index, created_at: ts }));
      });
      [['task-here', '${HERE}', 'Near side task'], ['task-there', '${THERE}', 'Far side task']].forEach(function (row) {
        state.tasks.push({ id: row[0], projectId: row[1], title: row[2], description: '', display_id: 3, swimlane_id: 'lane-gap-0', position: 0, labels: [], priority: 0, run_mode: 'agent', agent: null, session_id: null, worktree_path: null, branch_name: null, base_branch: null, pr_number: null, pr_url: null, archived_at: null, created_at: ts, updated_at: ts });
      });
      return {
        currentProjectId: '${HERE}',
        searchHits: [{ kind: 'task', projectId: '${THERE}', projectName: 'Gap There', taskId: 'task-there', displayId: 3, taskTitle: 'Far side task', archived: false, snippetField: 'title', snippet: 'Far side task', matchStart: 0, matchEnd: 3 }],
      };
    });
  `;
}

async function boot(page: Page, script: string = seed()): Promise<void> {
  await loadApp(page, { beforeLoad: (target) => target.addInitScript(script) });
  await expect(page.locator('[data-swimlane-name="To Do"]')).toBeVisible();
}

async function openMonitor(page: Page): Promise<void> {
  await page.getByTestId('agent-monitor-button').click();
  await expect(page.getByTestId('monitor-grid')).toBeVisible();
}

test('the monitor closes the detail of a task that is deleted while it is open', async ({ page }) => {
  await boot(page);
  await openMonitor(page);
  await page.locator('[data-session-id="sess-there"] [data-testid="monitor-card-title"]').click();
  const dialog = page.getByTestId('task-detail-dialog');
  await expect(dialog).toHaveAttribute('data-detail-task-id', 'task-there');

  await page.evaluate(() => {
    const scope = window as unknown as {
      electronAPI: { monitor: { getTaskDetail: () => Promise<null> } };
      __mockMonitorRows: Array<Record<string, unknown>>;
      __mockFireMonitorChanged: (rows: unknown[]) => void;
    };
    scope.electronAPI.monitor.getTaskDetail = async () => null;
    scope.__mockFireMonitorChanged(scope.__mockMonitorRows.map((row) => ({ ...row, taskTitle: 'Far side task gone' })));
  });

  await expect(dialog).toHaveCount(0);
  await expect(page.getByTestId('monitor-page')).toBeVisible();
});

test('open on board for a task of another project switches the board and opens the window of that task', async ({ page }) => {
  await boot(page);
  await openMonitor(page);
  await page.locator('[data-session-id="sess-there"] [data-testid="monitor-card-title"]').click({ button: 'right' });
  await page.getByText('Open on board').click();

  await expect(page.getByTestId('task-detail-dialog')).toHaveAttribute('data-detail-task-id', 'task-there');
  await expect(page.getByTestId('monitor-page')).toHaveCount(0);
  await expect(page.locator('[data-task-id="task-there"]')).toBeVisible();
  await expect(page.locator('[data-task-id="task-here"]')).toHaveCount(0);
});

test('a quick find hit of another project switches to it and opens its own task, not the one with the same number here', async ({ page }) => {
  await boot(page);
  await expect(page.locator('[data-task-id="task-here"]')).toBeVisible();
  await page.keyboard.press('Control+Shift+F');
  await page.getByTestId('search-palette-input').fill('far');
  await page.locator('[data-result-kind="task"]').click();

  const dialog = page.getByTestId('task-detail-dialog');
  await expect(dialog).toHaveAttribute('data-detail-task-id', 'task-there');
  await expect(page.locator('[data-task-id="task-there"]')).toBeVisible();
  await expect(page.locator('[data-task-id="task-here"]')).toHaveCount(0);
});

test('choosing another project in the planned task form puts the chosen base branch and profile back to its defaults', async ({ page }) => {
  const other = 'proj-gap-phone';
  await page.addInitScript(() => {
    (window as unknown as Record<string, unknown>).__mockBoardProfiles = [{ id: 'profile-heavy', name: 'Heavy', columns: {} }];
  });
  const workflow = {
    workflow: {
      id: 'wf-gap', title: 'Gap plan', state: 'draft', color_slot: 2, agent_name: 'claude',
      draft: {
        tasks: [{
          key: 'task-1', title: 'Token table', description: 'Planned.', project_id: null, existing_task_id: null,
          route_start_swimlane_id: null, route_last_swimlane_id: null, skipped_swimlane_ids: [], labels: [], priority: 0,
          canvas_x: null, canvas_y: null,
        }],
        links: [],
      },
    },
  };
  await boot(page, `
    window.__mockWorkflows = ${JSON.stringify([workflow])};
    window.__mockGitBranchesByProject = { '${HERE}': ['main', 'develop'], '${other}': ['trunk', 'release/phone'] };
    window.__mockBoardProfilesByProject = { '${other}': [{ id: 'profile-phone', name: 'Phone', columns: {} }] };
    ${seed()}
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      state.config.workflows = { agent: 'claude', model: 'haiku', effort: null };
      state.projects.push({ id: '${other}', name: 'Gap Phone', path: '/mock/gap-phone', github_url: null, default_agent: 'claude', group_id: null, position: 2, last_opened: ts, created_at: ts });
      state.projectConfigs['/mock/gap-phone'] = { git: { defaultBaseBranch: 'trunk' } };
      return {};
    });
  `);
  await openWorkflowOnPage(page, 'Gap plan');
  await page.locator('[data-testid="workflow-canvas-card"][data-workflow-task-key="task-1"]').dblclick();

  const dialog = page.getByTestId('new-task-dialog');
  const baseBranch = dialog.getByTestId('branch-picker-chip');
  const profile = dialog.getByTestId('task-profile-select');
  await baseBranch.click();
  await page.getByTestId('branch-picker-dropdown').getByRole('button', { name: 'develop' }).click();
  await profile.selectOption('profile-heavy');
  await expect(baseBranch).toContainText('develop');

  await dialog.locator('input[data-testid="workflow-task-project"]').click();
  await page.getByTestId(`workflow-task-project-option-${other}`).click();

  await expect(baseBranch).toContainText('trunk');
  await expect(profile).toHaveValue('');
  await expect(profile.locator('option')).toHaveText(['Default', 'Phone']);
});

test('Escape on the usage page closes an open picker or the settings first, and only then the page', async ({ page }) => {
  await boot(page);
  await page.getByTestId('usage-stats-button').click();
  const usage = page.getByTestId('stats-page');
  await expect(usage).toBeVisible();

  await test.step('with the scope picker open', async () => {
    await page.getByTestId('stats-scope-trigger').click();
    await expect(page.getByTestId('stats-scope-option-all')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('stats-scope-option-all')).toHaveCount(0);
    await expect(usage).toBeVisible();
  });
  await test.step('with the custom range picker open', async () => {
    await page.getByTestId('stats-custom-trigger').click();
    await expect(page.getByTestId('stats-custom-from')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('stats-custom-from')).toHaveCount(0);
    await expect(usage).toBeVisible();
  });
  await test.step('with the settings on top', async () => {
    await page.getByTestId('settings-button').click();
    await expect(page.getByTestId('settings-panel')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('settings-panel')).toHaveCount(0);
    await expect(usage).toBeVisible();
  });
  await page.keyboard.press('Escape');
  await expect(usage).toHaveCount(0);
});

test('a project row of the usage page shows that project without switching the board, and one with no activity tracked draws no broken number', async ({ page }) => {
  await boot(page, seed({ thereName: LONG_NAME }));
  await page.evaluate((longName) => {
    const usage = (window as unknown as {
      electronAPI: { usage: { getDashboardStats: (...args: unknown[]) => Promise<{ perProject: Array<Record<string, unknown>> }> } };
    }).electronAPI.usage;
    const original = usage.getDashboardStats.bind(usage);
    usage.getDashboardStats = async (...args: unknown[]) => {
      const stats = await original(...args);
      if (stats.perProject.length > 1) {
        const untracked: Record<string, unknown> = { ...stats.perProject[1], projectId: 'proj-gap-there', projectName: longName };
        delete untracked.activeMs;
        delete untracked.waitingMs;
        delete untracked.activeSessionsCovered;
        stats.perProject = [stats.perProject[0], untracked];
      }
      return stats;
    };
  }, LONG_NAME);
  await page.getByTestId('usage-stats-button').click();
  await page.getByTestId('stats-scope-trigger').click();
  await page.getByTestId('stats-scope-option-all').click();
  const table = page.getByTestId('per-project-table');
  const rows = page.getByTestId('per-project-row');
  const untracked = rows.filter({ hasText: 'very long project name' });

  await expect(untracked).toHaveCount(1);
  await expect(table).not.toContainText('NaN');
  const averageHeader = table.locator('th').filter({ hasText: 'Avg Active' });
  await averageHeader.click();
  await expect(rows.last()).toContainText('very long project name');
  await averageHeader.click();
  await expect(rows.first()).toContainText('very long project name');

  await untracked.click();
  await expect(table).toHaveCount(0);
  await expect(page.getByTestId('stats-scope-trigger')).toContainText('very long project name');
  await page.getByTestId('app-rail-projects').click();
  await expect(page.locator('[data-task-id="task-here"]')).toBeVisible();
  await expect(page.locator('[data-task-id="task-there"]')).toHaveCount(0);
});

/** Replaces the file search, holding the answer for each query until the test lets it go. */
async function holdFileSearch(page: Page): Promise<(query: string, paths: string[]) => Promise<void>> {
  await page.evaluate(() => {
    const scope = window as unknown as {
      electronAPI: { projects: { searchEntries: (input: { query: string }) => Promise<unknown> } };
      __fileSearches: Record<string, (answer: unknown) => void>;
    };
    scope.__fileSearches = {};
    scope.electronAPI.projects.searchEntries = (input) => new Promise((resolve) => { scope.__fileSearches[input.query] = resolve; });
  });
  return async (query, paths) => {
    await page.waitForFunction((wanted) => wanted in (window as unknown as { __fileSearches: Record<string, unknown> }).__fileSearches, query);
    await page.evaluate(([wanted, found]) => {
      const searches = (window as unknown as { __fileSearches: Record<string, (answer: unknown) => void> }).__fileSearches;
      searches[wanted as string]({ entries: (found as string[]).map((path) => ({ path, kind: 'file' })), truncated: false });
    }, [query, paths] as const);
  };
}

test('a late answer for what was typed before does not replace the file list, and a path with spaces is written whole', async ({ page }) => {
  await boot(page);
  await page.locator('[data-swimlane-name="To Do"]').getByText('Add task').click();
  const description = page.getByTestId('task-description');
  const items = page.getByTestId('description-mention-item');
  const answer = await holdFileSearch(page);

  await description.fill('see @al');
  await page.waitForFunction(() => 'al' in (window as unknown as { __fileSearches: Record<string, unknown> }).__fileSearches);
  await description.fill('see @alpha');
  await answer('alpha', ['docs/alpha notes \u00e9t\u00e9.md']);
  await expect(items).toHaveCount(1);
  await answer('al', ['old/answer.ts', 'old/other.ts']);
  // The late answer has been handled once a later task of the page has run.
  await settleFrames(page);
  await expect(items).toHaveCount(1);
  await expect(items).toContainText('alpha notes');

  await description.press('Enter');
  await expect(description).toHaveValue('see @docs/alpha notes \u00e9t\u00e9.md ');
});

test('with no matching file, Enter in the description is swallowed by the open menu', async ({ page }) => {
  await boot(page);
  await page.locator('[data-swimlane-name="To Do"]').getByText('Add task').click();
  const description = page.getByTestId('task-description');
  await description.fill('see @zzzqqq');
  const menu = page.getByTestId('description-mention-menu');
  await expect(menu).toContainText('No matching files or folders.');
  await description.press('Enter');
  await description.press('x');
  await expect(description).toHaveValue('see @zzzqqqx');
});

test('Escape in the workflows search box or in the workflow agent terminal leaves the page open', async ({ page }) => {
  const workflow = { workflow: { id: 'wf-escape', title: 'Escape plan', state: 'draft', color_slot: 1, agent_name: 'claude', draft: { tasks: [], links: [] } } };
  await boot(page, `
    window.__mockWorkflows = ${JSON.stringify([workflow])};
    ${seed()}
    window.__mockPreConfigure(function (state) { state.config.workflows = { agent: 'claude', model: 'haiku', effort: null }; return {}; });
  `);
  await page.keyboard.press('Control+Shift+L');
  const workflows = page.getByTestId('workflows-page');
  const search = page.getByTestId('workflows-search');
  await search.fill('Esc');
  await search.press('Escape');
  // Typing on and opening the row are later than anything Escape did. Neither opens a closed page.
  await search.pressSequentially('ape');
  await expect(search).toHaveValue('Escape');
  await expect(workflows).toBeVisible();

  await workflowRow(page, 'Escape plan').getByTestId('workflows-row-name').click();
  await expect(page.getByTestId('workflows-view')).toBeVisible();
  const terminal = page.getByTestId('workflow-agent-terminal-pane');
  const session = await page.waitForFunction(() => document.querySelector('[data-testid="workflow-agent-terminal-pane"]')?.getAttribute('data-session-id') ?? null);
  const sessionId = String(await session.jsonValue());
  await markSessionFirstOutput(page, sessionId);
  const input = terminal.locator('.xterm-helper-textarea');
  await input.focus();
  await input.press('Escape');
  await input.press('Escape');
  // A key that reaches the agent afterwards is surely later than anything the two presses did.
  await input.press('x');
  await expect.poll(() => writtenToSession(page, sessionId)).toContain('x');
  await expect(input).toBeFocused();
  // Escape on an open workflow would go back to the list, so the workflow itself has to be there still.
  await expect(page.getByTestId('workflows-view')).toBeVisible();
  await expect(workflows).toBeVisible();
});

/** A conversation of 200 turns with no time stamps, of which the last 50 are loaded and the rest is read by page. */
function pagedConversation(): string {
  return `
    window.__mockPreConfigure(function (state) {
      var ts = new Date().toISOString();
      function turn(index) {
        return { kind: 'user', uuid: 'paged-turn-' + index, text: 'PAGED_TURN_' + index + ' with enough words to give the row a little height', origin: { conversationId: 'conv-gap', position: index * 100 } };
      }
      window.__pagingAnswer = function (input) {
        var from = Math.max(0, Math.min(Math.round((input.position || 0) / 100) - 20, 110));
        var entries = [];
        for (var index = from; index < from + 40; index++) entries.push(turn(index));
        return { status: 'ok', conversationId: 'conv-gap', sourceToken: 'jsonl:fixture', startCursor: 'j:' + from * 100, endCursor: 'j:' + (from + 40) * 100, startPosition: from * 100, endPosition: (from + 40) * 100, totalPosition: 20000, reachedStart: from === 0, reachedEnd: false, entries: entries };
      };
      window.__mockTranscriptsPageOverride = function (input) {
        return new Promise(function (resolve) { window.__releasePage = function () { resolve(window.__pagingAnswer(input)); }; });
      };
      window.__mockTranscriptsTimelineOverride = function (input) {
        return { status: 'ok', conversationId: input.conversationId, samples: [] };
      };
      var tail = [{ kind: 'system', uuid: 'kangentic-truncated:conv-gap:15000', subtype: 'truncated', text: 'Earlier turns are not shown.', earlierHistory: { conversationId: 'conv-gap', cursor: 'j:15000', position: 15000 } }];
      for (var index = 150; index < 200; index++) tail.push(turn(index));
      var seeds = {
        'sess-conv-gap': {
          sessionId: 'sess-conv-gap', taskId: 'task-here', taskTitle: 'Near side task', agentName: 'Claude Code', startedAt: ts, sessionStatus: 'exited',
          source: 'live', sourcePath: '/mock/gap.jsonl', entries: tail, degraded: false,
          sessions: [{ sessionId: 'sess-conv-gap', agentName: 'Claude Code', startedAt: ts, exitedAt: ts, isolatedSwimlaneId: null, status: 'exited' }],
          conversations: [{ conversationId: 'conv-gap', totalPosition: 20000, tailStartPosition: 15000, pageable: true, hasTimestamps: false }],
        },
      };
      return { transcriptSeeds: seeds };
    });
  `;
}

test('a far scrollbar drag through turns with no time shows no date, and a page that lands after the drag came back does not replace the rows', async ({ page }) => {
  await boot(page, seed() + pagedConversation());
  await page.evaluate(() => {
    (window as unknown as { __zustandStores: { session: { getState: () => { setConversationSessionId: (id: string) => void } } } })
      .__zustandStores.session.getState().setConversationSessionId('sess-conv-gap');
  });
  const newest = page.getByText('PAGED_TURN_199', { exact: false });
  await expect(newest).toBeVisible();
  // A wheel stops the opening from holding the view at the bottom.
  await page.getByTestId('conversation-scroll-container').evaluate((element) => element.dispatchEvent(new WheelEvent('wheel', { deltaY: 0 })));
  // The window grows into place, and the rail moves with it.
  await page.getByTestId('conversation-view').evaluate(async (element) => {
    const frame = element.closest('[data-testid^="window-frame-"]');
    await Promise.all((frame?.getAnimations() ?? []).map((animation) => animation.finished.catch(() => undefined)));
  });

  const rail = await page.getByTestId('conversation-scrollbar-rail').boundingBox();
  const thumb = page.getByTestId('conversation-scrollbar-thumb');
  await thumb.hover();
  const grip = await thumb.boundingBox();
  if (!rail || !grip) throw new Error('The scrollbar is not drawn');
  const across = grip.x + grip.width / 2;
  await page.mouse.down();
  await page.mouse.move(across, rail.y + rail.height * 0.25);
  await expect(page.getByTestId('conversation-skeleton')).toBeVisible();
  // With no time to name there is no date bubble at all.
  await expect(page.getByTestId('conversation-scrollbar-bubble')).toHaveCount(0);
  await page.waitForFunction(() => '__releasePage' in window);

  await page.mouse.move(across, grip.y + grip.height / 2);
  await expect(page.getByTestId('conversation-skeleton')).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { __releasePage: () => void }).__releasePage());
  await page.mouse.up();
  await settleFrames(page);
  await expect(newest).toBeVisible();
  await expect(page.getByTestId('conversation-skeleton')).toHaveCount(0);
});

test('a folder suggestion picked with the mouse leaves the focus in the Directory field', async ({ page }) => {
  await boot(page);
  await page.evaluate(async () => {
    await (window as unknown as { electronAPI: { ssh: { addHost: (input: unknown) => Promise<unknown> } } })
      .electronAPI.ssh.addHost({ name: 'Build server', destination: 'dev@host.example.test', signIn: { method: 'config' }, expectedFingerprint: 'SHA256:x' });
  });
  await page.getByTestId('sidebar-new-project-button').click();
  await page.getByTestId('add-project-host').click();
  const field = page.getByTestId('add-remote-project-folder');
  await field.fill('~/co');
  await page.getByTestId('add-remote-project-suggestion').filter({ hasText: 'code' }).click();
  await expect(field).toHaveValue('~/code/');
  await expect(field).toBeFocused();
  await field.page().keyboard.type('we');
  await expect(field).toHaveValue('~/code/we');
});
