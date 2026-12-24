/** Markdown the original turns into HTML. `record.ts` names this recording. */

/** Each kind of thing that can differ between two Markdown readers. */
export const MARKDOWN = [
  '', '\n', ' \n\n', 'a', 'a\n', 'a\n\n\n', 'a\n  ', '\n\na\nb\n\nc', 'a  \nb\\\nc', '# a', '# a #\n\ntext', 'a\n=\n\nb\n-\n', '# *a* `b`\n***\n---', '#a\n\n####### b',
  // Escaping, references and HTML.
  'a < b & c > d "e" \'f\'', '&amp; &copy; &#65; &#x1F600; &nope; &#0;', '\\*a\\* \\a \\<', 'x <b title="1">y</b> <!-- c --> z', '<div>\n\n*a*\n\n</div>\n', '<div>\n  <b>x</b>\n</div>\nafter', '<!-- a\n\nb -->\ntext', '<script>\nlet a;\n\nlet b;\n</script>\n\nx', '<pre>\nnever closed\n\n\n',
  // Links and pictures.
  '[a](https://e.com/?a=1&b=2 "t & \\"u\\"") [b](<a b> \'x\') [c](javascript:alert(1)) [d](/p:q) [e](?a:b) [f](#a:b) [g](MAILTO:x) [h](irc://x) [i](a%20b%zz%2) [j](\u00e9\u{1F600}[]) [k]()',
  '![*a* `b` <i> [l](x)\nn  \no](p.png "t") ![p](data:image/png;base64,AA) ![q](mailto:x) ![r [s](t)](u) [![v](w)](x)', '[a]: /u "t"\n[b]: <javascript:x>\n\n[a] [b] [A][] [x][a] [c] ![a]', 'text\n\n[a]: /u', 'text\n[a]: /u\n\n[a]: /v', '[a]: /u\ntext [a]', '# h\n[a]: /u\n# i\n', '[a]: /u\n<!-- x -->\n[b]: /v\n<!-- y -->\n', '> [a]: /u\n\n[a]',
  '<https://e.com/a b> <https://e.com/a?b&c> <me@e.com> <javascript:x>',
  'www.e.com https://e.com/a_b?c=(d) http://e.com. me@e.com, x@y ftp://e.com https://e.com/\u00e9 www.e.com/a&amp; www.e.com/a) (www.e.com) mailto:me@e.com xmpp:me@e.com https://localhost:3000/a **https://e.com** [https://e.com](x) `www.e.com` https://e.com/a*b*',
  // Emphasis, strikethrough and code.
  '*a* _b_ **c** __d__ ***e*** a_b_c **a*b* ~x~ ~~y~~ ~~~z~~~ *a **b* c** **a**b', '`a` `` `b` `` ` c ` `d\ne` `\\` `<&>` `` ` ``', '**bold**text** **"a"**b',
  '```\na\n```', '```js x\nlet a = "<b>";\n\n  b\n```\nafter', '```a&amp;b\\*c\n```', '~~~ \n```\n~~~\n', '```\n```', '```\n\n```\n', '```\n\n\na\n\n```\n', '```\na', '```\na\n', '```\na\n\n', '```', '    a\n\n      b\n\nc', '    a', '\ta\n\tb\n', '> ```\n> a\n\nb', '- ```\n  a\n  ```\n- b', '> ```\n\nb', '- ```\n\n  x',
  // Quotes.
  '> a\n> b\nc\n\nd', '>', '> \n> # a\n> - b\n', '> > a\n\n> b', '> a\n\n> b\n',
  // Lists.
  '- a\n- b', '- a\n- b\n', '- a\n\n- b\n', '* a\n\n  b\n* c\n', '1. a\n2. b\n', '3) a\n4) b', '0. a\n', '- a\n  - b\n    - c\n  - d\n- e\n', '- a\n\n  - b\n- c', '-\n- a\n-\n', '- \n\n  a', '- a\n+ b\n* c', '- a\n1. b', 'a\n- b\n- c\nd', '- a\n\n\n\n- b', '- # a\n- b\n  ===\n- ***\n  c\n', '- > a\n- > b\n  c', '- <b>\n- <br>\n  x\n- <!-- c -->\n', '- <!-- c -->', '- a\n\n  [x]: y\n- b', '- a\n  - b\n\n    c\n- d', '- a\n- ```\n  b\n\n\n  c\n  ```\n- d',
  // A code block after the text of a tight item, whose lines the original runs together.
  '- a\n  ```js\n  {\n    b: 1,\n  }\n  ```\n- c\n', '- a\n  ```\n  b\n  c\n  ```\n  d\n  ```\n  e\n  f\n  ```\n', '- a\n  > b\n\n  c', '- a\n  > ```\n  > b\n  > c\n  > ```\n', '- a\n  # b\n  c', '- a\n  <div>\n  b\n  </div>\n- c', '- a\n  ***\n  ```\n  b\n  c\n  ```\n', '1. a\n   - b\n   ```\n   c\n   d\n   ```\n',
  '- [ ] a\n- [x] b\n- [X] *c*\n- [y] d\n- [ ]\n- [ ]e\n- [x] \n', '- [ ] a\n\n- [x] b\n', '1. [ ] a\n   - [x] b\n', '- [ ] a\n  ```\n  b\n  c\n  ```\n', '[ ] a', '- [x]  two spaces\n- [x]\ttab', '- [ ] # a', '> - [x] a', '- [ ]\n  a',
  // Tables.
  '| a | b |\n| - | - |\n| 1 | 2 |\n', 'a|b\n:-|-:\n1\n1|2|3\n', '| a | b | c |\n| :-: | --- | :-- |\n', '| a |\n| - |\n| `x \\| y` \\| z |\n| \\\\| b |', '| a |\n| - |\ntext\n\nafter', 'x\n| a |\n| - |\n| b |', '| a |\n| - |\n> b', '| a | b |\n| - |\n', '- a\n  | b |\n  | - |\n  | c |\n- d\n', '| *a* | [b](c) | ![d](e) |\n|-|-|-|\n| <i> | &amp; | |\n',
  // Footnotes.
  'a[^1]\n\n[^1]: The note.\n', 'a[^b] c[^A] d[^b] e[^b]\n\n[^a]: First *a*.\n[^B]: Second.\n\n    More.\n', '[^x]: Before its call\n\na[^x]', 'a[^none] [^]', '[^unused]: x\n\ny\n', 'a[^1]\n\n[^1]: ```\n    code\n    ```\n\nb\n# c\n', 'a[^1]\n\n[^1]:\n\nb', 'a[^1]\n\n[^1]: x[^2]\n[^2]: y[^1]\n', '![a[^1]](b)\n\n[^1]: x', 'a[^\u00e9 b]\n\n[^\u00e9 b]: x', 'a[^1]\n\n[^1]: x\n[^1]: y\n', '> [^1]: in\n\na[^1]\n', '# a[^1]\n[^1]: x\n# b\n# c', 'a[^<b>]\n\n[^<b>]: x', 'a[^1]\n\n[^1]: - b\n    - c\n', '- a[^1]\n- [^1]: x\n- b\n',
  // Line ends.
  'a\r\nb\r\n\r\n- c\r\n- d\r\n\r\n```\r\ne\r\nf\r\n```\r\n', 'a\rb\r\rc\r',
  // Odd characters.
  'a\u0000b', 'a\u00a0b\u2028c\u000bd', '\ta\n', ' a\n   b\n', 'a \n b', '*a\u3000b*\u{1F600}~~c~~',
];
