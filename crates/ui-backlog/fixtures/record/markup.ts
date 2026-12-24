// What each component draws first, by the names `tests/markup.rs` uses, and what the providers are.
import './page';
import { createElement as h, Fragment } from 'react';
import type { ReactElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { Globe, KeyRound } from 'lucide-react';
import {
  ConnectChoices, ConnectError, ConnectField, ConnectFooter, ConnectFootnote, ConnectOpenLink, ConnectSteps, ConnectStepText, ConnectWaiting,
} from '../../../../src/renderer/components/backlog/connect/ConnectParts';
import {
  getProviderForSource, getProviderLabel, getSavedSourceLabel, getSourceFormTitle, getSourceIcon, getSourceLabel,
  getSourceTypeOption, PROVIDERS,
} from '../../../../src/renderer/components/backlog/import-providers';
import { ImportSubmenuBack, ImportSubmenuHeader } from '../../../../src/renderer/components/backlog/ImportSubmenu';
import { GitHubIcon } from '../../../../src/renderer/components/icons/GitHubIcon';
import { IssueKebabItems } from '../../../../src/renderer/components/issue-links/IssueKebabItems';
import { IssuesField } from '../../../../src/renderer/components/issue-links/IssuesField';
import { translateText } from '../../../../src/renderer/i18n/translate';
import type { ImportSource, Task, TaskIssueLink } from '../../../../src/shared/types';

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

/** The markup as a list of tags and texts. The order and the case of attributes and extra spaces in a class say nothing. */
const pieces = (html: string): string[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .map(([, key, value]) => `${key.toLowerCase()}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});
const draw = (element: ReactElement): string[] => pieces(renderToStaticMarkup(h(I18nProvider, { i18n }, element)));

const nothing = () => {};
const icon = h(KeyRound, { size: 14 });
const link = (number: number, more: Partial<TaskIssueLink> = {}): TaskIssueLink => ({
  url: `https://github.com/acme/web/issues/${number}`, tracker: 'github', issue_id: String(number), display_id: `#${number}`, repository: 'acme/web', title: null, ...more,
});
const linear: TaskIssueLink = { url: 'https://linear.app/acme/issue/ENG-7', tracker: 'linear', issue_id: 'ENG-7', display_id: 'ENG-7', repository: 'acme', title: 'Dark "mode" & more' };
const kebab = (issueLinks: TaskIssueLink[], onLinkIssue?: () => void) => h(IssueKebabItems, { task: { id: 't', issue_links: issueLinks } as Task, close: nothing, onLinkIssue });
const issues = (issueLinks: TaskIssueLink[], changes: object) => h(IssuesField, { taskId: 't', projectId: 'p', issueLinks, changes, onChange: nothing });
const footer = (props: object) => h(ConnectFooter, { onCancel: nothing, testIdPrefix: 'jira', ...props });
const field = (props: object) => h(ConnectField, { id: 'site', label: 'Site', value: 'acme', onChange: nothing, placeholder: 'your-site', testId: 'jira-site', ...props });

const markup: Record<string, () => ReactElement> = {
  'choices': () => h(ConnectChoices, { onChoose: nothing, choices: [
    { id: 'browser', icon: h(Globe, { size: 16 }), label: 'Browser', sublabel: 'Say yes there', accent: true, testId: 'choose-browser' },
    { id: 'token', icon, label: 'Token', sublabel: 'Paste one', testId: 'choose-token' },
  ] }),
  'steps': () => h(ConnectSteps, { steps: [{ title: 'First', content: h(ConnectStepText, null, 'Do "this"') }, { title: 'Second', content: 'Then that' }] }),
  'open link': () => h(ConnectOpenLink, { href: 'https://example.com', label: 'Open settings', testId: 'open' }),
  'field': () => field({}),
  'field secret': () => field({ secret: true, value: '' }),
  'footnote': () => h(ConnectFootnote),
  'waiting': () => h(ConnectWaiting, { message: 'Approve it in the browser', onReopen: nothing, testIdPrefix: 'jira' }),
  'error': () => h(ConnectError, { message: 'It said no', testId: 'jira-error' }),
  'error empty': () => h(ConnectError, { message: '', testId: 'jira-error' }),
  'error none': () => h(ConnectError, { message: null, testId: 'jira-error' }),
  'footer': () => footer({}),
  'footer connect': () => footer({ onBack: nothing, onConnect: nothing }),
  'footer disabled': () => footer({ onConnect: nothing, connectDisabled: true }),
  'footer submitting': () => footer({ onBack: nothing, onConnect: nothing, submitting: true }),
  'submenu header': () => h(ImportSubmenuHeader, { icon, heading: 'GitLab', trailing: icon }),
  'submenu header bare': () => h(ImportSubmenuHeader, { icon: undefined, heading: 'GitLab' }),
  'submenu back': () => h(ImportSubmenuBack, { onBack: nothing }),
  'github': () => h(GitHubIcon, {}),
  'github small': () => h(GitHubIcon, { size: 14 }),
  'issue items none': () => kebab([]),
  'issue items link': () => kebab([], nothing),
  'issue items one': () => kebab([linear], nothing),
  'issue items two': () => kebab([link(1), linear], nothing),
  'issues empty': () => issues([], {}),
  'issues saved': () => issues([link(1), linear], {}),
  'issues changed': () => issues([link(1), linear], { remove: [link(1).url], add: [link(3, { title: '' })] }),
};

const sources = [...PROVIDERS.flatMap((provider) => provider.sourceTypes.map((option) => option.value)), 'someday', ''] as ImportSource['source'][];
const saved = (source: string, more: Partial<ImportSource> = {}) => ({ id: 's', source, label: 'web', repository: 'acme/web', url: 'https://example.com', createdAt: '2026-01-01T00:00:00.000Z', ...more }) as ImportSource;
const text = (value: Parameters<typeof translateText>[0] | undefined) => (value === undefined ? null : translateText(value));
const mark = (icon: React.ReactNode) => draw(h(Fragment, null, icon));

const providers = () => PROVIDERS.map((provider) => ({
  id: provider.id,
  label: translateText(provider.label),
  icon: mark(provider.icon),
  available: provider.available,
  comingSoon: provider.comingSoon ?? false,
  signsIn: provider.auth !== undefined,
  checksPastedLink: provider.auth?.checksPastedLink ?? false,
  reconnect: provider.auth?.reconnect ?? false,
  sourceTypes: provider.sourceTypes.map((option) => ({
    value: option.value,
    label: translateText(option.label),
    title: getSourceFormTitle(provider, option),
    description: text(option.description),
    placeholder: option.placeholder ?? null,
    hint: text(option.hint),
    icon: option.icon ? mark(option.icon) : null,
    picker: option.picker !== undefined,
    folderDialogTitle: text(option.folder?.dialogTitle),
    fieldLabel: text(option.fieldLabel),
    itemsHaveNoState: option.itemsHaveNoState ?? false,
    multiline: option.multiline ?? false,
    named: option.named ?? false,
  })),
}));

const sourceLabels = (source: ImportSource['source']) => ({
  label: getSourceLabel(source),
  provider: getProviderLabel(source),
  providerId: getProviderForSource(source)?.id ?? null,
  option: getSourceTypeOption(source)?.value ?? null,
  icon: mark(getSourceIcon(source)),
  small: mark(getSourceIcon(source, 13)),
});

const recorded = <Input extends unknown[]>(call: (...input: Input) => unknown, inputs: Input[]) => inputs.map((input) => ({ input, output: call(...input) }));

export default {
  'markup': recorded((name: string) => draw(markup[name]()), Object.keys(markup).map((name): [string] => [name])),
  'providers': recorded(providers, [[]]),
  'source-labels': recorded(sourceLabels, sources.map((source): [ImportSource['source']] => [source])),
  'saved-source-labels': recorded(getSavedSourceLabel, [
    [saved('github_issues')], [saved('gitlab', { scopeKind: 'group' })], [saved('gitlab', { scopeKind: 'project', host: 'gitlab.example.com' })], [saved('gitlab', { host: 'gitlab.example.com' })],
    [saved('jira', { host: 'acme.atlassian.net' })], [saved('script', { host: '' })], [saved('someday', { scopeKind: 'group', host: 'example.com' })],
  ]),
};
