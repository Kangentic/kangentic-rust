// The text of each script the pane runs in the page. The part that installs the page layer stands in one recording
// alone, because every call of the layer begins with it.
import * as layer from '../../../../../../src/renderer/components/browser/annotations/annotationLayerScript';
import * as inspect from '../../../../../../src/renderer/components/browser/inspectScript';
// A name the original does not export.
const { LAYER_SOURCE } = layer as unknown as { LAYER_SOURCE: string };

export const layerSource = () => LAYER_SOURCE;

export const calls: Record<string, string> = {
  scroll: layer.ANNOTATION_LAYER_SCROLL_SCRIPT,
  nextBadgeClick: layer.ANNOTATION_LAYER_NEXT_BADGE_CLICK_SCRIPT,
  cancelBadgeWait: layer.ANNOTATION_LAYER_CANCEL_BADGE_WAIT_SCRIPT,
  clear: layer.ANNOTATION_LAYER_CLEAR_SCRIPT,
  afterPaint: layer.ANNOTATION_LAYER_AFTER_PAINT_SCRIPT,
};

function afterInstaller(script: string): string {
  if (!script.startsWith(LAYER_SOURCE)) throw new Error('a call of the layer begins with its installer');
  return script.slice(LAYER_SOURCE.length);
}

export const layerCall = (name: string) => afterInstaller(calls[name]);
export const renderCall = (state: layer.AnnotationLayerState) => afterInstaller(layer.renderAnnotationLayerScript(state));
export const hoverCall = layer.hoverAnnotationLayerScript;

const marks: Record<string, string> = {
  clear: inspect.MARK_HOVER_CLEAR_SCRIPT,
  hold: inspect.MARK_CAPTURE_HOLD_SCRIPT,
  release: inspect.MARK_CAPTURE_RELEASE_SCRIPT,
};
export const markScript = (name: string) => marks[name];
export const markNames = Object.keys(marks).map((name): [string] => [name]);

export const points: Array<[number, number]> = [[12.5, 40], [0, -3], [Number.NaN, Number.POSITIVE_INFINITY], [1 / 3, 1e21]];

const hover = { hoveredNumber: null, hoveredItemId: null };
export const states: Array<[layer.AnnotationLayerState]> = [
  [{ hidden: false, annotations: [], ...hover, barRect: null }],
  [{
    hidden: true,
    annotations: [
      {
        number: 1,
        emphasis: 'strong',
        items: [
          { id: 'e', kind: 'element', selector: 'button[data-testid="it\'s"]', role: undefined, name: 'Save "now"\n\u2028\ud83d\ude00', tag: 'button', testId: undefined },
          { id: 'd', kind: 'drawing', strokes: [[{ x: 1, y: 2.5 }, { x: 0.1, y: 1e-7 }], []] },
        ],
      },
      { number: 3, emphasis: 'faded', items: [{ id: 'f', kind: 'element', selector: '#a', role: 'link', name: '', tag: 'a', testId: 'go' }] },
    ],
    hoveredNumber: 3,
    hoveredItemId: 'd',
    barRect: { x: 1, y: 2 / 1.1, width: 300, height: 40 },
  }],
];
export const hovers: Array<[layer.AnnotationLayerHover]> = [[hover], [{ hoveredNumber: 2, hoveredItemId: 'a"b' }]];
