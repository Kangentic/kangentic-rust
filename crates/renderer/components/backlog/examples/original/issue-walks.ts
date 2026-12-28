// The ways through a task's issues, in its form and in its menu, among them those of
// `tests/ui/task-issue-links.spec.ts` that happen there. The form and the menu around them are another crate's.
import { answer, blur, click, clickText, enter, escape, focus, frame, hover, inBrowser, key, leave, pasteText, refuse, remove, type, walk } from './steps';

const issues = walk('issues');
const menu = walk('issue-menu');

const issue = (number: string, title: string | null = null) => ({
  url: `https://github.com/acme/web/issues/${number}`, tracker: 'github', issue_id: number, display_id: `#${number}`, repository: 'acme/web', title,
});
const linear = { url: 'https://linear.app/acme/issue/ENG-7', tracker: 'linear', issue_id: 'ENG-7', display_id: 'ENG-7', repository: 'acme', title: null };
const pullRequest = { url: 'https://bitbucket.org/acme/web/pull-requests/9', tracker: 'bitbucket', issue_id: '9', display_id: '#9', repository: 'acme/web', title: 'Faster' };
const saved = [issue('7', 'The menu closes when the pointer leaves it'), linear];

const FIELD = 'issue-link-add-input';
const RESOLVE = 'task:resolveIssueLink';
const add = click('issue-link-add');
const typed = (text: string) => type(FIELD, text);
const look = enter(FIELD);
const away = blur(FIELD);
const never = key(FIELD, 'Escape');
const found = (link: object) => answer(RESOLVE, { ok: true, link });
const refused = (refusal: string) => answer(RESOLVE, { ok: false, refusal, message: '' });
const save = clickText('Save');
const takeOff = (place: number) => click(`data-testid=issue-link-remove@${place}`);
const open = (place: number) => click(`data-testid=issue-link-open@${place}`);
const opened = answer('shell:openExternal', null);

const fieldWalks = [
  issues('one after the other', [
    add, look, typed('  '), look, typed('#12'), look, look, found(issue('12', 'Found')), typed(' https://github.com/acme/web/issues/13 '), look, found(issue('13')), typed('#12'), look, found(issue('12', 'Found')), typed('#9'), look, found(pullRequest), away, add, away,
  ], { issueLinks: [] }),
  issues('refused', [
    add, typed('that one'), look, refused('not-an-issue'), typed('that on'), look, refused('own-pull-request'), look, refused('no-remote'), look, refused('not-found'), look, refused('empty'), look, refuse(RESOLVE, `Error invoking remote method '${RESOLVE}': Error: The network is down`), look, refuse(RESOLVE, 'boom'), look,
    found(issue('12')),
  ], { issueLinks: [] }),
  issues('left with a text in it', [add, typed('#1'), away, away, refused('not-found'), away, refuse(RESOLVE, 'boom'), away, found(issue('1', 'First')), add, away], { issueLinks: [] }),
  issues('thrown away', [
    add, typed('#1'), never, add, typed('x'), look, refused('not-an-issue'), never, add, typed('#3'), look, never, add, found(issue('3')), typed('#4'), look, never, refused('not-found'), add,
  ], { issueLinks: saved }),
  issues('saved ones go and come back', [
    takeOff(0), takeOff(0), add, typed('#7'), look, found(issue('7')), typed('#8'), look, found(issue('8')), takeOff(1), takeOff(0), typed('#7'), look, found(issue('7')),
  ], { issueLinks: saved }),
  issues('saved while it looks one up', [save, add, typed('#5'), away, save, found(issue('5')), save, add, typed('#6'), away, save, refused('not-found'), save], { issueLinks: saved }),
  issues('another goes while it looks one up', [add, typed('#5'), look, takeOff(0), found(issue('5')), takeOff(1)], { issueLinks: saved }),
  issues('taken away while it looks one up', [add, typed('#5'), look, save, remove, found(issue('5'))], { issueLinks: saved }),
  issues('left and taken away while it looks one up', [add, typed('#5'), away, save, remove, found(issue('5'))], { issueLinks: saved }),
  issues('taken away while a lookup fails', [add, typed('#5'), away, save, remove, refuse(RESOLVE, 'boom')], { issueLinks: saved }),
  issues('taken away while one is refused', [add, typed('#5'), look, remove, refused('not-found')], { issueLinks: [] }),
  issues('opened', [open(0), opened, open(1), refuse('shell:openExternal', 'no browser')], { issueLinks: saved }),
];

const menuWalks = [
  menu('a task with none', [click('menu'), click('kebab-link-issue')], { issueLinks: [] }),
  menu('a task nobody can change', [click('menu'), click('kebab-open-issue'), opened], { issueLinks: [linear], readOnly: true }),
  menu('a task with one', [click('menu'), click('kebab-open-issue'), opened, click('menu'), click('kebab-link-issue')], { issueLinks: [saved[0]] }),
];

const browserWalks = [
  // The list beside the menu is placed by what it measures.
  menu('a task with more', [
    click('menu'), click('kebab-issues-button'), click('kebab-issues-button'), click('kebab-issues-button'), click(`data-issue-url=${linear.url}`), opened, click('menu'), click('kebab-link-issue'),
  ], { issueLinks: saved }),
  issues('pasted', [
    add, pasteText(FIELD, '  '), pasteText(FIELD, ' https://github.com/acme/web/issues/12\n'), found(issue('12', 'Found')), typed('#'), pasteText(FIELD, '12'), typed(' '), pasteText(FIELD, 'x'), refused('not-an-issue'), away, refused('not-an-issue'), never,
  ], { issueLinks: [] }),
  issues('asked for', [frame, typed('#1'), never, remove], { issueLinks: saved, asksFocus: true }),
  issues('by the keyboard', [focus('issue-link-open'), focus('issue-link-remove'), focus('issue-link-add'), add, never], { issueLinks: saved }),
  menu('under the mouse', [
    click('menu'), hover('kebab-issues-button'), leave('kebab-issues-button'), hover('kebab-issues-button'), click('kebab-issues-button'), leave('kebab-issues-button'), hover('kebab-issues-button'), click(`data-issue-url=${saved[0].url}`), opened, click('menu'), escape,
  ], { issueLinks: saved }),
].map(inBrowser);

export const issueWalks = [...fieldWalks, ...menuWalks, ...browserWalks];
