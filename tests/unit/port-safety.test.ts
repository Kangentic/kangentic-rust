import { describe, expect, it } from 'vitest';
import { blank, dependenciesOf, findLostTests, findUnsafeTests } from '../../scripts/port-safety.mjs';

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

  it('knows the door that every end goes through', () => {
    expect(found('#[test]\nfn ends() { Fence::here().end(pid, None); }')).toEqual(['ends']);
    expect(found('fn stop() { Fence::here()\n    .hold_tree(pid); }\n#[test]\nfn ends() { stop(); }')).toEqual(['ends']);
    expect(found('#[test]\nfn ends() { let fence = Fence::around(&guard); fence.signal_group(pid, kill); }')).toEqual(['ends']);
    expect(found('#[test]\nfn asks() { Fence::here().is_of_a_preview(); }')).toEqual([]);
    expect(found('#[test]\nfn reads() { let at = found.end(); }')).toEqual([]);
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

  it('keeps what only the tests of a crate use away from the crates above it', () => {
    const manifest = '[dependencies]\nkangentic-a.workspace = true\nserde = "1"\n\n[target.\'cfg(windows)\'.dev-dependencies]\nkangentic-b = { workspace = true }\n\n[dev-dependencies]\nkangentic-a.workspace = true\nkangentic-pty.workspace = true\n';
    expect(dependenciesOf(manifest)).toEqual({ dependsOn: ['kangentic-a', 'kangentic-b', 'kangentic-pty'], onlyInTests: ['kangentic-b', 'kangentic-pty'] });
    const owner = crate('pub fn open() { CommandBuilder::new(shell); }', 'kangentic-pty');
    const middle = { ...crate('pub fn draws() { open(); }\n#[test]\nfn opens() { open(); }', 'kangentic-b', ['kangentic-pty']), onlyInTests: ['kangentic-pty'] };
    const above = crate('#[test]\nfn drawn() { draws(); }', 'kangentic-c', ['kangentic-b']);
    expect(findUnsafeTests([owner, middle, above]).map(({ test }) => test)).toEqual(['opens']);
  });

  it('accepts a written reason, and not an empty one', () => {
    expect(found('// runs-here: starts only this test program\n#[test]\nfn own() { Command::new(exe).spawn(); }')).toEqual([]);
    expect(found('// runs-here:\n#[test]\nfn own() { Command::new(exe).spawn(); }')).toEqual(['own']);
  });

  it('finds a test that listens on every network address, itself or through a helper', () => {
    expect(found('#[tokio::test]\nasync fn all() { for address in ["::", "0.0.0.0"] { Session::start(address).await; } }')).toEqual(['all']);
    expect(found('fn open() { TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)); }\nfn both() { open(); }\n#[test]\nfn helped() { both(); }')).toEqual(['helped']);
    expect(found('#[test]\n#[ignore = "needs the VM"]\nfn all() { bind("0.0.0.0:80"); }')).toEqual([]);
  });

  it('leaves loopback, a split path and a server that may listen everywhere alone', () => {
    expect(found('#[test]\nfn here() { TcpListener::bind("127.0.0.1:0"); }')).toEqual([]);
    expect(found('fn parts(name: &str) { name.split("::"); }\n#[test]\nfn splits() { parts("a::b"); }')).toEqual([]);
    expect(found('fn listen() { bind(Ipv6Addr::UNSPECIFIED); }\nimpl Server { fn start() { listen(); } }\n#[test]\nfn serves() { Server::start("127.0.0.1"); }')).toEqual([]);
  });

  it('does not read comments, strings or characters as code', () => {
    expect(found('#[test]\nfn text() { let a = "Command::new(x) {"; let b = r#"}"Command::new(y)"#; let c = \'{\'; /* Command::new(z) /* } */ */ }')).toEqual([]);
    const text = "let a: &'static str = \"\\\"{\"; // }\nlet b = '\\'';";
    expect(blank(text)).toHaveLength(text.length);
    expect(blank(text)).not.toMatch(/[{}"]/);
  });

  describe('test programs', () => {
    const lost = (manifest: string, files: Record<string, string>): string[] =>
      findLostTests([{ name: 'one', manifest, dependsOn: [], files: Object.entries(files).map(([file, text]) => ({ file: `crates/one/${file}`, text })) }]);
    const joined = 'autotests = false\n[[test]]\nname = "all"\npath = "tests/main.rs"\n';

    it('finds a file that has no line in the one program', () => {
      const files = { 'tests/main.rs': 'mod common;\nmod reads;\n#[path = "app/main.rs"]\nmod app;', 'tests/common/mod.rs': '', 'tests/reads.rs': '', 'tests/app/main.rs': 'mod fakes;', 'tests/app/fakes.rs': '' };
      expect(lost(joined, files)).toEqual([]);
      expect(lost(joined, { ...files, 'tests/writes.rs': '#[test] fn writes() {}' })).toEqual([expect.stringContaining('crates/one/tests/writes.rs: no test program has it')]);
      expect(lost(joined, { ...files, 'tests/main.rs': 'mod common;\n// mod reads;\n#[path = "app/main.rs"]\nmod app;' })).toEqual([expect.stringContaining('tests/reads.rs')]);
    });

    it('finds a file with the name of a module that lies elsewhere', () => {
      const files = { 'tests/main.rs': 'mod store;\nmod whole { mod inner; }', 'tests/store.rs': 'mod rows;', 'tests/store/rows.rs': '', 'tests/whole/inner.rs': '' };
      expect(lost(joined, files)).toEqual([]);
      expect(lost(joined, { ...files, 'tests/old/rows.rs': '#[test] fn never_runs() {}' })).toEqual([expect.stringContaining('tests/old/rows.rs')]);
      expect(lost(joined, { ...files, 'tests/inner.rs': '' })).toEqual([expect.stringContaining('tests/inner.rs')]);
      expect(lost(joined, { ...files, 'tests/rows.rs': '#[path = "store/rows.rs"]\nmod rows;' })).toEqual([expect.stringContaining('tests/rows.rs')]);
    });

    it('takes a file that the code of the crate or a test of another crate names', () => {
      const shared = { name: 'two', manifest: joined, dependsOn: [], files: [
        { file: 'crates/two/tests/main.rs', text: '#[path = "../../one/tests/common/clock.rs"]\nmod clock;' }] };
      const one = { name: 'one', manifest: joined, dependsOn: [], files: [
        { file: 'crates/one/src/lib.rs', text: '#[cfg(test)]\n#[path = "../tests/common/folders.rs"]\nmod folders;' }, { file: 'crates/one/tests/main.rs', text: '' },
        { file: 'crates/one/tests/common/folders.rs', text: '' }, { file: 'crates/one/tests/common/clock.rs', text: '' }] };
      expect(findLostTests([one, shared])).toEqual([]);
      expect(findLostTests([one])).toEqual([expect.stringContaining('common/clock.rs')]);
    });

    it('takes a file that a path names, and a program of its own', () => {
      const files = { 'tests/main.rs': '#[path = "common/folders.rs"]\nmod places;', 'tests/common/folders.rs': '', 'tests/german.rs': '' };
      expect(lost(`${joined}[[test]]\nname = "german"\npath = "tests/german.rs"\n`, files)).toEqual([]);
    });

    it('asks for one program when a crate has three', () => {
      expect(lost('', { 'tests/a.rs': '', 'tests/b.rs': '' })).toEqual([]);
      expect(lost('', { 'tests/a.rs': '', 'tests/b.rs': '', 'tests/c/main.rs': '' })).toEqual([expect.stringContaining('one: 3 test programs')]);
    });
  });
});
