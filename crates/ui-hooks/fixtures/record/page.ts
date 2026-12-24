/** The page the originals run in. Import this before any original: some of them read `window` while they load. */
import { i18n } from '@lingui/core';
import { compileMessage } from '@lingui/message-utils/compileMessage';

export const electronAPI: Record<string, unknown> = { platform: process.platform };
Object.assign(globalThis, { window: globalThis, electronAPI });

// English, read from the code as the app does when a catalog has no entry.
i18n.setMessagesCompiler(compileMessage);
i18n.loadAndActivate({ locale: 'en', messages: {} });
