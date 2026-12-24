import { describe, expect, it } from 'vitest';
import { blank, findUnsafeTests } from '../../scripts/port-safety.mjs';

const crate = (text: string, name = 'kangentic-a', dependsOn: string[] = []) => ({ name, dependsOn, files: [{ file: `crates/${name}/src/lib.rs`, text }] });
const found = (...texts: string[]): string[] => findUnsafeTests(texts.map((text) => crate(text))).map(({ test }: { test: string }) => test);

describe('port-safety', () => {
  it('finds a test that starts a program, and leaves git and ignored tests alone', () => {
    expect(found('#[test]\nfn starts() { Command::new("claude").spawn(); }')).toEqual(['starts']);
    expect(found('#[tokio::test]\nasync fn starts() { tokio::process::Command::new(program).spawn(); }')).toEqual(['starts']);
    expect(found('#[test]\nfn git() { Command::new("git").arg("status"); }')).toEqual([]);
    expect(found('#[test]\n#[ignore = "needs the VM"]\nfn starts() { Command::new("claude").spawn(); }')).toEqual([]);
  });

  it('finds a test that ends a process', () => {
    expect(found('#[test]\nfn ends() { unsafe { TerminateProcess(handle, 1) }; }')).toEqual(['ends']);
    expect(found('#[test]\nfn ends() { libc::kill(pid, 9); }')).toEqual(['ends']);
    expect(found('use sysinfo::System;\n#[test]\nfn ends() { process.kill(); }')).toEqual(['ends']);
  });

  it('follows a test through a helper and through the type that does the work', () => {
    const real = 'struct SystemProcesses;\nimpl Processes for SystemProcesses { fn end(&self, pid: u32) { taskkill(pid); Command::new("taskkill"); } }\n';
    expect(found(`${real}#[test]\nfn uses_it() { reap(&SystemProcesses); }`)).toEqual(['uses_it']);
    expect(found(`${real}fn host() -> Host { Host::new(SystemProcesses) }\n#[test]\nfn uses_helper() { host().stop(); }`)).toEqual(['uses_helper']);
  });

  it('lets a test use a fake, whatever its methods are called', () => {
    expect(found('trait Processes { fn kill(&self); }\nimpl Processes for Fake { fn kill(&self) { self.log.push(1); } }\nfn reap(p: &dyn Processes) { p.kill(); }\n#[test]\nfn fake() { reap(&Fake); }')).toEqual([]);
  });

  it('follows a type from a crate it depends on, and from no other', () => {
    const owner = crate('pub struct SystemPty;\nimpl<T> SystemPty<T> where T: Fn() -> u8 { pub fn open() { CommandBuilder::new(shell); } }', 'kangentic-pty');
    const user = '#[test]\nfn opens() { SystemPty::open(); }';
    expect(findUnsafeTests([owner, crate(user, 'kangentic-b', ['kangentic-pty'])])).toHaveLength(1);
    expect(findUnsafeTests([owner, crate(user, 'kangentic-b')])).toHaveLength(0);
  });

  it('accepts a written reason, and not an empty one', () => {
    expect(found('// runs-here: starts only this test program\n#[test]\nfn own() { Command::new(exe).spawn(); }')).toEqual([]);
    expect(found('// runs-here:\n#[test]\nfn own() { Command::new(exe).spawn(); }')).toEqual(['own']);
  });

  it('does not read comments, strings or characters as code', () => {
    expect(found('#[test]\nfn text() { let a = "Command::new(x) {"; let b = r#"}"Command::new(y)"#; let c = \'{\'; /* Command::new(z) /* } */ */ }')).toEqual([]);
    const text = "let a: &'static str = \"\\\"{\"; // }\nlet b = '\\'';";
    expect(blank(text)).toHaveLength(text.length);
    expect(blank(text)).not.toMatch(/[{}"]/);
  });
});
