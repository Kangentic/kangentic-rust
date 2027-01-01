// What the originals of the Browser pane answer. tests/ asks the port the same.
// First, so that the page of the plays takes the place of the one it makes. Both have to be there before any
// original loads.
import '../../../../../scripts/port-record-page';
import * as plays from './record/plays';
import { markupRecordings } from './record/markup';
import { modelInputs, runModel } from './record/model';
import { browserBadgeKind } from '../../../../../src/renderer/components/browser/browser-badge-kind';
import { normalizeUrl } from '../../../../../src/renderer/components/browser/BrowserEmptyState.utils';
import { resolveBrowserUrl } from '../../../../../src/renderer/components/browser/browser-url-resolution';
import { samePage, sessionFromDraft, sessionToDraft, strokeJoinsDrawing } from '../../../../../src/renderer/components/browser/annotations/annotation-model';
import { draftInputs, line } from './record/model';
import * as scripts from './record/scripts';
import { hoverAtPointScript, pickAtPointScript } from '../../../../../src/renderer/components/browser/inspectScript';
import { focusGuard } from './record/focus-guard';

const task = 'http://task.example.com/';
const project = 'http://project.example.com/';

export default {
  ...markupRecordings,
  model: { call: runModel, inputs: modelInputs },
  draft: { call: (draft: Parameters<typeof sessionFromDraft>[0]) => sessionToDraft(sessionFromDraft(draft)), inputs: draftInputs },
  'stroke-joins': {
    call: strokeJoinsDrawing,
    inputs: [
      [line(124, 100, 200, 100), [line(0, 100, 100, 100)]],
      [line(125, 100, 200, 100), [line(0, 100, 100, 100)]],
      // Close to the ink between two points, which does not count.
      [line(50, 101, 50, 300), [line(0, 100, 100, 100)]],
      [line(117, 117, 300, 300), [line(0, 0, 0, 0), line(100, 100, 101, 100)]],
      [[], [line(0, 0, 1, 1)]],
      [line(0, 0, 1, 1), []],
      [line(0, 0, 1, 1), [[]]],
    ],
  },
  'same-page': {
    call: samePage,
    inputs: [['http://a/', 'http://a/#x'], ['http://a/#y', 'http://a/#x#z'], ['http://a/?q', 'http://a/'], ['', '#a'], ['', '']],
  },
  'badge-kind': {
    call: browserBadgeKind,
    inputs: [undefined, 'crashed', 'out-of-memory'].flatMap((crash) => [[crash, false], [crash, true]]),
  },
  'resolve-url': {
    call: resolveBrowserUrl,
    inputs: [task, '', null].flatMap((override) => [project, '', null].map((fallback) => [override, fallback])),
  },
  'annotation-plays': { call: plays.annotations, inputs: plays.annotationPlays },
  'url-plays': { call: plays.urls, inputs: plays.urlPlays },
  'drawing-plays': { call: plays.drawing, inputs: plays.drawingPlays },
  'picture-plays': { call: plays.picture, inputs: plays.picturePlays },
  'closing-plays': { call: plays.closing, inputs: plays.closingPlays },
  'chorded-stroke': { call: plays.chorded, inputs: plays.chordedInputs },
  'layer-source': { call: scripts.layerSource, inputs: [[]] },
  'layer-calls': { call: scripts.layerCall, inputs: Object.keys(scripts.calls).map((name): [string] => [name]) },
  'layer-render': { call: scripts.renderCall, inputs: scripts.states },
  'layer-hover': { call: scripts.hoverCall, inputs: scripts.hovers },
  'mark-scripts': { call: scripts.markScript, inputs: scripts.markNames },
  'pick-at-point': { call: pickAtPointScript, inputs: scripts.points },
  'hover-at-point': { call: hoverAtPointScript, inputs: scripts.points },
  'normalize-url': {
    call: normalizeUrl,
    inputs: [
      '', '   ', 'localhost:3000', 'example.com', '127.0.0.1:8080', 'https://example.com', 'http://localhost:5173', 'https://example.com/page?q=1',
      'ftp://files.example.com', 'hello world', '  https://example.com  ', '\u00a0\ufefflocalhost:3000\n', 'HTTPS://Example.COM/A b', 'http:/one-slash',
      'http://', 'https://', 'http://[::1]:80/x', '[::1]', 'localhost:99999', 'user:word@example.com/a', 'http://example.com:80/../a/./b', 'example.com/a\\b',
      'file:///c:/a', 'javascript:alert(1)', 'about:blank', 'b\u00fccher.example/\u00fc?\u00fc#\u00fc', 'http://1.2.3', 'http://0x7f.1/', 'a%20b.com', '#a', '?a', '/a', '\u00e9',
      'http://exa\tmple.com/', 'http://a.b.c.:8080', 'http://example.com/%zz', '\u4f8b\u3048.jp', 'http://-a.com', 'http://a_b.com', 'http://a..b', 'https://example.com:443/?a=\'"<>`',
    ].map((typed): [string] => [typed]),
  },
  ...focusGuard,
};
