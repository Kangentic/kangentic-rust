import { describe, expect, it } from 'vitest';
import { withoutComments } from '../../scripts/port-read.mjs';

describe('port-read', () => {
  it('drops comments and empty lines, and keeps the indent', () => {
    expect(withoutComments('/** Why. */\n// one\nconst a = 1; // two\n\n\nfunction f() {\n  /* three */\n  return a;\n}\n', false))
      .toBe('const a = 1;\nfunction f() {\n  return a;\n}\n');
  });

  it('keeps text that only looks like a comment', () => {
    const code = "const url = 'https://a.b/*c*/';\nconst pattern = /\\/\\/x/;\nconst text = `// ${url /* gone */} /* kept */\n\n  end`;\n";
    expect(withoutComments(code, false)).toBe(code.replace('/* gone */', ''));
  });

  it('keeps the text of an element that starts with slashes', () => {
    expect(withoutComments('const a = <p>// kept {b /* gone */}</p>;\n', true)).toBe('const a = <p>// kept {b }</p>;\n');
  });

  it('never joins two words', () => {
    expect(withoutComments('const/* a */b = typeof/* c */b;\n', false)).toBe('const b = typeof b;\n');
  });
});
