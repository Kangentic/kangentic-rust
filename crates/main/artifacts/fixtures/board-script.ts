// The script that the server puts into each board, and where in the page it goes.
import { beforeBodyEnd, boardHeightReporter } from '../../../../src/artifact-viewer/board-height-reporter';

export const boardScript = {
  'board-height-reporter': {
    call: boardHeightReporter,
    inputs: [['http://127.0.0.1:4100'], ['*', { gestures: true }], ['http://127.0.0.1:4100', { gestures: false }], ['</script>\u2028\u2029\b\f\n\r\t\0"\\\u0001\u{1f600}']],
  },
  'before-body-end': {
    call: beforeBodyEnd,
    inputs: [['<body>é</body></html>', '<i>'], ['</body>one</BODY>two', '+'], ['no end \u{1f600}', '+'], ['', '+'], ['</body', '+']],
  },
};
