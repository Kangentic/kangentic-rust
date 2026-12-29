import { describe, expect, it } from 'vitest';
import { blank, dependenciesOf } from '../../scripts/port-safety.mjs';

describe('port-safety', () => {
  it('tells what only the tests of a crate use from the rest', () => {
    const manifest = '[dependencies]\nkangentic-a.workspace = true\nserde = "1"\n\n[target.\'cfg(windows)\'.dev-dependencies]\nkangentic-b = { workspace = true }\n\n[dev-dependencies]\nkangentic-a.workspace = true\nkangentic-pty.workspace = true\n';
    expect(dependenciesOf(manifest)).toEqual({ dependsOn: ['kangentic-a', 'kangentic-b', 'kangentic-pty'], onlyInTests: ['kangentic-b', 'kangentic-pty'] });
  });

  it('blanks comments, strings and characters, and keeps every place', () => {
    const text = "let a: &'static str = \"\\\"{\"; // }\nlet b = '\\'';";
    expect(blank(text)).toHaveLength(text.length);
    expect(blank(text)).not.toMatch(/[{}"]/);
    expect(blank('let c = r#"}"{"#; /* { /* } */ */ let d;')).toMatch(/^let c = +; +let d;$/);
  });
});
