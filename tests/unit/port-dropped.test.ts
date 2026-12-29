import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { findAllDrops, findDrops } from '../../scripts/port-dropped.mjs';
import { readCrates } from '../../scripts/port-safety.mjs';

interface Place { file: string; line: number; shown: string; kind?: string; hasReason: boolean }
const FILE = 'crates/a/src/lib.rs';
const places = (text: string, inPage = false): Place[] => findDrops({ file: FILE, text, inPage });
const isSilent = ({ kind, hasReason }: Place) => !kind && !hasReason;
/** The lines that throw a result away without a word. */
const silent = (text: string, inPage = false) => places(text, inPage).filter(isSilent).map(({ line }) => line);

describe('port-dropped', () => {
  it('finds each way to throw a result away', () => {
    expect(silent('fn a() {\n    let _ = fs::remove_file(path);\n}')).toEqual([2]);
    expect(silent('fn a() {\n    let _: Result<()> = remove(path);\n}')).toEqual([2]);
    expect(silent('fn a() {\n    _ = remove(path);\n}')).toEqual([2]);
    expect(silent('fn a() {\n    child.kill().ok();\n}')).toEqual([2]);
    expect(silent('fn a() {\n    child\n        .kill(|| { stop(); })\n        .ok();\n}')).toEqual([2]);
    expect(silent('fn a() {\n    unsafe { free(it) }.ok();\n}')).toEqual([2]);
    expect(silent('fn a() {\n    let _ = done.await;\n}')).toEqual([2]);
    expect(silent('fn a() {\n    match b() {\n        Ok(c) => c,\n        Err(_) => {}\n    }\n}')).toEqual([4]);
    expect(silent('fn a() {\n    match b() {\n        Ok(_) | Err(_) => (),\n    }\n}')).toEqual([3]);
    expect(silent('fn a() {\n    match b() {\n        Ok(c) => c,\n        Err(_) if late => {}\n    }\n}')).toEqual([4]);
    expect(silent('fn a() {\n    drop(pane.send(session, "Page.enable", json!({})));\n}')).toEqual([2]);
    expect(silent('fn a() {\n    match b {\n        C => drop(pane.send(turned(wheel))),\n    }\n}')).toEqual([3]);
  });

  it('leaves alone what is no error that goes', () => {
    expect(places('fn a() { let kept = read().ok(); }')).toEqual([]);
    expect(places('fn a() { self.kept = read(1).ok(); }')).toEqual([]);
    expect(places('fn a() { *kept.borrow_mut() = read(1).ok(); }')).toEqual([]);
    expect(places('fn a() { return read().ok(); }')).toEqual([]);
    expect(places('fn a() { let _ = (shown, &other.0); let _ = guard; }')).toEqual([]);
    expect(places('fn a() { let _ = use_live(shown()); }')).toEqual([]);
    expect(places('fn a() -> Result<()> { let _ = read()?; }')).toEqual([]);
    expect(places('fn a() { select! { _ = late.recv() => stop(), _ = b() => {} } }')).toEqual([]);
    expect(places('fn a() { drop(guard); drop(work.start()); let _guard = lock(it); }')).toEqual([]);
    expect(places('fn a() { let words = "let _ = b();"; }\n// let _ = c();')).toEqual([]);
  });

  it('takes a comment as the reason: above, above a group, on the line or in the arm', () => {
    expect(silent('fn a() {\n    // It is gone already.\n    let _ = remove(path);\n}')).toEqual([]);
    expect(silent('fn a() {\n    // They are gone already.\n    let _ = remove(one);\n    let _ = remove(\n        two,\n    );\n    three.kill().ok();\n}')).toEqual([]);
    expect(silent('fn a() {\n    let _ = remove(path); // It is gone already.\n}')).toEqual([]);
    expect(silent('fn a() {\n    match b() {\n        Ok(c) => c,\n        Err(_) => {\n            // The next look finds it.\n        }\n    }\n}')).toEqual([]);
    expect(silent('fn a() {\n    // It is gone already.\n    #[cfg(windows)]\n    let _ = remove(path);\n}')).toEqual([]);
  });

  it('takes no other comment for one', () => {
    expect(silent('fn a() {\n    // About the next line.\n    b();\n    let _ = remove(path);\n}')).toEqual([4]);
    expect(silent('fn a() {\n    // It is gone already.\n    let _ = remove(one);\n\n    let _ = remove(two);\n}')).toEqual([5]);
    expect(silent('fn a() {\n    // SAFETY: the handle is our own.\n    let _ = unsafe { stop(it) };\n}')).toEqual([3]);
    expect(silent('fn a() {\n    // It has ended then. SAFETY: the handle is our own.\n    let _ = unsafe { stop(it) };\n}')).toEqual([]);
    expect(silent('fn a() {\n    //\n    let _ = remove(path);\n}')).toEqual([3]);
    expect(silent('fn a() {\n    let _ = open("https://example.com/a b");\n}')).toEqual([2]);
  });

  it('knows a channel by its type, and not by the name of the method', () => {
    expect(silent('struct A { tell: mpsc::UnboundedSender<u8> }\nimpl A { fn b(&self) { let _ = self.tell.send(1); } }')).toEqual([]);
    expect(silent('async fn a() { let (tell, told) = oneshot::channel(); let _ = tell.send(1); let _ = told.await; }')).toEqual([]);
    expect(silent('fn a(mail: &Mail) { let _ = mail.send(letter); }')).toEqual([1]);
    expect(silent('async fn a(tell: Request) { let _ = tell.send().await; }')).toEqual([1]);
    // The type is that of another name.
    expect(silent('fn a(mail: &Mail, tell: Sender<u8>) { let _ = mail.send(letter); }')).toEqual([1]);
    expect(silent('fn a(tell: Arc<Mutex<HashMap<u8, Sender<u8>>>>, mail: &Mail) { drop(tell.send(1)); }')).toEqual([]);
    expect(silent('struct A(Mail, Sender<u8>);\nimpl A { fn b(&self) { let _ = self.0.send(1); } }')).toEqual([2]);
    expect(silent('struct A(Fn(u8) -> u8, Sender<u8>);\nimpl A { fn b(&self) { let _ = self.1.send(1); } }')).toEqual([]);
    // A full queue is not one whose other end has gone.
    expect(silent('fn a(tell: Sender<u8>) { let _ = tell.try_send(1); }')).toEqual([1]);
  });

  it('knows a cell that is set once, and a text in memory', () => {
    expect(silent('struct A(OnceLock<u8>);\nimpl A { fn b(&self) { let _ = self.0.set(1); } }')).toEqual([]);
    expect(silent('struct A { app: OnceCell<App> }\nimpl A { fn b(&self) { let _ = self.app.set(app); } }')).toEqual([]);
    expect(silent('struct A { store: Store }\nimpl A { fn b(&self) { let _ = self.store.set(1); } }')).toEqual([2]);
    expect(silent('struct A { store: Store, app: OnceCell<App> }\nimpl A { fn b(&self) { let _ = self.store.set(1); } }')).toEqual([2]);
    expect(silent('use std::fmt::{self, Write as _};\nfn a() { let _ = write!(text, "{b}"); }')).toEqual([]);
    expect(silent('use std::io::Write;\nfn a() { let _ = write!(file, "{b}"); }')).toEqual([2]);
    expect(silent('use std::fmt::Write as _;\nuse std::io::{self, Write as _};\nfn a() { let _ = writeln!(file, "{b}"); }')).toEqual([3]);
  });

  it('knows the calls of the browser in a page only', () => {
    for (const call of ['style.set_property("left", at)', 'element.class_list().remove_1("a")', 'element.focus()', 'window.add_event_listener_with_callback("blur", &heard)', 'window.request_animation_frame(&draw)']) {
      expect([call, silent(`fn a() { let _ = ${call}; }`, true)]).toEqual([call, []]);
      expect([call, silent(`fn a() { let _ = ${call}; }`)]).toEqual([call, [1]]);
    }
    expect(silent('fn a() { let _ = storage.set_item("a", b); }', true)).toEqual([1]);
  });

  it('knows a handle that goes back to Windows, and no other call of it', () => {
    expect(silent('fn a() { let _ = unsafe { CloseHandle(it) }; }')).toEqual([]);
    expect(silent('fn a() { let _ = unsafe { TerminateProcess(it, 1) }; }')).toEqual([1]);
  });

  it('leaves out tests and what only checks the port', () => {
    const drop = 'fn a() { let _ = remove(path); }';
    const crate = (name: string, files: Record<string, string>) => ({ name, manifest: '', files: Object.entries(files).map(([file, text]) => ({ file: `crates/${name}/${file}`, text })) });
    const found = findAllDrops([
      crate('a', {
        'src/lib.rs': `${drop}\n#[cfg(test)]\nmod checks;\n#[cfg(test)]\nmod inline { fn b() { c(); let _ = remove(path); } }`,
        'src/checks.rs': drop, 'src/checks/more.rs': drop, 'src/b_tests.rs': drop, 'src/c.rs': drop, 'tests/main.rs': drop, 'examples/d.rs': drop,
      }),
      crate('port-tools/b', { 'src/lib.rs': drop }),
    ]) as Place[];
    expect(found.map(({ file, line }) => `${file}:${line}`)).toEqual(['crates/a/src/lib.rs:1', 'crates/a/src/c.rs:1']);
  });

  it('holds for the whole workspace, and finds a new place in it', () => {
    const crates = readCrates(path.resolve(import.meta.dirname, '../..'));
    const all = findAllDrops(crates) as Place[];
    // A pattern that no longer matches would find nothing, and pass.
    expect(all.length).toBeGreaterThan(900);
    expect(all.filter(isSilent).map(({ file, line, shown }) => `${file}:${line}: ${shown}`)).toEqual([]);
    const target = crates.find(({ name }: { name: string }) => name === 'kangentic-config');
    const added = { ...target, files: [...target.files, { file: 'crates/main/config/src/new.rs', text: 'fn a() { let _ = fs::write(path, text); }' }] };
    expect((findAllDrops([added]) as Place[]).filter(isSilent)).toHaveLength(1);
  });
});
