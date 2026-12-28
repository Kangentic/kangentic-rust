// The first drawing of the parts that need no viewer. `tests/recorded/markup.rs` draws each with the same properties.
import { drawn } from '../../../../../../../../scripts/port-record-page';
import { pieces } from '../../../../forms/fixtures/record/pieces';
import type { ComponentProps, ReactElement } from 'react';
import type { DiffImageSide, ImageCompareMode } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/diff-content';
import { DiffViewOptionsMenu } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/DiffViewOptionsMenu';
import { ImageDiffView } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/ImageDiffView';
import { LineCommentField } from '../../../../../../../../src/renderer/components/dialogs/task-detail/changes/LineCommentField';

const nothing = () => {};
const markup = (element: ReactElement) => pieces(drawn(element));

type Layout = ComponentProps<typeof ImageDiffView>['layout'];
type Pictures = [original: DiffImageSide | null, modified: DiffImageSide | null, layout: Layout, mode: ImageCompareMode, scalable: boolean];

const picture = (name: string, size: number, width: number, height: number): DiffImageSide => ({ kind: 'image', size, dataUrl: `data:image/png;base64,${name}`, width, height });
const small = picture('AAAA', 900, 100, 50);
const large = picture('BBBB', 2_500_000, 120, 90);
const same = picture('CCCC', 900, 100, 50);
const tooLarge: DiffImageSide = { kind: 'too-large', size: 12_000_000 };
const pointer: DiffImageSide = { kind: 'lfs-pointer', size: 130 };
const undecodable: DiffImageSide = { kind: 'undecodable', size: 5 };
const unreadable: DiffImageSide = { kind: 'unreadable' };
const modes: ImageCompareMode[] = ['side-by-side', 'slider', 'overlay', 'diff'];

export default {
  'image-diff-view': {
    call: (...[original, modified, layout, mode, scalable]: Pictures) => markup(
      <ImageDiffView image={{ original, modified, fingerprints: {} }} layout={layout} mode={mode} onModeChange={nothing} scalable={scalable} />,
    ),
    inputs: [
      ...modes.flatMap((mode): Pictures[] => [[small, large, 'split', mode, false], [large, small, 'inline', mode, true], [small, same, 'split', mode, false]]),
      [null, small, 'split', 'slider', false], [large, null, 'inline', 'slider', true], [null, null, 'split', 'diff', false],
      [tooLarge, tooLarge, 'split', 'side-by-side', false], [null, tooLarge, 'split', 'overlay', false], [tooLarge, small, 'split', 'diff', false],
      [pointer, undecodable, 'inline', 'slider', false], [small, unreadable, 'split', 'side-by-side', false], [unreadable, null, 'split', 'side-by-side', false],
    ] as Pictures[],
  },
  'line-comment-field': {
    call: (top: number, left: number) => markup(<LineCommentField style={{ top, left }} onSend={() => Promise.resolve(true)} onClose={nothing} focusToken={0} />),
    inputs: [[40, 8]],
  },
  // Closed. What is in it belongs to a click, which the walk `viewer/options` does.
  'diff-view-options-menu': { call: () => markup(<DiffViewOptionsMenu />), inputs: [[]] },
};
