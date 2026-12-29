import { test, expect, chromium, type Page } from '@playwright/test';
import { fireSessionData, loadApp, markSessionFirstOutput } from './helpers';
import { openWorkflowOnPage } from './helpers/workflows-page';

/**
 * The terminal, the diff viewer, the charts, the graph, the canvas and the dragging of this app are its own parts, where
 * 0.74.0 has libraries. Each says when something in it went wrong that should not happen, and goes on. These cases make the
 * browser refuse what a part asks of it, and look for one report with the part's name, the fault's word and nothing else.
 */
test.describe.configure({ mode: 'parallel', timeout: 45_000 });

const PROJECT_ID = 'proj-parts';
const TASK_ID = 'task-parts';
const SESSION_ID = 'sess-parts';
/** Only a user would write it, so it is easy to see in a report. */
const USER_TEXT = 'Fix Acme billing';
/** A card of no workflow. The other one belongs to a workflow that runs, so nobody can drag it out of its column. */
const FREE_CARD = 'Tidy Acme invoices';

const BOARD = `
  window.__mockWorkflows = [{ workflow: { id: 'wf-parts', title: 'Usage budgets', state: 'running', draft: null, color_slot: 5, agent_name: 'claude' } }];
  window.__mockWorkflowLinks = [];
  window.__mockGitDiff = { files: [{
    path: 'src/acme.ts', status: 'M', insertions: 1, deletions: 1, binary: false,
    original: 'const acme = "計画 1";\\n', modified: 'const acme = "計算 2";\\n', language: 'typescript',
  }] };
  window.__mockPreConfigure(function (state) {
    var ts = new Date().toISOString();
    state.projects.push({
      id: '${PROJECT_ID}', name: 'Parts', path: '/mock/parts', github_url: null, default_agent: 'claude', last_opened: ts, created_at: ts,
    });
    var lanes = {};
    state.DEFAULT_SWIMLANES.forEach(function (lane, index) {
      lanes[lane.name] = 'lane-parts-' + index;
      state.swimlanes.push(Object.assign({}, lane, { id: lanes[lane.name], position: index, created_at: ts }));
    });
    state.sessions.push({
      id: '${SESSION_ID}', taskId: '${TASK_ID}', projectId: '${PROJECT_ID}', pid: 9995,
      status: 'running', shell: 'bash', cwd: '/mock/parts', startedAt: ts, exitCode: null,
    });
    var task = {
      id: '${TASK_ID}', display_id: 1, title: '${USER_TEXT}', description: '', swimlane_id: lanes['Code Review'], position: 0,
      agent: 'claude', session_id: '${SESSION_ID}', worktree_path: '/mock/worktrees/parts', branch_name: 'feature/parts',
      pr_number: null, pr_url: null, base_branch: 'main', labels: [], priority: 0, archived_at: null, created_at: ts, updated_at: ts,
      workflow_id: 'wf-parts', workflow_project_id: '${PROJECT_ID}', skipped_swimlane_ids: [], canvas_x: null, canvas_y: null,
    };
    state.tasks.push(task);
    state.tasks.push(Object.assign({}, task, {
      id: 'task-free', display_id: 2, title: '${FREE_CARD}', swimlane_id: lanes['Executing'], session_id: null, worktree_path: null,
      branch_name: null, workflow_id: null, workflow_project_id: null,
    }));
    var nodes = [];
    for (var i = 0; i < 30; i++) {
      nodes.push({
        docKey: 'conversation::doc-' + i, x: (i % 6) / 6, y: Math.floor(i / 6) / 6, z: (i % 7) / 7, chunkCount: 10, title: 'Conversation ' + i,
        sessionId: 'session-' + i, taskId: 'task-' + i, displayId: 100 + i, agent: 'Claude Code', model: 'Opus 5', effort: 'high',
        lastActivityMs: 1700000000000 + i, costUsd: 1, tokens: 1000, durationMs: 90000, outcome: 'done',
        clusters: { coarse: 0, balanced: 0, fine: 0 },
      });
    }
    var regions = [{ id: 0, label: 'everything', x: 0.5, y: 0.5, z: 0.5, size: 30 }];
    var bucket = function (documents, chunks) { return { documents: documents, chunks: chunks, tone: 'ok' }; };
    state.config.knowledgeGraph = Object.assign({}, state.config.knowledgeGraph, { enabled: true });
    return {
      currentProjectId: '${PROJECT_ID}',
      knowledgeGraphSnapshot: {
        projectId: '${PROJECT_ID}', building: false, buildProgress: null, stale: false, semanticAvailable: true,
        projection: {
          nodes: nodes, edges: [{ source: 0, target: 1, similarity: 0.9 }], nodeNeighbors: nodes.map(function () { return []; }),
          clusterings: ['coarse', 'balanced', 'fine'].map(function (name) { return { granularity: name, regions: regions }; }),
          signature: 'sig-1', modelTag: 'bge-base@q8-cls', dimensions: 768, storageBytes: 1000, builtAt: '2026-08-17T00:00:00.000Z',
        },
        coverage: {
          indexed: bucket(30, 300), sourceMissingButSearchable: bucket(0, 0), empty: bucket(0, 0), failed: bucket(0, 0), notYetIndexed: bucket(0, 0),
          totalDocumentsWithChunks: 30, totalChunks: 300, totalEmbeddedChunks: 300, embeddedFraction: 1, knownDocumentIdsMatched: 30,
        },
        index: {
          corpora: [{ corpus: 'conversation', documents: 30, chunks: 300, embeddedChunks: 300, embeds: true }],
          summaries: { written: 0, finishedTasks: 0, awaitingRewrite: 0, writtenWith: [], skipped: 0, state: 'idle', retryInMs: null, choice: null },
          storageBytes: 1000,
        },
      },
    };
  });
`;

interface Report {
  message: string;
  tags: Record<string, string>;
  fingerprint: string[];
}

interface FaultWindow {
  __reports: Report[];
  /** The contexts of the graphics card that the page made. */
  __contexts: WebGL2RenderingContext[];
  __kangenticTestModules: {
    rendererFailure: {
      setRendererFailureSink: (sink: (error: Error, tags: Record<string, string>, contexts: unknown, fingerprint: string[]) => void) => void;
    };
  };
}

/** Opens the board in a browser of its own, with every report of the page written down. */
async function withBoard(play: (page: Page) => Promise<void>, browserArguments: string[] = []): Promise<void> {
  const browser = await chromium.launch({ headless: true, args: browserArguments });
  try {
    const page = await (await browser.newContext({ viewport: { width: 1920, height: 1080 } })).newPage();
    await loadApp(page, {
      beforeLoad: async (target) => {
        await target.addInitScript(BOARD);
        await target.addInitScript(() => {
          const faultWindow = window as unknown as FaultWindow;
          faultWindow.__contexts = [];
          const getContext = HTMLCanvasElement.prototype.getContext;
          HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, ...given: unknown[]) {
            const context = Reflect.apply(getContext, this, given) as RenderingContext | null;
            if (context instanceof WebGL2RenderingContext && !faultWindow.__contexts.includes(context)) faultWindow.__contexts.push(context);
            return context;
          } as typeof getContext;
        });
      },
    });
    await page.locator('[data-swimlane-name="Code Review"]').waitFor({ state: 'visible', timeout: 15000 });
    await page.waitForFunction(() => Boolean((window as unknown as Partial<FaultWindow>).__kangenticTestModules?.rendererFailure));
    await page.evaluate(() => {
      const faultWindow = window as unknown as FaultWindow;
      faultWindow.__reports = [];
      faultWindow.__kangenticTestModules.rendererFailure.setRendererFailureSink((error, tags, _contexts, fingerprint) => {
        faultWindow.__reports.push({ message: error.message, tags, fingerprint });
      });
    });
    await play(page);
  } finally {
    await browser.close();
  }
}

const reportsOf = (page: Page, part: string): Promise<Report[]> =>
  page.evaluate((area) => (window as unknown as FaultWindow).__reports.filter((report) => report.tags.area === area), part);

/** The part told these faults, each once, in fixed words. */
async function expectFaults(page: Page, part: string, faults: string[]): Promise<void> {
  await expect.poll(async () => (await reportsOf(page, part)).map((report) => report.tags.op).sort(), { timeout: 15_000 }).toEqual([...faults].sort());
  for (const report of await reportsOf(page, part)) {
    const fault = report.tags.op;
    expect(report).toEqual({
      message: `Handled ${part}_${fault} failure: Error`,
      tags: { source: 'renderer', area: part, op: fault, error_name: 'Error' },
      fingerprint: ['renderer', part, fault, 'Error'],
    });
  }
}

async function openTask(page: Page): Promise<void> {
  await page.locator('[data-swimlane-name="Code Review"]').getByText(USER_TEXT).first().click();
  await page.getByTestId('task-detail-dialog').waitFor({ state: 'visible', timeout: 5000 });
}

const terminalText = (page: Page): Promise<boolean> => page.evaluate((sessionId) => (window as unknown as {
  __kangenticTerminalGridRows?: (id: string) => Array<{ viewportRows: string[] }>;
}).__kangenticTerminalGridRows?.(sessionId)[0]?.viewportRows.some((row) => row.includes('acme line')) ?? false, SESSION_ID);

/** Opens the task's terminal and writes into it until it has the text. */
async function openTerminal(page: Page): Promise<void> {
  await openTask(page);
  await markSessionFirstOutput(page, SESSION_ID);
  await page.getByTestId('task-detail-dialog').locator('.xterm-screen').waitFor({ timeout: 10_000 });
  // What comes while the terminal takes its first text in is dropped.
  await expect.poll(async () => {
    await fireSessionData(page, SESSION_ID, 'acme line\r\n');
    return terminalText(page);
  }, { timeout: 10_000 }).toBe(true);
}

test('a terminal says that its letters did not reach the graphics card, and once only', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => {
      WebGL2RenderingContext.prototype.texSubImage2D = () => { throw new Error('acme'); };
    });
    await openTerminal(page);
    await expectFaults(page, 'terminal_view', ['glyphs_refused']);
    // Each of these draws again, and fails again.
    for (const letter of ['q', 'w', 'z']) await fireSessionData(page, SESSION_ID, `${letter}\r\n`);
    await expect.poll(() => page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)))))).toBe(true);
    await expectFaults(page, 'terminal_view', ['glyphs_refused']);
  });
});

test('a terminal without a graphics card says that a frame was not drawn and that a new color was not taken in', async () => {
  await withBoard(async (page) => {
    await openTerminal(page);
    await page.evaluate(() => {
      CanvasRenderingContext2D.prototype.putImageData = () => { throw new Error('acme'); };
      CanvasRenderingContext2D.prototype.drawImage = () => { throw new Error('acme'); };
    });
    await fireSessionData(page, SESSION_ID, 'QWZ\r\n');
    await expectFaults(page, 'terminal_view', ['frame_not_drawn']);

    await page.evaluate(() => { HTMLCanvasElement.prototype.getContext = () => null; });
    // An agent gives the terminal another background, so every letter has to be drawn again.
    await fireSessionData(page, SESSION_ID, '\x1b]11;#123456\x07');
    await expectFaults(page, 'terminal_view', ['frame_not_drawn', 'not_restyled']);
  }, ['--disable-webgl', '--disable-webgl2']);
});

test('a terminal that lost the graphics card says that there is no other canvas to go on with', async () => {
  await withBoard(async (page) => {
    await openTerminal(page);
    await page.evaluate(() => {
      HTMLCanvasElement.prototype.getContext = () => null;
      for (const context of (window as unknown as FaultWindow).__contexts) context.getExtension('WEBGL_lose_context')?.loseContext();
    });
    await expectFaults(page, 'terminal_view', ['no_canvas_left']);
  });
});

test('the graph says that a shader does not build', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => { WebGL2RenderingContext.prototype.getProgramParameter = () => false; });
    await page.getByTestId('knowledge-graph-button').click();
    await expectFaults(page, 'graph_view', ['shader_refused']);
  });
});

test('the graph says that it could not be put on a graphics card that came back', async () => {
  await withBoard(async (page) => {
    await page.getByTestId('knowledge-graph-button').click();
    await page.getByTestId('knowledge-graph-body').locator('canvas').first().waitFor({ state: 'visible', timeout: 10_000 });
    // The page also tries the graphics card out on canvases that nobody sees. Those stay as they are.
    const isOfTheGraph = '[data-testid="knowledge-graph-body"] canvas';
    await expect.poll(() => page.evaluate((selector) => (window as unknown as FaultWindow).__contexts
      .some((context) => (context.canvas as HTMLCanvasElement).matches(selector)), isOfTheGraph)).toBe(true);
    await page.evaluate(async (selector) => {
      WebGL2RenderingContext.prototype.createProgram = () => null as unknown as WebGLProgram;
      const context = (window as unknown as FaultWindow).__contexts.find((made) => (made.canvas as HTMLCanvasElement).matches(selector));
      if (!context) throw new Error('The graph has no context');
      const card = context.getExtension('WEBGL_lose_context');
      const lost = new Promise((resolve) => context.canvas.addEventListener('webglcontextlost', resolve, { once: true }));
      card?.loseContext();
      await lost;
      // The browser gives it back only after everybody has heard that it is gone.
      setTimeout(() => card?.restoreContext(), 0);
    }, isOfTheGraph);
    await expectFaults(page, 'graph_view', ['not_rebuilt']);
  });
});

test('the diff viewer says that a character was not measured and that the bar between the texts did not come', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => {
      Range.prototype.setStart = () => { throw new Error('acme'); };
      const appendChild = Node.prototype.appendChild;
      Node.prototype.appendChild = function <Child extends Node>(this: Node, child: Child): Child {
        if (child instanceof Element && child.classList.contains('monaco-sash')) throw new Error('acme');
        return Reflect.apply(appendChild, this, [child]) as Child;
      };
    });
    await openTask(page);
    await page.getByTestId('changes-toggle').click();
    // Only a wide viewer has two texts and a bar between them. Only letters of an uneven width are measured.
    await page.getByTestId('task-detail-maximize').click();
    await page.getByTestId('changes-expand').click();
    await page.locator('.monaco-diff-editor.side-by-side').waitFor({ state: 'visible', timeout: 10_000 });
    await expectFaults(page, 'diff_editor', ['place_not_measured', 'sash_not_shown']);
  });
});

test('dragging says that it cannot read where an element was moved to, and the card still moves', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => {
      const getPropertyValue = CSSStyleDeclaration.prototype.getPropertyValue;
      CSSStyleDeclaration.prototype.getPropertyValue = function (this: CSSStyleDeclaration, name: string) {
        return name === 'transform' ? 'acme(1px)' : Reflect.apply(getPropertyValue, this, [name]) as string;
      };
    });
    const card = page.locator('[data-swimlane-name="Executing"]').getByText(FREE_CARD).first();
    const target = page.locator('[data-swimlane-name="Planning"]');
    const [from, to] = [await card.boundingBox(), await target.boundingBox()];
    if (!from || !to) throw new Error('No place of the card or the column');
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(from.x + from.width / 2 + 10, from.y + from.height / 2, { steps: 3 });
    await page.locator('.drag-overlay').waitFor({ state: 'visible', timeout: 5000 });
    await page.mouse.move(to.x + to.width / 2, to.y + 80, { steps: 20 });
    await page.mouse.up();
    await expect(target.getByText(FREE_CARD).first()).toBeVisible();
    await expectFaults(page, 'drag', ['transform_unreadable']);
  });
});

test('a chart says that it could not measure its labels', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => {
      const setAttribute = Element.prototype.setAttribute;
      Element.prototype.setAttribute = function (this: Element, name: string, value: string) {
        if (this.id === 'recharts_measurement_span') throw new Error('acme');
        Reflect.apply(setAttribute, this, [name, value]);
      };
    });
    await page.getByTestId('usage-stats-button').click();
    await page.getByTestId('stats-page').waitFor({ state: 'visible', timeout: 10_000 });
    await expectFaults(page, 'charts', ['text_not_measured']);
  });
});

test('the canvas of a workflow says that one of its cards has no name', async () => {
  await withBoard(async (page) => {
    await page.evaluate(() => {
      const getAttribute = Element.prototype.getAttribute;
      Element.prototype.getAttribute = function (this: Element, name: string) {
        return name === 'data-id' ? null : Reflect.apply(getAttribute, this, [name]) as string | null;
      };
    });
    await openWorkflowOnPage(page, 'Usage budgets');
    await expectFaults(page, 'flow_canvas', ['card_without_name']);
  });
});
