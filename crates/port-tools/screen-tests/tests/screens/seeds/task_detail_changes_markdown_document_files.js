{
  const paragraphs = (words, count) => Array.from({ length: count }, (_, index) => `${words} ${index + 1}.\n`);
  const readme = [
    '<!-- readme-translation source-blob=0123456789abcdef -->',
    '<p align="center">',
    '  <a href="https://example.invalid"><img src="docs/images/logo.png" alt="Logo" width="30" /></a>',
    '</p>',
    '',
    '<h1 align="center">Sample project</h1>',
    '',
    '<p align="center">',
    '  <a href="LICENSE">License</a> |',
    '  <a href="README.de.md">Deutsch</a>',
    '</p>',
    '',
    '<picture>',
    '  <source media="(prefers-color-scheme: dark)" srcset="${DARK}" />',
    '  <source media="(prefers-color-scheme: light)" srcset="${LIGHT}" />',
    '  <img src="${DARK}" alt="The board" width="300" />',
    '</picture>',
    '',
    '[Jump to the deep section](#deep-section), [jump to the named target](#named-target), or read [the docs](https://example.invalid/docs).',
    '',
    '> [!WARNING]',
    '> Careful with this one.',
    '',
    '```ts',
    'const answer: number = 42;',
    '```',
    '',
    ...paragraphs('Filler paragraph', 40),
    // The form a README writes a jump target in: a name, not an id.
    '<a name="named-target"></a>',
    '',
    'Named target paragraph.',
    '',
    ...paragraphs('More filler', 40),
    '## Deep section',
    '',
    // Enough below the heading that the pane can scroll it to its top.
    ...paragraphs('Closing paragraph', 80),
    '',
  ].join('\n');
  // A PNG of 30 by 30.
  const logo = 'iVBORw0KGgoAAAANSUhEUgAAAB4AAAAeCAYAAAA7MK6iAAAANUlEQVR42u3PoQ0AMAwEsQz2+ytbpeoEZSkxOnhyJT2dzHbrx/S2iImJiYmJiYmJiYmJiZ89Sdzl5oWz0ucAAAAASUVORK5CYII=';
  const added = { status: 'A', deletions: 0, original: '' };
  window.__mockGitDiff = {
    files: [
      { ...added, path: 'README.cs.md', insertions: 100, binary: false, modified: readme, language: 'markdown' },
      { ...added, path: 'README.de.md', insertions: 1, binary: false, modified: '# Deutsche Fassung\n\nHallo.\n', language: 'markdown' },
      { ...added, path: 'docs/images/logo.png', insertions: 0, binary: true, modified: '', language: 'plaintext', modifiedImageBase64: logo },
    ],
  };
}
