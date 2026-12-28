import { PATHS } from '../../../../../src/main/config/paths';
import { importCustomSound, readCustomSound } from '../../../../../src/main/notifications/custom-sound';
import type { NotificationEventKey } from '../../../../../src/shared/types';

const FOLDER = '/data/notification-sounds';
const inDataFolder = <Input extends unknown[], Answer>(call: (...input: Input) => Answer) => (...input: Input) => {
  PATHS.configDir = '/data';
  return call(...input);
};

export default {
  'custom-sound-imports': {
    platform: 'linux',
    files: { '/data/config.json': '{}', '/music/gong.wav': 'new', '/music/Gong é🚀.MP3': 'loud', '/music/a.b.ogg': 'ogg', '/music/notes.txt': 'text', '/music/noextension': 'x', '/music/.wav': 'hidden', '/music/folder.wav/inside': 'x', [`${FOLDER}/onAgentIdle.wav`]: 'old', [`${FOLDER}/onAgentIdle.m4a`]: 'older', [`${FOLDER}/onAgentIdle.wav.importing`]: 'left over', [`${FOLDER}/onPlanComplete.mp3`]: 'plan' },
    call: inDataFolder((event: string, source: string) => importCustomSound(event as NotificationEventKey, source)),
    inputs: [
      ...['/music/gong.wav', '/music/Gong é🚀.MP3', '/music/a.b.ogg', '/music/notes.txt', '/music/noextension', '/music/.wav', '/music/folder.wav', '/music/gone.wav', '/music/gone.txt', '', 'gone.m4a'].map((source): [string, string] => ['onAgentIdle', source]),
      ['onPlanComplete', '/music/gong.wav'], ['../../secret', '/music/gong.wav'], ['', '/music/gong.wav'],
    ] as [string, string][],
  },
  'custom-sound-reads': {
    platform: 'linux',
    files: { [`${FOLDER}/onAgentIdle.mp3`]: 'mp3', [`${FOLDER}/onAgentIdle.m4a`]: 'm4a' },
    call: inDataFolder(async (event: string) => {
      const bytes = await readCustomSound(event as NotificationEventKey);
      return bytes && Buffer.from(bytes).toString();
    }),
    inputs: ['onAgentIdle', 'onPlanComplete', '../../secret'].map((event): [string] => [event]),
  },
};
