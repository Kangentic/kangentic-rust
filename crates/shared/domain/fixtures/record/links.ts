import { MAX_RELAY_ADDRESS_LENGTH, isSecureRelayAddress } from '../../../../../packages/protocol/src/pairing/relay-address';
import * as languages from '../../../../../src/shared/dictation/dictation-languages';
import * as presets from '../../../../../src/shared/dictation/dictation-presets';
import * as licenses from '../../../../../src/shared/dictation/model-licenses';
import { englishText } from '../../../../../src/shared/i18n/english';
import * as issues from '../../../../../src/shared/issue-links/issue-reference';
import * as relay from '../../../../../src/shared/mobile-bridge/relay';
import type { AppConfig, DictationConfig, DictationEngineTier } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';

const servers = (gitlab: string[]) => ({ gitlab: new Set(gitlab) });
const issueLinks = [
  '', ' ', '   \n\t ', '#', '#1089', '  #007 ', '#abc', '# 4', '#123456789', '#1234567890', '#٤', '<#5>', '<>', '< >', '<', '>', '<a\nb>', '<<#5>>', 'not a link', 'https://', 'ftp://github.com/a/b/issues/1', 'mailto:dev@example.com', '//github.com/a/b/issues/1',
  'https://github.com/acme/web/issues/1089', 'http://github.com/acme/web/issues/7/', 'https://www.github.com/acme/web/issues/7?foo=bar#issuecomment-1', 'https://www.www.github.com/acme/web/issues/7', '<https://github.com/acme/web/issues/7>', '< https://github.com/acme/web/issues/7 >',
  'HTTPS://GitHub.COM/Acme/Web/pull/12/files', 'https://github.com:8443/acme/web/issues/7', 'https://github.com/acme/web', 'https://github.com/acme/web/issues', 'https://github.com/acme/web/issues/abc', 'https://github.com/acme/web/issues/1a', 'https://github.com//acme//web/issues/1',
  'https://github.com/a%23b/c/issues/1', 'https://github.com/a%2Fb/c/issues/1', 'https://github.com/a%zz/%E0%A4%A/issues/1', 'https://github.com/%ff/%+1/issues/1', 'https://github.com/é/🚀 x/issues/1', 'https://github.com/é/🚀/issues/1', "https://github.com/a'(b)*!~/c/issues/1", 'https://github.com/a/../b/c/issues/1',
  'https://github.com/a/b/issues/0012', 'https://github.example.com/acme/web/issues/3', 'https://mygithubs.example.com:444/acme/web/pull/3', 'https://github.atlassian.net/browse/PROJ-4', 'https://user:secret@github.com/acme/web/issues/1', 'https://github.com./acme/web/issues/1', 'https://github.com/acme/web/issues/1\u00A0', 'https://github.com/a/b/commit/1',
  'https://dev.azure.com/contoso/Platform/_workitems/edit/55', 'https://dev.azure.com/contoso/My%20Project/_workitems/edit/55/?view=x', 'https://dev.azure.com/contoso/web/_git/web app/pullrequest/5', 'https://dev.azure.com/contoso/web/_git/web%20app/pullrequest/5?_a=files', 'https://dev.azure.com/contoso/web/_git/r/pullrequest',
  'https://dev.azure.com/contoso/web/_git/r/pullrequest/x', 'https://dev.azure.com/contoso/web/_git/r/commit/5', 'https://dev.azure.com/contoso', 'https://dev.azure.com/', 'https://dev.azure.com/contoso/web/_workitems/edit', 'https://dev.azure.com/contoso/web/_workitems/create/5',
  'https://contoso.visualstudio.com/Platform/_workitems/edit/55', 'https://www.contoso.visualstudio.com/Platform/_git/r/pullrequest/5', 'https://a.b.visualstudio.com/Platform/_workitems/edit/55', 'https://visualstudio.com/Platform/_workitems/edit/55', 'https://contoso.visualstudio.com/Platform/_git/r/pullrequest/5',
  'https://acme.atlassian.net/browse/PROJ-4', 'https://acme.atlassian.net/browse/my_proj2-12?x=1', 'https://acme.atlassian.net/browse', 'https://acme.atlassian.net/browse?selectedIssue=ab-1', 'https://acme.atlassian.net/browse/nope?selectedIssue=AB-1', 'https://acme.atlassian.net/jira/boards/1?selectedIssue=proj-4&selectedIssue=X-1',
  'https://acme.atlassian.net/jira/boards/1?selectedIssue=', 'https://acme.atlassian.net/jira/boards/1?selectedissue=A-1', 'https://acme.atlassian.net/browse/1A-4', 'https://acme.atlassian.net/browse/A-4-5', 'https://acme.atlassian.net/browse/-4', 'https://acme.atlassian.net/browse/A-', 'https://acme.atlassian.net/jira/dashboards',
  'https://linear.app/acme/issue/eng-12/fix-the-thing', 'https://linear.app/ac%20me/issue/E2-12', 'https://linear.app/acme/issue/E_2-12', 'https://linear.app/acme/project/ENG-12', 'https://linear.app/acme/issue', 'https://linear.app/acme',
  'https://gitlab.com/group/sub/project/-/issues/12', 'https://gitlab.com/group/project/-/work_items/12#note', 'https://gitlab.com/group/project/-/merge_requests/3/diffs', 'https://gitlab.com/group/project/issues/12', 'https://gitlab.com/group/project/merge_requests/3', 'https://gitlab.com/group/project/merge_requests/3/diffs',
  'https://gitlab.com/project/-/issues/12', 'https://gitlab.com/-/group/-/issues/12', 'https://gitlab.com/a/-', 'https://gitlab.com/a/b/-', 'https://gitlab.com/a/b/-/issues', 'https://gitlab.com/a/b/-/snippets/3', 'https://gitlab.com/a/issues/3', 'https://gitlab.com/a/b/-/issues/x', 'https://gitlab.com/a/b c/-/issues/3', 'https://gitlab.com/a/b%2Fc/-/issues/3',
  'https://bitbucket.org/Acme/Web/pull-requests/7/diff', 'https://bitbucket.org/acme/web/issues/3', 'https://bitbucket.org/acme/web/pull-requests/abc', 'https://bitbucket.org/%C3%89/Web/pull-requests/7', 'https://bitbucket.example.com/acme/web/pull-requests/7',
  'https://trello.com/c/AbCd1234/42-write-the-docs', 'https://trello.com/c/AbCd1234', 'https://trello.com/c/AbCd1234/write-42', 'https://trello.com/c/AbCd1234/42', 'https://trello.com/c/AbCd123', 'https://trello.com/b/AbCd1234', 'https://trello.com/c/AbCd12%C3%A9',
  'https://example.com/acme/web/issues/1', 'https://git.example.com/group/sub/project/-/issues/12', 'https://git.example.com/group/project/issues/12', 'https://code.example.com:8443/group/project/-/work_items/4', 'https://code.example.com/group/project/-/issues/4', 'http://CORP.example.com/GitLab/group/project/-/merge_requests/3',
  'https://corp.example.com/gitlab/deep/group/project/-/issues/3', 'https://corp.example.com/git/group/project/-/issues/3', 'https://corp.example.com', 'https://github-mirror.example.com/group/project/-/issues/5', 'https://github-mirror.example.com/group/project/issues/5',
];
const connected = [[], ['https://git.example.com', ' https://corp.example.com/gitlab/// ', 'not a url', 'https://code.example.com:8443/', 'https://github-mirror.example.com', 'https://corp.example.com/gitlab/deep', 'https://corp.example.com/other', 'https://corp.example.com'], ['http://git.example.com:80/', 'mailto:x', 'https://code.example.com:443'], ['https://git.example.com', 'http://git.example.com']];

const longest = 'a'.repeat(63);
const relayAddresses = [
  '', ' ', 'relay.example.com', 'wss://relay.example.com', ' WSS://Relay.Example.com ', 'wss://relay.example.com?token=a b', 'wss://relay.example.com:443/x', 'wss://relay.example.com/#', 'wss://relay.example.com/#a', 'wss://a:b@relay.example.com', 'wss://a@relay.example.com', 'wss://:b@relay.example.com', 'wss://:@relay.example.com',
  'wss://@relay.example.com', 'ws://relay.example.com', 'ws://127.0.0.1', 'ws://localhost:8080/', 'ws://[::1]:9', 'https://relay.example.com', 'http://localhost', 'wss:\\\\relay.example.com', 'wss:relay.example.com', 'wss:///relay.example.com', 'wss://', 'wss://é.example.com', 'wss://relay.example.com/é', 'mailto:x', 'javascript:1',
  'wss://exa mple.com', 'wss://relay.example.com:99999', 'wss://127.1', `wss://${'a'.repeat(600)}`, `wss://relay.example.com/${'a'.repeat(488)}`, `wss://relay.example.com/${'a'.repeat(489)}`, `wss://relay.example.com?${'a'.repeat(487)}`, `wss://relay.example.com?${'a'.repeat(488)}`, `wss://relay.example.com/${'é'.repeat(100)}`, `wss://${longest}.${longest}.com`,
];
type Bridge = AppConfig['mobileBridge'];
const bridges = [undefined, {}, ...pairs(['', 'hosted', 'local', 'custom', 'later', undefined], ['', 'wss://relay.example.com', 'ws://relay.example.com', undefined]).map(([relayMode, relayUrl]) => ({ relayMode, relayUrl }))] as Bridge[];

const tiers: DictationEngineTier[] = ['accurate-base', 'streaming-tiny', 'remote'];
const modelPairs: [string | null | undefined, string | null | undefined][] = [
  [undefined, undefined], [null, null], ['whisper-tiny-en', undefined], [undefined, 'none'], ['', ''], ['streaming-zipformer-en', 'none'], ['parakeet-tdt-0.6b-en', 'none'], ['streaming-zipformer-en', 'parakeet-tdt-0.6b-en'], ['parakeet-tdt-0.6b-v3', 'none'],
  ['whisper-base-multi', 'none'], ['nemotron-streaming-0.6b-en', 'parakeet-tdt-0.6b-v3'], ['nemotron-3.5-streaming-0.6b', 'whisper-small-multi'], ['streaming-zipformer-en', null],
];
const dictationConfigs = pairs(modelPairs, [undefined, '', 'accurate', 'balanced', 'fast', 'custom', 'later']).flatMap(([[liveModelId, modelId], mode]) =>
  [undefined, 'en', 'de', 'ja'].map((language) => ({ liveModelId, modelId, mode, language }) as DictationConfig),
);

export default {
  'parse-issue-reference': {
    call: (text: string, gitlab: string[]) => {
      const [pullRequest, issue] = [issues.parseIssueLink(text, servers(gitlab), { pullRequests: true }), issues.parseIssueLink(text, servers(gitlab))];
      return [issues.parseIssueReference(text, servers(gitlab)), pullRequest, issue, issues.isPullRequestLink(text, servers(gitlab))];
    },
    inputs: pairs(issueLinks, connected),
  },
  'issue-reference-refusals': constant(Object.entries(issues.ISSUE_REFERENCE_REFUSALS)),
  'is-same-pull-request': {
    call: (link: string, own?: string | null) => issues.isSamePullRequest(link, own, servers([])),
    inputs: pairs(
      ['https://github.com/Acme/Web/pull/12', 'https://github.com/acme/web/issues/12', '#12', ''],
      ['https://github.com/acme/web/pull/12/files', 'https://github.com/acme/web/pull/13', 'https://github.com/acme/web/issues/12', 'x', '', null, undefined],
    ),
  },
  'issue-link-key': {
    call: issues.issueLinkKey,
    inputs: each([
      '', 'https://dev.azure.com/ACME/web/_workitems/edit/42', 'HTTPS://DEV.azure.com/Acme/Web%20Site/_WorkItems/Edit/42', 'https://dev.azure.com/acme/web/_workitems/edit/42/', 'https://dev.azure.com/acme/web/_git/x/pullrequest/42', 'https://github.com/A/b/issues/42', 'https://dev.azure.com/É/x/_workitems/edit/1',
      'http\u017F://dev.azure.com/A/x/_workitems/edit/1', 'https://dev.azure.com/A/x/_wor\u212Aitems/edit/1', 'https://dev.azure.com/A\nB/x/_workitems/edit/1',
    ]),
  },
  'issues-from-remotes': {
    call: (first: string, second: string, number: string) => {
      const [github, azure] = [issues.githubIssueFromRemote({ host: 'github.com', owner: first, repo: second }, number), issues.azureWorkItemFromRemote({ org: first, project: second }, number)];
      return [github, azure, issues.toTaskIssueLink(github, 'A title'), issues.toTaskIssueLink(azure, null)];
    },
    inputs: [['acme', 'web', '12'], ['My Org', 'a/b é', '8']],
  },

  'relay-constants': constant([relay.KANGENTIC_HOSTED_RELAY_URL, relay.LOCAL_DEV_RELAY_URL, MAX_RELAY_ADDRESS_LENGTH]),
  // The second value is what the phone link's own rule says of the address. The Rust takes that rule from mobile-protocol.
  'validate-relay-url': {
    call: (raw: string) => {
      const validation = relay.validateRelayUrl(raw);
      return [validation.ok ? validation.normalized : { reason: englishText(validation.reason) }, isSecureRelayAddress(raw)];
    },
    inputs: each(relayAddresses),
  },
  // Recordings are made of a release build.
  'resolve-relay': {
    call: (bridge: Bridge | null) => {
      const saved = bridge ?? undefined;
      return [relay.inferRelayMode(saved), relay.resolveRelayMode(saved), relay.resolveRelayUrl(saved)];
    },
    inputs: each(bridges),
  },
  'relay-health-url': {
    call: relay.relayHealthUrl,
    inputs: each(['wss://relay.kangentic.com', 'ws://127.0.0.1:8080', 'wss://relay.kangentic.com/a/b?token=abc#x', 'ws://h:443', 'wss://h:80', 'https://h:80', 'https://h/x', 'http://h:80/x', 'mailto:x#y', 'foo://h:5/x', 'nope', '']),
  },

  'dictation-languages': constant([
    languages.DICTATION_LANGUAGES.map(({ code, label }) => [code, englishText(label)]), languages.MULTILINGUAL_LANGUAGE_CODES, languages.PARAKEET_V3_LANGUAGE_CODES, languages.COHERE_TRANSCRIBE_LANGUAGE_CODES,
  ]),
  'language-label': { call: (code: string) => englishText(languages.languageLabel(code)), inputs: each(['en', 'uk', 'xx', '']) },
  'order-languages': { call: (codes: string[]) => languages.orderLanguages(codes).map(({ code }) => code), inputs: each([[], ['ja', 'en', 'xx', 'en', 'de']]) },
  'dictation-presets': constant([
    presets.DICTATION_PRESETS.map((preset) => [preset, englishText(presets.DICTATION_PRESET_LABELS[preset])]), tiers.map((tier) => presets.TIER_DEFAULT_PRESET[tier]), presets.NO_MODEL, Object.values(presets.PRESET_MODEL_IDS),
  ]),
  'preset-models': { call: presets.presetModels, inputs: pairs(presets.DICTATION_PRESETS, ['en', 'de', 'ja', 'uk', 'EN', '']) },
  'dictation-slots': { call: (config: DictationConfig, tier: DictationEngineTier) => [presets.effectiveMode(config, tier), presets.resolveDictationSlots(config, tier)], inputs: pairs(dictationConfigs, tiers) },
  'license-links': { call: licenses.licenseLinks, inputs: each([[], Object.keys(licenses.MODEL_LICENSES) as licenses.ModelLicenseId[], ['MIT', 'Apache-2.0', 'MIT']]) },
};
