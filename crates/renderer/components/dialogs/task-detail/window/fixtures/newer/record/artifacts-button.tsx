// The button of the Artifacts view by itself: its badge tells of the Designer while the view is closed.
import { playDrawn } from '../../record/draw';
import type { Step } from '../../../../../../../hooks/fixtures/record/page';
import { write } from '../../stand-ins/parts';
import { ArtifactsHeaderButton } from '../../../../../../../../../src/renderer/components/dialogs/task-detail/ArtifactsHeaderButton';

interface Shown { part: 'button'; open: boolean; designerState: string | null }
// The type of this repo's original does not know `asking` yet.
const button = playDrawn({ view: ({ open, designerState }: Shown) => <ArtifactsHeaderButton open={open} designerState={designerState as 'working' | 'waiting' | null} onToggle={() => write('toggled')} /> });
const scenes = [null, 'working', 'asking', 'waiting'].map((designerState): Step[] => [
  ['show', { part: 'button', open: false, designerState }], ['click', 'artifacts-view-toggle'], ['show', { part: 'button', open: true, designerState }], ['gone'],
]);

export default { 'artifacts-button': { call: button, inputs: scenes.map((played): [Step[]] => [played]) } };
