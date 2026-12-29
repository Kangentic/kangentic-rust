// Says why a job failed where it can be read at once. GitHub gives out the log of a job only when the whole run has ended,
// which can be half an hour later. An annotation is there as soon as its job is, and `gh run view <id>` prints it.

/** GitHub cuts the end off after about 4000 characters, and the end says more than the middle. The whole text is in the log. */
const MOST = 3500;

/** GitHub reads one line as one command. So line ends are written its way. */
export function annotation(title, text, kind = 'error') {
  const cut = text.length > MOST ? `${text.slice(0, MOST / 2)}\n[the middle is in the log]\n${text.slice(-MOST / 2)}` : text;
  const escaped = cut.trim().replaceAll('%', '%25').replaceAll('\r', '%0D').replaceAll('\n', '%0A');
  const name = title.replaceAll('%', '%25').replaceAll(/[\r\n]+/g, ' ').replaceAll(':', '%3A').replaceAll(',', '%2C');
  return `::${kind} title=${name}::${escaped}`;
}

/** Nothing outside of GitHub, where such a line is only noise. */
export function annotate(title, text, { environment = process.env, say = console.log, kind = 'error' } = {}) {
  if (environment.GITHUB_ACTIONS === 'true' && text.trim() !== '') say(annotation(title, text, kind));
}
