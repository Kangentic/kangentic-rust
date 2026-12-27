import { describe, expect, it } from 'vitest';
import {
  GIGABYTE, KEEP_FREE, LINES, STEADY_FOR, TO_START, TRY_MORE_AFTER, archiveRecord, asDefines, buildSettings, checkContainer, commandsFor, compareFiles, expectedSettings, freeOf,
  mayGiveBack, mayTryMore, nextStep, nextTime, readArguments, readSettings, shortagesOf, steadySince, withMoreRoom, wrongSettings, youngestAge,
} from '../../scripts/port-chromium/plan.mjs';
import { FILES, mediaArguments } from '../../scripts/port-chromium/media.mjs';

describe('the version', () => {
  it('is named down to the commit, for everything that is downloaded', () => {
    for (const line of Object.values(LINES)) {
      for (const commit of [line.frameworkCommit, line.chromiumCommit, line.depotTools]) expect(commit).toMatch(/^[0-9a-f]{40}$/);
      expect(line.automate).toMatch(/^[0-9a-f]{64}$/);
      expect(line.chromium).toContain(`.${line.branch}.`);
      expect(line.framework.split('.')[0]).toBe(line.chromium.split('.')[0]);
    }
  });
});

describe('the settings', () => {
  it('turn on both formats', () => {
    expect(asDefines(buildSettings())).toContain('proprietary_codecs=true ffmpeg_branding=Chrome');
  });

  it('are read back from GN, and another value is named', () => {
    const listed = Object.entries(expectedSettings()).map(([name, value]) => (name === 'ffmpeg_branding' ? `${name} = "${value}"` : `${name} = ${value}`)).join('\r\n');
    expect(wrongSettings(readSettings(listed), expectedSettings())).toEqual([]);
    expect(wrongSettings(readSettings(listed.replace('"Chrome"', '"Chromium"')), expectedSettings())).toEqual(['ffmpeg_branding is Chromium and should be Chrome']);
    expect(wrongSettings({}, { proprietary_codecs: 'true' })).toEqual(['proprietary_codecs is not there and should be true']);
  });
});

describe('the packed files', () => {
  it('are compared without the name of the archive', () => {
    const project = ['cef_1/', 'cef_1/Release/', 'cef_1/Release/libcef.so', 'cef_1/README.txt\r'];
    expect(compareFiles(['cef_2/Release/libcef.so', 'cef_2/README.txt', ''], project)).toEqual({ missing: [], added: [] });
    expect(compareFiles(['cef_2/README.txt', 'cef_2/more.txt'], project)).toEqual({ missing: ['Release/libcef.so'], added: ['more.txt'] });
  });

  it('carry the version the crate asks for, and say whose build they are', () => {
    const { name, type } = archiveRecord({ line: 156, system: 'linux64', archive: 'cef_binary_156.0.35+g1_linux64_minimal.tar.bz2', sha1: 'abc' });
    expect(type).toBe('minimal');
    expect(name).toBe('cef_binary_156.0.31+own-build-of-156.0.35+chromium-156.0.8078.149_linux64_minimal.tar.bz2');
  });
});

describe('a build that runs beside others', () => {
  const after = (minutes: number) => minutes * 60_000;

  it('goes on while enough is free, and after a pause only with a little more', () => {
    expect(nextStep({ free: KEEP_FREE, pausedFor: undefined })).toBe('run');
    expect(nextStep({ free: KEEP_FREE, pausedFor: after(1) })).toBe('hold');
    expect(nextStep({ free: 16 * GIGABYTE, pausedFor: after(4) })).toBe('run');
  });

  it('pauses below that, and ends when the pause does not help', () => {
    const free = KEEP_FREE - 1;
    expect(nextStep({ free, pausedFor: undefined })).toBe('hold');
    expect(nextStep({ free, pausedFor: 0 })).toBe('hold');
    expect(nextStep({ free, pausedFor: after(3) })).toBe('end');
  });

  it('ends at once when hardly anything is left', () => {
    for (const pausedFor of [undefined, after(1)]) expect(nextStep({ free: 8 * GIGABYTE - 1, pausedFor })).toBe('end');
  });

  it('counts its ends for want of memory over new starts of the script, and no other end', () => {
    const kept = [['compile', 'short'], ['compile', 'more'], ['pack', 'short'], ['compile', true], ['compile', 'short'], ['compile']].map(([step, stopped]) => JSON.stringify({ step, stopped }));
    expect(shortagesOf(`${kept.join('\n')}\n`, 'compile')).toBe(2);
    expect(shortagesOf('', 'compile')).toBe(0);
  });

  it('gets a job more only after five minutes with room for one, and never more than it may', () => {
    const run = { lowest: 16 * GIGABYTE, runFor: TRY_MORE_AFTER, jobs: 2, most: 6 };
    expect(mayTryMore(run)).toBe(true);
    for (const other of [{ lowest: 16 * GIGABYTE - 1 }, { runFor: TRY_MORE_AFTER - 1 }, { jobs: 6 }]) expect(mayTryMore({ ...run, ...other })).toBe(false);
  });
});

describe('a link that ended at its own limit', () => {
  it('goes on once, with fewer processors and swap, and only when memory was the reason', () => {
    const wishes = readArguments(['build']);
    const next = withMoreRoom(wishes, 1);
    expect(next).toMatchObject({ processors: 4, swap: 40, jobs: wishes.jobs });
    expect(withMoreRoom(next, 1)).toBeUndefined();
    expect(withMoreRoom(wishes, 0)).toBeUndefined();
  });
});

describe('the start of a build', () => {
  it('waits for a time of the day, also over midnight', () => {
    const at = (day: number, hours: number, minutes: number) => new Date(2026, 11, day, hours, minutes).getTime();
    expect(nextTime('23:30', at(26, 19, 40))).toBe(at(26, 23, 30));
    expect(nextTime('0:15', at(26, 23, 30))).toBe(at(27, 0, 15));
    for (const clock of ['24:00', '23.30', 'late']) expect(() => readArguments(['build', '--not-before', clock])).toThrow('23:30');
  });

  const free = TO_START;

  it('counts the smaller one of what Windows can promise and the free chips', () => {
    expect(freeOf('85169764 22034276\r')).toBe(22034276 * 1024);
    expect(freeOf('20000000 22034276')).toBe(20000000 * 1024);
    for (const line of ['', '85169764', 'Get-CimInstance : no']) expect(freeOf(line)).toBeUndefined();
  });

  it('waits for five minutes without a break', () => {
    const since = steadySince({ free, youngest: undefined, since: undefined, now: 1000 });
    expect(since).toBe(1000);
    expect(steadySince({ free, youngest: undefined, since, now: 1000 + STEADY_FOR })).toBe(1000);
    expect(steadySince({ free: free - 1, youngest: undefined, since, now: 5000 })).toBeUndefined();
  });

  it('waits for a test container that has not taken its memory yet, as on the day the computer crashed', () => {
    expect(steadySince({ free, youngest: 25_000, since: 1000, now: 200_000 })).toBeUndefined();
    expect(steadySince({ free, youngest: 3 * 60_000, since: 1000, now: 200_000 })).toBe(1000);
  });

  it('takes the age of the newest container, and of one that was made and not started', () => {
    const now = Date.parse('2026-12-26T23:50:00Z');
    const old = { Created: '2026-12-26T23:00:00.123456789Z', State: { StartedAt: '2026-12-26T23:01:00Z' } };
    expect(youngestAge([], now)).toBeUndefined();
    expect(youngestAge([old, { Created: '2026-12-26T23:49:35Z', State: { StartedAt: '0001-01-01T00:00:00Z' } }], now)).toBe(25_000);
    expect(youngestAge([{ ...old, State: { StartedAt: '2026-12-26T23:49:00Z' } }], now)).toBe(60_000);
  });
});

describe('the file cache of WSL', () => {
  it('goes only while nothing of the owner runs in there', () => {
    const ours = { systems: ['docker-desktop', 'kangentic-port-chromium'], containers: ['kangentic-port-box'] };
    expect(mayGiveBack(ours)).toBe(true);
    expect(mayGiveBack({ ...ours, systems: [...ours.systems, 'Ubuntu'] })).toBe(false);
    expect(mayGiveBack({ ...ours, containers: ['postgres'] })).toBe(false);
  });
});

describe('the command line', () => {
  it('starts with two jobs on the extended line, and goes up to six', () => {
    expect(readArguments(['compile'])).toMatchObject({ command: 'compile', line: 156, jobs: 2, most: 6, system: 'linux' });
  });

  it('takes at most half of the processors', () => {
    expect(readArguments(['compile', '--jobs', '16'], { processors: 32 }).jobs).toBe(16);
    for (const option of ['--jobs', '--most', '--processors']) expect(() => readArguments(['compile', option, '17'], { processors: 32 })).toThrow('1 to 16');
  });

  it.each([[[]], [['link']], [['fetch', '--line']], [['fetch', 'line', '156']], [['fetch', '--command', 'x']], [['fetch', '--line', '1']], [['commands', '--system', 'bsd']], [['compile', '--jobs', 'many']]])(
    'refuses %j', (words: string[]) => { expect(() => readArguments(words)).toThrow('port-chromium'); },
  );
});

describe('the container of the checks', () => {
  it('has no network, no rights, and no folder of this computer', () => {
    const words = checkContainer({ image: 'kangentic-port-box:abc', engine: 'own', commit: 'abc', checks: ['media'] });
    expect(words[words.indexOf('--network') + 1]).toBe('none');
    expect(words[words.indexOf('--cap-drop') + 1]).toBe('ALL');
    expect(words.filter((word: string) => word === '--mount')).toHaveLength(1);
    expect(words.join(' ')).not.toMatch(/--privileged|type=bind|docker\.sock| -v /);
  });

  it('plays only checks it knows', () => {
    expect(readArguments(['check'])).toMatchObject({ engine: 'own' });
    expect(readArguments(['check', 'project', 'media']).checks).toEqual(['media']);
    for (const words of [['check', 'theirs'], ['check', 'own', 'media; true']]) expect(() => readArguments(words)).toThrow('port-chromium');
  });
});

describe('the commands for the other systems', () => {
  it.each(['windows', 'macos'])('build the same commit with both formats on %s', (system: string) => {
    const commands = commandsFor(system).join('\n');
    expect(commands).toContain('proprietary_codecs=true ffmpeg_branding=Chrome');
    expect(commands).toContain(`--checkout=${LINES[156].frameworkCommit}`);
  });

  it('build a Mac for both processors', () => {
    const commands = commandsFor('macos').join('\n');
    expect(commands).toContain('--arm64-build');
    expect(commands).toContain('--x64-build');
  });
});

describe('the files that are played', () => {
  it('have a sound each, and a picture where the name says so', () => {
    for (const name of Object.keys(FILES)) {
      const words = mediaArguments(name, 'there');
      expect(words).toContain('[a]');
      expect(words.includes('[v]')).toBe(!name.startsWith('aac'));
      expect(words.at(-1)).toBe('there');
    }
  });
});
