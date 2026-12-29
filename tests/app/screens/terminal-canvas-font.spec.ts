/**
 * The terminal draws its letters on a 2D canvas before they go to the graphics card. A canvas passes over a font
 * setting it cannot read and says nothing: it keeps its own 10px font, and the terminal shows tiny letters in cells of
 * the right size. Each system has its own web engine, so this also plays with `--webkit`.
 */
import { test, expect, type Page } from '@playwright/test';
import { fireSessionData, loadApp } from './helpers';

const SESSION_ID = 'sess-canvas-font';
const FONT_SIZE = 17;
const SCREEN_SCALE = 1.25;

// A screen between two whole scales, so the letters are drawn at a size with a fraction.
test.use({ deviceScaleFactor: SCREEN_SCALE });

/** One font the page gave a canvas, and what the canvas made of it. */
interface GivenFont { given: string; taken: string }

async function seed(page: Page): Promise<void> {
  await page.addInitScript(({ sessionId, fontSize }) => {
    interface SeedState {
      projects: object[]; swimlanes: object[]; sessions: object[]; DEFAULT_SWIMLANES: object[];
      config: { terminal: { fontSize: number } };
    }
    const holder = window as unknown as {
      __givenFonts: GivenFont[];
      __mockFirstOutputSessions: Record<string, boolean>;
      __mockPreConfigure: (configure: (state: SeedState) => { currentProjectId: string }) => void;
    };
    holder.__givenFonts = [];
    const font = Object.getOwnPropertyDescriptor(CanvasRenderingContext2D.prototype, 'font');
    if (!font?.get || !font.set) throw new Error('A canvas has no font to watch');
    const { get: read, set: write } = font;
    Object.defineProperty(CanvasRenderingContext2D.prototype, 'font', {
      ...font,
      set(this: CanvasRenderingContext2D, given: string) {
        write.call(this, given);
        holder.__givenFonts.push({ given, taken: read.call(this) as string });
      },
    });
    holder.__mockPreConfigure((state) => {
      const timestamp = new Date().toISOString();
      state.projects.push({ id: 'proj-canvas-font', name: 'Canvas Font', path: '/mock/canvas-font', github_url: null,
        default_agent: 'claude', last_opened: timestamp, created_at: timestamp });
      state.DEFAULT_SWIMLANES.forEach((lane, index) => {
        state.swimlanes.push(Object.assign({}, lane, { id: `lane-canvas-font-${index}`, position: index, created_at: timestamp }));
      });
      state.sessions.push({ id: sessionId, taskId: 'task-canvas-font', projectId: 'proj-canvas-font', pid: 7001,
        status: 'running', shell: 'bash', cwd: '/mock/canvas-font', startedAt: timestamp, exitCode: null });
      state.config.terminal.fontSize = fontSize;
      return { currentProjectId: 'proj-canvas-font' };
    });
    holder.__mockFirstOutputSessions = { [sessionId]: true };
  }, { sessionId: SESSION_ID, fontSize: FONT_SIZE });
}

/** The fonts letters were drawn with: they name a weight before the size, which the measuring of a cell does not. */
async function letterFonts(page: Page): Promise<GivenFont[]> {
  const fonts = await page.evaluate(() => (window as unknown as { __givenFonts: GivenFont[] }).__givenFonts);
  return fonts.filter(({ given }) => /^\s*(italic\s+)?(normal|bold|\d{3})\s/.test(given));
}

test('the canvas takes the size, the weight and the slant each letter is drawn with', async ({ page }) => {
  await loadApp(page, { beforeLoad: seed });
  await expect(page.locator('[data-testid="terminal-session-pane"] .xterm-screen')).toBeVisible();

  const kinds = (fonts: GivenFont[]) => ({
    plain: fonts.some(({ taken }) => !/italic|bold|700/.test(taken)),
    bold: fonts.some(({ taken }) => !taken.includes('italic') && /bold|700/.test(taken)),
    italic: fonts.some(({ taken }) => taken.includes('italic') && !/bold|700/.test(taken)),
  });
  // Output that lands during the mount's replay is dropped, so it is fired until its letters are drawn.
  await expect.poll(async () => {
    await fireSessionData(page, SESSION_ID, 'plain \x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m\r\n');
    return kinds(await letterFonts(page));
  }).toEqual({ plain: true, bold: true, italic: true });

  const size = (font: string) => Number(/([\d.]+)px/.exec(font)?.[1]);
  const wrong = (await letterFonts(page)).filter(({ taken }) => Math.abs(size(taken) - FONT_SIZE * SCREEN_SCALE) > 0.1);
  expect(wrong).toEqual([]);
});
