import { quoteBridgePath, type HookShell } from '../../../../../../../src/main/agent/shared/hook-utils';
import { resolveBridgeScript } from '../../../../../../../src/main/agent/shared/bridge-utils';
import { toForwardSlash } from '../../../../../../../src/main/shared/paths';
import { memory } from './computer';

// The original starts a script with node where the port starts the app's hook program, so both write `<script>` for that.

const SCRIPTS = ['event-bridge', 'status-bridge', 'background-shell-hint-bridge'];
const SHELLS: HookShell[] = ['sh-or-powershell', 'cmd', 'bare-tokens'];

const quoted = (script: string, shell: HookShell): string[] => {
  try {
    return [quoteBridgePath(toForwardSlash(resolveBridgeScript(script)), shell)];
  } catch {
    return []; // This shell cannot carry the path of the recorder.
  }
};

const withoutPrograms = (text: string): string => {
  let result = text;
  for (const script of SCRIPTS) {
    const paths = [...SHELLS.flatMap((shell) => quoted(script, shell)), toForwardSlash(resolveBridgeScript(script))];
    for (const head of paths.map((path) => `node ${path}`)) {
      result = result.replaceAll(JSON.stringify(head).slice(1, -1), `<${script}>`).replaceAll(head, `<${script}>`);
    }
  }
  return result;
};

/** The answer of the work and the files it left, with no program named. */
export const hooked = async <Result>(work: () => Result | Promise<Result>): Promise<Result> => {
  const result = await work();
  const { files } = memory() ?? { files: new Map<string, Buffer>() };
  for (const [path, bytes] of files) files.set(path, Buffer.from(withoutPrograms(bytes.toString('utf8'))));
  return result === undefined ? result : JSON.parse(withoutPrograms(JSON.stringify(result))) as Result;
};
