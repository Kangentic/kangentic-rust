// Where in a board's page the server puts its script. The script itself is newer than 0.74.0: `newer/record.ts`.
import { beforeBodyEnd } from '../../../../src/artifact-viewer/board-height-reporter';

export const boardScript = {
  'before-body-end': {
    call: beforeBodyEnd,
    inputs: [['<body>é</body></html>', '<i>'], ['</body>one</BODY>two', '+'], ['no end \u{1f600}', '+'], ['', '+'], ['</body', '+']],
  },
};
