/** Which errors say that a part of the page could not be loaded. */
import { isChunkLoadError } from '../../../../../../src/renderer/utils/chunk-load-error';
import { each } from '../../../../utils/board/fixtures/record/helpers';

export const chunkLoadError = {
  'is-chunk-load-error': {
    call: (message: string) => isChunkLoadError(new Error(message)),
    inputs: each([
      '', 'Failed to fetch dynamically imported module: http://localhost:5173/x.tsx', 'error loading dynamically imported module', 'Importing a module script failed.', 'Failed to load module script', 'Loading chunk 42 failed',
      'Loading CSS chunk foo failed', 'Cannot read properties of undefined (reading map)', 'LOADİNG CHUNK', 'Failed to fetch',
    ]),
  },
};
