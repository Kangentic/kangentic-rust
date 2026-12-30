(() => {
  // A picture of 30 by 30, for every listed image.
  const picture = 'iVBORw0KGgoAAAANSUhEUgAAAB4AAAAeCAYAAAA7MK6iAAAANUlEQVR42u3PoQ0AMAwEsQz2+ytbpeoEZSkxOnhyJT2dzHbrx/S2iImJiYmJiYmJiYmJiZ89Sdzl5oWz0ucAAAAASUVORK5CYII=';
  const paragraphs = (count, word) => Array.from({ length: count }, (_, index) => `${word} ${index + 1}.\n`);

  // `absent.png` is in no list, so the mock finds nothing for it. The addresses are on a reserved domain, and nothing is fetched. What
  // stands in the code block would run if the highlighted text were taken for HTML. Below each heading that a link goes to there is
  // enough text for it to reach the top.
  const czech = [
    '<p align="center">',
    '  <img src="docs/images/logo.png" alt="Logo" width="30" height="30" />',
    '</p>',
    '',
    '<h1 align="center">Sample project</h1>',
    '',
    '[Deutsch](README.de.md), [German install](README.de.md#install) and [Back to deep](README.cs.md#deep-section).',
    '',
    '<picture>',
    '  <source media="(prefers-color-scheme: dark)" srcset="https://board.example.invalid/board-dark.png" />',
    '  <source media="(prefers-color-scheme: light)" srcset="https://board.example.invalid/board-light.png" />',
    '  <source media="(min-width: 1px)" srcset="docs/images/wide.png" />',
    '  <source media="(min-width: 1px)" srcset="docs/images/absent.png" />',
    '  <img src="docs/images/logo.png" alt="Logo in picture" width="30" height="30" />',
    '</picture>',
    '',
    '```ts',
    '</code><img src=x onerror="window.__fenceXss=1">',
    '```',
    '',
    ...paragraphs(40, 'Filler paragraph'),
    '## Deep section',
    '',
    ...paragraphs(80, 'Closing paragraph'),
    '',
  ].join('\n');
  // Only text, so nothing loads above the heading and moves it.
  const german = [
    '# Deutsche Fassung',
    '',
    'Hallo.',
    '',
    ...paragraphs(60, 'Fuellabsatz'),
    '## Install',
    '',
    ...paragraphs(80, 'Schlussabsatz'),
    '',
  ].join('\n');

  const added = (path, more) => ({ path, status: 'A', insertions: 0, deletions: 0, binary: false, original: '', modified: '', ...more });
  const document = (path, modified) => added(path, { insertions: 100, modified, language: 'markdown' });
  const image = (path) => added(path, { binary: true, language: 'plaintext', modifiedImageBase64: picture });
  window.__mockGitDiff = {
    files: [
      document('README.cs.md', czech), document('README.de.md', german),
      image('docs/images/logo.png'), image('docs/images/wide.png'),
    ],
  };

  // How often each image was asked for, and how often the answer came.
  const reads = { requested: {}, settled: {} };
  window.__imageReads = reads;
  const git = window.electronAPI.git;
  const fileImage = git.fileImage;
  const count = (kind, path) => { reads[kind][path] = (reads[kind][path] ?? 0) + 1; };
  git.fileImage = async (request) => {
    count('requested', request.filePath);
    try {
      return await fileImage.call(git, request);
    } finally {
      count('settled', request.filePath);
    }
  };
})();
