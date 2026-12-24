// The ways through the dialogs of the backlog, among them those of `tests/ui/{backlog,backlog-dialog-ux,
// attachment-open-failure,dialog-save-hotkey}.spec.ts` that happen there.
import type { GivenFile } from './walk';
import {
  answer, click, clickText, ctrl, doubleClick, dragLeave, dragOver, drop, enter, escape, focus, inBrowser, key, paste, press, refuse, remove, submit, type, walk,
} from './steps';

const dialogs = walk('dialogs');

// None of these dates says a time, because the time that passed changes every day.
const item = (id: string, more: object = {}) => ({
  id, title: `Card ${id}`, description: '', priority: 0, labels: [] as string[], position: 0, assignee: null, due_date: null, item_type: null, external_id: null, external_source: null,
  external_url: null, sync_status: null, external_metadata: null, attachment_count: 0, created_at: '', updated_at: '', ...more,
});
const plain = item('a');
const full = item('b', {
  title: ' From GitHub', description: 'Some **text**', priority: 2, labels: ['web', 'Bug'], assignee: 'dana', external_source: 'github_issues', external_url: 'https://github.com/acme/web/issues/7', created_at: 'day a', updated_at: 'day b',
});
const jira = item('c', { external_source: 'jira', external_url: 'https://acme.atlassian.net/browse/WEB-1', priority: 9 });
const note = item('d', { external_source: 'obsidian', external_url: 'file:///C:/notes/plan.md', assignee: '' });
const noLink = item('e', { external_source: 'jira', external_url: null });
const dated = item('f', { created_at: '2001-02-03T04:05:06.000Z', updated_at: '2011-02-03T04:05:06.000Z' });
const backlog = [plain, full];

const TITLE = 'backlog-task-title';
const TEXT = 'backlog-task-description';
const LABELS = 'backlog-task-labels';
const DIALOG = 'new-backlog-task-dialog';
const title = (text: string) => type(TITLE, text);
const text = (typed: string) => type(TEXT, typed);
const save = click('create-backlog-task-btn');
const cancel = clickText('Cancel');
const link = click('backlog-task-external-link');
const deletes = click('delete-backlog-task-btn');
/** The button of the confirm, after the one under it. */
const confirmDelete = clickText('Delete@1');
const keepIt = clickText('Cancel@1');
const quiet = click('type=checkbox');
const maximize = click('dialog-maximize');
const addNew = clickText('A new one');

const CREATE = 'backlog:create';
const UPDATE = 'backlog:update';
const DELETE = 'backlog:delete';
const BULK_DELETE = 'backlog:bulk-delete';
const FILES = 'backlogAttachment:list';
const PICTURE = 'backlogAttachment:getDataUrl';
const REMOVE = 'backlogAttachment:remove';
const OPEN = 'backlogAttachment:open';
const NAME = 'agent:summarize';
const noFiles = answer(FILES, []);
const refusal = (channel: string, reason: string) => refuse(channel, `Error invoking remote method '${channel}': Error: ${reason}`);

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==';
const picture = (name: string): GivenFile => ({ name, type: 'image/png', data: PIXEL });
const file = (name: string, kind = 'text/plain'): GivenFile => ({ name, type: kind, text: `What is in ${name}` });
const saved = (id: string, filename: string, media_type: string) => ({ id, backlog_task_id: 'a', filename, file_path: `/mock/${filename}`, media_type, size_bytes: 3, created_at: '' });
const savedFiles = [saved('one', 'plan.pdf', 'application/pdf'), saved('two', 'shot.png', 'image/png'), saved('three', 'gone.png', 'image/png')];
const shown = [answer(FILES, savedFiles), answer(PICTURE, `data:image/png;base64,${PIXEL}`), refuse(PICTURE, 'The file is gone')];
const opens = (place: number) => click(`data-testid=attachment-open@${place}`);
const removes = (place: number) => click(`data-testid=attachment-remove@${place}`);

const newWalks = [
  dialogs('a new one', [
    save, submit, title('   '), save, submit, title('  Write it down '), text(' With **all** of it \n'), save, submit, refusal(CREATE, 'disk full'), save, answer(CREATE, item('n', { title: 'Write it down' })), addNew,
  ], { backlog, adds: true }),
  dialogs('a new one is cancelled', [title('x'), cancel, addNew, save], { backlog, adds: true }),
  dialogs('closed while it saves', [title('x'), save, cancel, addNew, title('y'), answer(CREATE, item('n')), addNew, title('z'), save, cancel, addNew, refuse(CREATE, 'boom')], { backlog, adds: true }),
  dialogs('taken away while it saves', [title('x'), save, remove, answer(CREATE, item('n'))], { backlog, adds: true }),
  dialogs('maximized', [maximize, maximize, maximize, cancel, addNew, doubleClick('tag=h3')], { adds: true }),
  dialogs('named from its text', [
    text(' '), text('Make it so'), click('name-from-prompt-button'), answer(NAME, { ok: true, title: 'So it is' }), click('name-from-prompt-button'), answer(NAME, { ok: false, reason: 'no answer' }), click('name-from-prompt-button'),
    refusal(NAME, 'it stopped'), click('name-from-prompt-button'), remove, answer(NAME, { ok: true, title: 'Late' }),
  ], { adds: true, named: true }),
];

const editWalks = [
  dialogs('one is changed', [
    answer(FILES, []), title('Another'), text(''), type(LABELS, 'site'), enter(LABELS), save, refusal(UPDATE, 'The database is locked.'), save, answer(UPDATE, item('b', { title: 'Another' })), clickText('Edit b'), noFiles, submit, answer(UPDATE, full),
  ], { backlog, edits: full }),
  dialogs('its link to GitHub', [link, refuse('shell:openExternal', 'no browser')], { edits: full }),
  dialogs('its link to a tracker', [link, answer('shell:openExternal', null)], { edits: jira }),
  dialogs('its link to a note', [link, answer('shell:openPath', '')], { edits: note }),
  dialogs('a source with no link', [], { edits: noLink }),
  dialogs('deleted', [deletes, keepIt, deletes, submit, confirmDelete, confirmDelete, answer(DELETE, null)], { backlog, edits: plain }),
  dialogs('a delete that fails', [deletes, quiet, confirmDelete, refusal(DELETE, 'still running'), confirmDelete, answer(DELETE, null), clickText('Edit b'), deletes, answer(DELETE, null)], { backlog, edits: plain }),
  dialogs('deleted without a question', [deletes, deletes, refuse(DELETE, 'boom'), deletes, answer(DELETE, null)], { backlog, edits: plain, skipDeleteConfirm: true }),
  dialogs('closed while it is deleted', [deletes, confirmDelete, cancel, clickText('Edit b'), answer(DELETE, null)], { backlog, edits: plain }),
];

const savedFileWalks = [
  dialogs('its files', [
    ...shown, opens(0), answer(OPEN, ''), opens(0), answer(OPEN, 'No program opens it'), opens(0), refuse(OPEN, 'boom'), opens(1), click('tag=img@1'), click('attachment-preview-overlay'), opens(1), removes(0), refusal(REMOVE, 'EBADF: bad file descriptor, unlink'), removes(0),
    answer(REMOVE, null), removes(0), remove, answer(REMOVE, null),
  ], { edits: plain }),
  dialogs('its files do not load', [refuse(FILES, 'boom'), title('x'), save], { edits: plain }),
  dialogs('closed before its files load', [answer(FILES, savedFiles), cancel, answer(PICTURE, 'data:,'), clickText('Edit b'), cancel, answer(FILES, savedFiles), clickText('Edit a')], { backlog, edits: plain }),
];

const confirmWalks = [
  dialogs('one is deleted from the list', [cancel, clickText('A new one')], { backlog, deletes: 'a' }),
  dialogs('one is deleted from the list for good', [clickText('Delete'), refuse(DELETE, 'boom')], { backlog, deletes: 'a' }),
  dialogs('one is deleted from the list and no more questions', [quiet, clickText('Delete'), answer(DELETE, null)], { backlog, deletes: 'a', selected: ['a', 'b'] }),
  dialogs('many are deleted', [quiet, clickText('Delete 2 items'), answer(BULK_DELETE, null)], { backlog, deletesSelected: true, selected: ['a', 'b'] }),
  dialogs('one of many is deleted', [clickText('Delete 1 item'), refuse(BULK_DELETE, 'boom')], { backlog, deletesSelected: true, selected: ['b'] }),
  dialogs('many are not deleted', [cancel], { backlog, deletesSelected: true, selected: ['a', 'b'] }),
];

const notes = (id: string, url: string) => ({ id, source: 'obsidian_notes', label: url, repository: url, url, createdAt: '' });
const importWalks = [
  dialogs('a folder that has moved', [
    answer('backlog:importGetCached', { items: [], syncedAt: null }), answer('backlog:importCheckCli', { available: false, authenticated: false, error: 'The folder is gone.' }), clickText('Choose folder'), answer('dialog:selectFolder', '/mock/vault/New'),
    answer('backlog:importSourcesAdd', notes('new', '/mock/vault/New')), answer('backlog:importSourcesRemove', null), cancel,
  ], { imports: notes('old', '/mock/vault/Old') }),
  dialogs('taken away while its folder moves', [
    answer('backlog:importGetCached', { items: [], syncedAt: null }), answer('backlog:importCheckCli', { available: false, authenticated: false, error: 'The folder is gone.' }), clickText('Choose folder'), answer('dialog:selectFolder', '/mock/vault/New'), remove,
    answer('backlog:importSourcesAdd', notes('new', '/mock/vault/New')), answer('backlog:importSourcesRemove', null),
  ], { imports: notes('old', '/mock/vault/Old') }),
];

const browserWalks = [
  // The menu opens only with a folder to search in. What it finds is the business of `ui-hooks`.
  dialogs('a file is mentioned', [text('See @'), escape, text('See'), text('See @'), title('x')], { adds: true }),
  // The field shows what it knows when it takes the keyboard.
  dialogs('a new one with labels and a priority', [
    title('x'), type(LABELS, 'web'), enter(LABELS), type(LABELS, 'web'), enter(LABELS), type(LABELS, ' Later '), enter(LABELS), click('backlog-task-priority'), save, answer(CREATE, item('n')),
  ], { backlog, adds: true, labelColors: { web: '#3b82f6' } }),
  dialogs('files are dropped', [
    dragOver(TITLE), dragOver(TEXT), dragLeave(TITLE), dragOver(TITLE), drop(TITLE, file('notes.txt'), picture('shot.png'), file('diagram.svg', ''), file('odd', '')), opens(0), opens(1), press('attachment-preview-overlay'), click('tag=img@1'), escape, escape, clickText('Keep editing'), removes(1), removes(0),
    title('x'), save, answer(CREATE, item('n')),
  ], { adds: true }),
  dialogs('files that do not fit', [
    drop(TITLE, { name: 'big.bin', type: '', size: 10_485_761 }, file('locked.txt')), drop(TITLE, { name: 'just.bin', type: 'application/octet-stream', size: 3 }), drop(TITLE), escape,
  ], { adds: true }),
  dialogs('files are pasted', [
    paste(TEXT, picture('image.png')), paste(TEXT, picture('image.png'), file('a.log', '')), removes(0), paste(TEXT, picture('image.png'), { name: 'odd', type: '', text: 'x' }, { name: 'a.xyz', type: 'application/x-odd', text: 'x' }), paste(TEXT), paste(TEXT, file('locked.txt')), title('Pasted'), save,
    refuse(CREATE, 'boom'), save, answer(CREATE, item('n')),
  ], { adds: true }),
  dialogs('a file is added to a saved one', [paste(TEXT, picture('image.png')), ...shown, escape, clickText('Keep editing'), save, refuse(UPDATE, 'boom'), removes(2), escape], { backlog, edits: plain }),
  dialogs('a picture takes the keys', [
    title('x'), drop(TITLE, picture('shot.png')), opens(0), ctrl('s'), escape, ctrl('s'), answer(CREATE, item('n')),
  ], { adds: true }),
  dialogs('Escape with nothing to lose', [escape, addNew, title(' '), escape, clickText('Edit b'), noFiles, escape], { backlog, adds: true }),
  dialogs('Escape with something to lose', [title('x'), escape, escape, escape, clickText('Keep editing'), title(''), text('y'), escape, clickText('Discard'), addNew], { adds: true }),
  // A saved title with a space around it counts as a change that nobody made.
  dialogs('every change can be lost', [
    noFiles, escape, clickText('Discard'), clickText('Edit g'), noFiles, title(' Card g '), text(' As it was '), escape, clickText('Edit g'), noFiles, text('Some'), escape, clickText('Discard'), clickText('Edit g'), noFiles, click('aria-label=Remove web'), escape, clickText('Discard'),
    clickText('Edit g'), noFiles, click('backlog-task-priority'), clickText('Urgent'), escape, clickText('Discard'),
  ], { backlog: [item('g', { description: 'As it was', labels: ['web'], priority: 1 })], edits: full }),
  dialogs('the keys of the dialog', [
    ctrl('M'), ctrl('M'), ctrl('s'), title('x'), ctrl('W'), clickText('Keep editing'), ctrl('W'), ctrl('s'), ctrl('W'), clickText('Keep editing'), ctrl('s'), ctrl('s'), answer(CREATE, item('n')), addNew, ctrl('W'),
  ], { adds: true }),
  dialogs('the keys while it asks', [title('x'), deletes, focus(TITLE), key(TITLE, 'Enter'), submit, ctrl('s'), ctrl('W'), escape, escape, clickText('Discard')], { backlog, edits: plain }),
  dialogs('the close button', [click('aria-label=Close dialog'), addNew, title('x'), click('aria-label=Close dialog'), clickText('Discard')], { adds: true }),
  dialogs('a press beside it', [press('page'), press(DIALOG)], { adds: true }),
  dialogs('a priority from its list', [click('backlog-task-priority'), clickText('High'), escape, clickText('Discard')], { adds: true }),
  dialogs('with dates', [], { edits: dated }),
];

export const dialogWalks = [...newWalks, ...editWalks, ...savedFileWalks, ...confirmWalks, ...importWalks, ...browserWalks.map(inBrowser)];
