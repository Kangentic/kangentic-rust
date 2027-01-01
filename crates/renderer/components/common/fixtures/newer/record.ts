// What the desktop app draws in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement as h } from 'react';
import { pieces } from '../record/pieces';
import { ImagePreviewOverlay } from '../../../../../../src/renderer/components/dialogs/task-detail/ImagePreviewOverlay';

export default {
  'image-preview-overlay': {
    call: (url: string, filename: string) => pieces(drawn(h(ImagePreviewOverlay, { url, filename, onClose: () => {} }))),
    inputs: [['data:image/png;base64,AA', 'shot.png'], ['blob:pending-0', 'shot "1" & <2>.png']] as Array<[string, string]>,
  },
};
