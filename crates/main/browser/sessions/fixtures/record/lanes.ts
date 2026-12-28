// Which address a Design agent's page may keep, and which pages a stopped server takes with it.
import { isOnServer, isWebUrl } from '../../../../../../src/main/browser/design-browser';

const served = 'http://127.0.0.1:7123/demo/?view=board';

export default {
  'is-web-url': {
    call: isWebUrl,
    inputs: [
      'http://localhost', 'https://example.com/a?b#c', 'HTTP://Example.com', ' http://localhost ', 'about:blank', 'chrome-error://chromewebdata/', 'file:///repo/a.html', 'not a url', '', null,
      'http://', 'http://127.0.0.1:{{port}}/', 'ws://localhost', 'blob:http://localhost/1',
    ].map((url) => [url] as [string | null]),
  },
  'is-on-server': {
    call: isOnServer,
    inputs: [
      [served, served], ['http://127.0.0.1:7123/settings', served], ['http://localhost:7123/settings', served], ['http://[::1]:7123/', served], ['https://localhost:7123/', served],
      ['https://example.com/pricing', served], ['http://127.0.0.1:7124/board', served], ['http://example.com:7123/', served], [null, served], ['about:blank', served], [served, 'http://127.0.0.1:{{port}}/'],
      ['http://localhost/', 'http://127.0.0.1:80/'], ['https://localhost/', 'http://127.0.0.1:443/'], ['https://localhost/', 'http://127.0.0.1/'],
      ['https://example.com:443/a', 'https://example.com/b'], ['http://example.com/', 'https://example.com/'], ['http://EXAMPLE.com/', 'http://example.com/'],
    ] as [string | null, string][],
  },
};
