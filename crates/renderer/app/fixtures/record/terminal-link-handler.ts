/** What a link that a program wrote into the terminal does on a click and on a hover. */
import { createTerminalLinkHandler } from '../../../../../src/renderer/utils/terminal-link-handler';
import { createTerminalLinkTargets } from '../../../../../src/renderer/utils/terminal-links/link-targets';
import type { LinkHover } from '../../../../../src/renderer/utils/terminal-links/link-tip';
import type { LinkClickTarget } from '../../../../../src/shared/types';

interface Click { ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }
const plain: Click = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
const clicks: Click[] = [plain, { ...plain, ctrlKey: true }, { ...plain, shiftKey: true }];
const uris = ['https://example.com/x', 'file:///etc/hosts', 'nothing', 'javascript:alert(1)', 'vscode://file/etc/hosts', 'https://', ''];

function driveHandler(clickOpens: LinkClickTarget, hasBrowser: boolean, claims: boolean): string[] {
  const log: string[] = [];
  const targets = createTerminalLinkTargets({
    getBrowser: () => (hasBrowser ? { open: (url) => { log.push(`kangentic ${url}`); } } : null),
    openExternal: (url) => { log.push(`default ${url}`); },
    readClickTarget: () => clickOpens,
  });
  const gesture = {
    noteLinkHover: (hover?: LinkHover) => { log.push(`hover ${JSON.stringify({ clientY: hover?.event.clientY, range: hover?.range, kind: hover?.kind, osc8Uri: hover?.osc8Uri })}`); },
    noteLinkLeave: () => { log.push('leave'); },
    opensOnRelease: (event: Click) => event.ctrlKey || event.metaKey || claims,
  };
  const handler = createTerminalLinkHandler(targets, gesture as never);
  for (const uri of uris) for (const click of clicks) handler.activate(click as never, uri, {} as never);
  handler.hover?.({ clientY: 7 } as never, 'https://example.com/x', { start: { x: 1, y: 2 }, end: { x: 3, y: 4 } });
  handler.leave?.({} as never, '', {} as never);
  return log;
}

export default {
  'terminal-link-handler': {
    call: driveHandler,
    inputs: [['default', true, true], ['kangentic', true, false], ['kangentic', false, true], ['default', false, true]],
  },
};
