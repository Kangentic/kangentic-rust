// What both halves of a part read. Everything is made here, the same on every run, or comes from a recording.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

/** Numbers that look random and are the same every time (mulberry32). */
export function randomly(seed) {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = 'board column task agent session branch commit window terminal output reads writes the a of when it opens and closes with every change so that nothing is lost while other work goes on'.split(' ');
export const sentence = (random, words) => Array.from({ length: words }, () => WORDS[Math.floor(random() * WORDS.length)]).join(' ');

const cut = (text, size) => {
  const pieces = [];
  for (let at = 0; at < text.length; at += size) pieces.push(text.slice(at, at + size));
  return pieces;
};

/** A real session of an agent that draws the whole screen, and a build log with colors. As the terminal gave them. */
function terminalOutput(root) {
  const { stream } = JSON.parse(fs.readFileSync(path.join(root, 'tests/captures/fixtures/demo/contoso-web-claude-terminal.json'), 'utf8'));
  const agent = [];
  for (let units = 0; units < 1_000_000;) for (const { data } of stream) { agent.push(data); units += data.length; }
  const random = randomly(1);
  let log = '';
  for (let line = 0; log.length < 1_000_000; line += 1) {
    log += line % 7 === 3
      ? `\x1b[33mwarning\x1b[0m: ${sentence(random, 9)}\r\n`
      : `\x1b[1m\x1b[32m   Compiling\x1b[0m ${sentence(random, 3)} v0.${line % 90}.0 (${sentence(random, 5)})\r\n`;
  }
  return { agent, log: cut(log, 4096) };
}

const LANES = [['To Do', 'todo'], ['Planning', null], ['Executing', null], ['Code Review', null], ['Testing', null], ['Merge', null], ['Done', 'done']];
const minute = (minutes) => new Date(Date.UTC(2026, 5, 1) + minutes * 60_000).toISOString();

/** The rows of a board whose tasks each have a session. The first half that runs makes the database of them. */
function boardRows(count) {
  const random = randomly(2);
  const numbers = Array.from({ length: count }, (_, index) => index);
  return {
    swimlanes: LANES.map(([name, role], index) => ({ id: `lane-${index}`, name, role, position: index, color: '#3b82f6', icon: 'code', is_archived: name === 'Done' ? 1 : 0, auto_spawn: role ? 0 : 1, created_at: minute(index) })),
    tasks: numbers.map((index) => ({
      id: `task-${index}`, title: sentence(random, 6), description: sentence(random, 40 + Math.floor(random() * 40)), swimlane_id: `lane-${index % 7}`,
      position: Math.floor(index / 7), agent: 'claude', session_id: `session-${index}`, worktree_path: `C:/projects/one/.kangentic/worktrees/${index}`, worktree_folder: String(index),
      branch_name: `branch-${index}`, pr_number: index % 3 ? null : index, pr_url: index % 3 ? null : `https://example.com/pull/${index}`, pr_state: index % 3 ? null : 'open', head_sha: '0123456789abcdef0123456789abcdef01234567',
      base_branch: 'main', resolved_base_branch: 'main', use_worktree: 1, display_id: index + 1, labels: JSON.stringify(index % 2 ? ['port', 'speed'] : []), priority: index % 5, created_at: minute(index), updated_at: minute(index * 2),
    })),
    sessions: numbers.map((index) => ({
      id: `session-${index}`, task_id: `task-${index}`, session_type: 'claude_agent', agent_session_id: `agent-${index}`, command: `claude --resume agent-${index} --settings settings.json`, cwd: `C:/projects/one/.kangentic/worktrees/${index}`,
      permission_mode: 'default', prompt: sentence(random, 40), status: 'exited', exit_code: 0, started_at: minute(index), exited_at: minute(index + 90), total_cost_usd: Math.round(random() * 1000) / 100, total_input_tokens: 1000 + index, total_output_tokens: 500 + index,
      model_id: 'claude-opus', model_display_name: 'Opus', total_duration_ms: 60_000 + index, tool_call_count: index % 90, lines_added: index % 400, lines_removed: index % 70, files_changed: index % 12,
    })),
    task_attachments: numbers.map((index) => ({ id: `attachment-${index}`, task_id: `task-${index % 500}`, filename: `picture-${index}.png`, file_path: `C:/projects/one/.kangentic/tasks/${index}/picture.png`, media_type: 'image/png', size_bytes: 1000 + index, created_at: minute(index) })),
  };
}

const hex = (random, length) => Array.from({ length }, () => Math.floor(random() * 16).toString(16)).join('');
const uuidOf = (random) => [8, 4, 4, 4, 12].map((length) => hex(random, length)).join('-');
const momentOf = (line) => new Date(Date.UTC(2026, 5, 12, 10) + line * 1700).toISOString();

/** Lines of a source file as an agent's tool gives them: numbered, with quotes and a few characters beyond ASCII. */
const sourceText = (random, lines) => Array.from({ length: lines }, (_, line) => (line % 11 === 7
  ? `${line + 1}\t  // ${sentence(random, 8)} \u2713 "${sentence(random, 2)}"`
  : `${line + 1}\t  const ${sentence(random, 1)}${line} = await read('${sentence(random, 1)}/${sentence(random, 1)}.ts', { size: ${line} });`)).join('\n');

/** Whole turns up to `size` characters, and the 10 lines that come after them. `addTurn` adds to `lines`. */
function conversation(size, lines, addTurn) {
  for (let held = 0, counted = 0; held < size;) {
    addTurn();
    for (; counted < lines.length; counted += 1) held += lines[counted].length + 1;
  }
  const whole = lines.length;
  while (lines.length < whole + 10) addTurn();
  return { transcript: `${lines.slice(0, whole).join('\n')}\n`, more: `${lines.slice(whole, whole + 10).join('\n')}\n` };
}

/** A conversation as Claude writes it, in the shapes of crates/main/agent/adapters/claude/adapter/fixtures/parse-transcript.json. */
function claudeTranscript(size) {
  const random = randomly(2);
  const lines = [];
  let parentUuid = null;
  const add = (record) => {
    const uuid = uuidOf(random);
    lines.push(JSON.stringify({ parentUuid, isSidechain: false, userType: 'external', cwd: 'C:\\Users\\dev\\projects\\web', sessionId: 'speed', version: '2.1.304', gitBranch: 'main', ...record, uuid, timestamp: momentOf(lines.length) }));
    parentUuid = uuid;
  };
  let turn = 0;
  return conversation(size, lines, () => {
    turn += 1;
    if (turn % 8 === 1) add({ type: 'user', message: { role: 'user', content: `${sentence(random, 40)}\n<system-reminder>${sentence(random, 30)}</system-reminder>` } });
    const message = {
      id: `msg_${hex(random, 24)}`, type: 'message', role: 'assistant', model: 'claude-opus-4-8', stop_reason: 'tool_use',
      usage: { input_tokens: 4, cache_creation_input_tokens: 900 + turn, cache_read_input_tokens: 40_000 + turn * 10, output_tokens: 300 + (turn % 90), service_tier: 'standard' },
    };
    const says = (content) => add({ type: 'assistant', requestId: `req_${turn}`, message: { ...message, content: [content] } });
    says({ type: 'thinking', thinking: '', signature: hex(random, 600) });
    if (turn % 3 === 0) says({ type: 'text', text: `${sentence(random, 60)}\n\n- \`${sentence(random, 3)}\`\n- ${sentence(random, 12)}` });
    const id = `toolu_${hex(random, 24)}`;
    const edits = turn % 5 === 0;
    const result = edits ? 'The file src/app.ts has been updated successfully.' : sourceText(random, 20 + Math.floor(random() * 90));
    if (edits) says({ type: 'tool_use', id, name: 'Edit', input: { file_path: 'C:\\Users\\dev\\projects\\web\\src\\app.ts', old_string: sourceText(random, 12), new_string: sourceText(random, 15), replace_all: false } });
    else if (turn % 2) says({ type: 'tool_use', id, name: 'Read', input: { file_path: `C:\\Users\\dev\\projects\\web\\src\\file-${turn}.ts` } });
    else says({ type: 'tool_use', id, name: 'Bash', input: { command: `git log -n ${turn}`, description: sentence(random, 5) } });
    add({ type: 'user', message: { role: 'user', content: [{ tool_use_id: id, type: 'tool_result', content: result, is_error: false }] }, toolUseResult: { stdout: result, stderr: '', interrupted: false } });
  });
}

/** What Claude hands its status line, twice, so that one follows the other with a change. */
const claudeStatuses = () => [0, 1].map((step) => JSON.stringify({
  session_id: 'speed', transcript_path: 'C:\\Users\\dev\\.claude\\projects\\web\\speed.jsonl', cwd: 'C:\\Users\\dev\\projects\\web', version: '2.1.304', output_style: { name: 'default' },
  model: { id: 'claude-opus-4-8', display_name: 'Opus 4.8' },
  cost: { total_cost_usd: 1.25 + step, total_duration_ms: 840_000 + step, total_api_duration_ms: 420_000, total_lines_added: 210, total_lines_removed: 12 },
  context_window: { total_input_tokens: 90_000, total_output_tokens: 12_000, context_window_size: 200_000, used_percentage: 41 + step, remaining_percentage: 59 - step, current_usage: { input_tokens: 4, output_tokens: 700, cache_creation_input_tokens: 1200, cache_read_input_tokens: 80_000 + step } },
  rate_limits: { five_hour: { used_percentage: 12 + step, resets_at: 1_781_270_000 }, seven_day: { used_percentage: 33, resets_at: 1_781_700_000 } },
}));

/** A rollout as Codex writes it, in the shapes of crates/main/agent/adapters/codex/fixtures/codex-transcript.json. */
function codexTranscript(size) {
  const random = randomly(3);
  const lines = [];
  const add = (type, payload) => lines.push(JSON.stringify({ timestamp: momentOf(lines.length), type, payload }));
  add('session_meta', { id: 'speed', cwd: '/home/dev/web', cli_version: '0.163.0' });
  let turn = 0;
  return conversation(size, lines, () => {
    turn += 1;
    if (turn % 8 === 1) {
      add('turn_context', { cwd: '/home/dev/web', model: 'gpt-5.5', approval_policy: 'on-request' });
      add('response_item', { type: 'message', role: 'user', content: [{ type: 'input_text', text: sentence(random, 60) }] });
    }
    add('response_item', { type: 'reasoning', summary: turn % 4 ? [] : [{ type: 'summary_text', text: sentence(random, 25) }], encrypted_content: hex(random, 600) });
    if (turn % 3 === 0) add('response_item', { type: 'message', role: 'assistant', content: [{ type: 'output_text', text: sentence(random, 70) }] });
    const callId = `call_${hex(random, 24)}`;
    if (turn % 5 === 0) {
      add('response_item', { type: 'custom_tool_call', name: 'apply_patch', call_id: callId, input: `*** Begin Patch\n*** Update File: src/app.ts\n@@\n${sourceText(random, 20)}\n*** End Patch` });
      add('response_item', { type: 'custom_tool_call_output', call_id: callId, output: '{"output":"Success. Updated the following files:\\nM src/app.ts\\n","metadata":{"exit_code":0}}' });
    } else {
      add('response_item', { type: 'function_call', name: 'exec_command', arguments: JSON.stringify({ cmd: `sed -n 1,${turn}p src/file.ts`, workdir: '/home/dev/web' }), call_id: callId });
      add('response_item', { type: 'function_call_output', call_id: callId, output: sourceText(random, 20 + Math.floor(random() * 90)) });
    }
    add('token_usage_record', { thread_id: 'speed', response_id: `response-${turn}`, usage: { input_tokens: 40_000 + turn, cached_input_tokens: 39_000, cache_write_input_tokens: 0, output_tokens: 300 + (turn % 90) } });
  });
}

const writeTranscript = (write, { transcript, more }) => { write('speed.jsonl', transcript); write('more.jsonl', more); };

/** The same tasks as main sends them to a window. */
function boardTasks(count) {
  const { tasks } = boardRows(count);
  const nothing = Object.fromEntries('worktree_skip_reason pr_merge_readiness pr_head_sha pr_head_branch pr_head_repository pr_maintainer_can_push pr_head_local_sha pushed_branch external_id external_source external_url model_override effort_override agent_override permission_mode auto_command profile_id workflow_id workflow_project_id route_start_swimlane_id route_last_swimlane_id canvas_x canvas_y plan_approval auto_command_state auto_command_text auto_command_error auto_command_at detail_view_state archived_at'.split(' ').map((name) => [name, null]));
  return tasks.map((task) => ({ ...task, ...nothing, labels: JSON.parse(task.labels), issue_links: [], artifacts: [], run_mode: 'column_settings', automations_disabled: false, skipped_swimlane_ids: [], wait_swimlane_ids: [], attachment_count: 0 }));
}

/** Conversations as the index gets them: 4 pieces of about 700 characters each. A few hold a word nothing else has. */
function indexedDocuments(count) {
  const random = randomly(7);
  return Array.from({ length: count }, (_, index) => ({
    document: { corpus: 'conversation', docId: `session-${index}`, sessionId: `session-${index}`, taskId: `task-${index}`, agentSessionId: `agent-${index}`, metaJson: null },
    chunks: Array.from({ length: 4 }, (_unused, seq) => {
      const text = `${sentence(random, 130)}${index % 500 === 7 && seq === 2 ? ' zanzibar' : ''}`;
      return { seq, text, contentHash: createHash('sha1').update(text).digest('hex'), tokenEstimate: Math.ceil(text.length / 4), role: seq % 2 ? 'assistant' : 'user', tsStart: 1_780_000_000_000 + index * 1000, tsEnd: 1_780_000_000_500 + index * 1000, turnUuidStart: `turn-${index}-${seq}`, turnUuidEnd: `turn-${index}-${seq}` };
    }),
  }));
}

/** Files of the original as they are, and tasks with a long description. */
function recordsToCut(root) {
  const random = randomly(8);
  const names = ['src/main/config/board-config-manager.ts', 'src/main/db/repositories/task-repository.ts', 'src/main/retrieval/retrieval-store.ts', 'docs/index.md', 'docs/settings/settings-panel.md'];
  return {
    files: names.map((name) => ({ path: name, text: fs.readFileSync(path.join(root, name), 'utf8') })),
    tasks: Array.from({ length: 200 }, (_, index) => ({
      docId: `task-${index}`, taskId: `task-${index}`, title: sentence(random, 6), labels: ['port', 'speed'], createdAt: minute(index), updatedAt: minute(index + 5), summary: sentence(random, 30), summaryAt: minute(index + 9),
      description: Array.from({ length: 6 }, (_unused, at) => sentence(random, at === 3 ? 500 : 60)).join('\n\n'),
    })),
  };
}

/** A conversation as an agent's reader gives it: what the user asked, answers, thoughts, calls and their results. */
function transcriptEntries(size) {
  const random = randomly(4);
  const entries = [];
  const add = (kind, fields) => entries.push({ kind, uuid: uuidOf(random), ts: Date.parse(momentOf(entries.length)), ...fields });
  for (let held = 0, turn = 1; held < size; turn += 1) {
    const from = entries.length;
    if (turn % 8 === 1) add('user', { text: sentence(random, 60) });
    if (turn % 3 === 0) add('assistant', { model: 'claude-opus-4-8', blocks: [{ type: 'thinking', text: sentence(random, 40) }, { type: 'text', text: `${sentence(random, 60)}\n\n- ${sentence(random, 12)}` }] });
    const id = `toolu_${hex(random, 24)}`;
    const input = turn % 5 === 0 ? { file_path: 'src/app.ts', old_string: sourceText(random, 12), new_string: sourceText(random, 15) } : { command: `git log -n ${turn}`, description: sentence(random, 5) };
    add('assistant', { model: 'claude-opus-4-8', blocks: [{ type: 'tool_use', id, name: turn % 5 === 0 ? 'Edit' : 'Bash', input }] });
    // Every fourth result is a command's output with colors.
    const result = sourceText(random, 20 + Math.floor(random() * 90));
    add('tool_result', { toolUseId: id, isError: false, content: turn % 4 === 0 ? result.replaceAll('const', '\x1b[32mconst\x1b[0m') : result });
    held += JSON.stringify(entries.slice(from)).length;
  }
  return entries;
}

/** The app's own settings, and what a project says differently. */
function settings(root) {
  const { cases } = JSON.parse(fs.readFileSync(path.join(root, 'crates/shared/types/fixtures/default-config.json'), 'utf8'));
  return {
    base: JSON.parse(cases[0].output),
    overrides: { theme: 'light', cardDensity: 'compact', terminal: { fontSize: 15 }, git: { defaultBaseBranch: 'develop' }, labelColors: { port: '#3b82f6', speed: '#22c55e' } },
  };
}

/** Two versions of a file of 400 lines, with every tenth line changed. */
function twoVersions() {
  const old = sourceText(randomly(5), 400).split('\n');
  return { old: old.join('\n'), new: old.flatMap((line, index) => (index % 10 === 4 ? [`${line} // changed`, '  added();'] : [line])).join('\n') };
}

const REPO_FILES = 2000;
const repoFile = (index) => `packages/part-${index % 40}/src/feature-${index % 300}/file-${index}.ts`;
const codeLines = (random, count) => Array.from({ length: count }, (_, line) => `export const value${line} = '${sentence(random, 4)}';\n`).join('');

/**
 * A real repository for git to read: 5,000 commits on main and 250 on a branch that is checked out, with 400 files
 * changed there, 100 changed and not committed, and 50 new ones. No program but git runs, and only in this folder.
 */
function largeRepository(folder, git) {
  const random = randomly(6);
  const stream = [];
  const commit = (branch, number, from, changes) => {
    const message = `fix(part-${number % 40}): ${sentence(random, 7)}`;
    const who = `Dev ${number % 12} <dev-${number % 12}@example.com> ${1_770_000_000 + number * 600} +0000`;
    stream.push(`commit refs/heads/${branch}\nmark :${number}\nauthor ${who}\ncommitter ${who}\ndata ${message.length}\n${message}\n${from ? `from :${from}\n` : ''}`);
    for (const [file, text] of changes) stream.push(`M 100644 inline ${file}\ndata ${text.length}\n${text}\n`);
    stream.push('\n');
  };
  const big = codeLines(random, 12_000).split('\n').slice(0, -1);
  commit('main', 1, 0, [['src/big.ts', `${big.join('\n')}\n`], ...Array.from({ length: REPO_FILES }, (_, index) => [repoFile(index), codeLines(random, 12)])]);
  for (let number = 2; number <= 5000; number += 1) {
    const changes = [[repoFile(number % REPO_FILES), codeLines(random, 12)]];
    // The first 60 each write 200 lines of the big file.
    if (number <= 61) {
      for (let line = 0; line < 200; line += 1) big[((number - 2) * 200 + line * 7) % big.length] = `export const again${number}_${line} = '${sentence(random, 4)}';`;
      changes.push(['src/big.ts', `${big.join('\n')}\n`]);
    }
    commit('main', number, 0, changes);
  }
  for (let index = 0; index < 250; index += 1) {
    commit('work', 5001 + index, index === 0 ? 4950 : 0, [0, 1].map((side) => [repoFile((index * 2 + side) % 400), codeLines(random, 14)]));
  }
  stream.push('done\n');
  fs.mkdirSync(folder, { recursive: true });
  git(folder, 'init', '--quiet', '--initial-branch=main');
  for (const [key, value] of [['user.name', 'Dev'], ['user.email', 'dev@example.com'], ['core.autocrlf', 'false'], ['commit.gpgsign', 'false'], ['gc.auto', '0'], ['maintenance.auto', 'false'], ['core.fsmonitor', 'false']]) git(folder, 'config', key, value);
  execFileSync('git', ['-C', folder, 'fast-import', '--quiet', '--done'], { input: stream.join(''), stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  git(folder, 'update-ref', 'refs/remotes/origin/main', 'refs/heads/main');
  git(folder, 'checkout', '--quiet', 'work');
  for (let index = 0; index < 100; index += 1) fs.appendFileSync(path.join(folder, repoFile(1000 + index)), codeLines(random, 5));
  for (let index = 0; index < 50; index += 1) fs.writeFileSync(path.join(folder, `packages/new-${index}.ts`), codeLines(random, 40));
}

/** What git prints for 5,000 changed files, with a rename, a new and a binary file now and then. */
function changedFiles(separator) {
  const random = randomly(7);
  const short = ['## work...origin/work [ahead 2]'];
  const long = ['# branch.oid 0123456789abcdef0123456789abcdef01234567', '# branch.head work', '# branch.upstream origin/work', '# branch.ab +2 -0'];
  const stat = [];
  const hashes = `${'1'.repeat(40)} ${'2'.repeat(40)}`;
  for (let index = 0; index < 5000; index += 1) {
    const file = repoFile(index);
    const changes = 1 + Math.floor(random() * 60);
    if (index % 50 === 1) {
      short.push(`R  ${file}`, `old/${file}`);
      long.push(`2 R. N... 100644 100644 100644 ${hashes} R100 ${file}`, `old/${file}`);
      stat.push(` {old/packages => packages}/${file.slice('packages/'.length)} | 0`);
    } else if (index % 10 === 3) {
      short.push(`?? ${file}`);
      long.push(`? ${file}`);
      stat.push(` ${file} | ${changes} ${'+'.repeat(changes)}`);
    } else {
      short.push(`${index % 3 ? ' M' : 'M '} ${file}`);
      long.push(`1 ${index % 3 ? '.M' : 'M.'} N... 100644 100644 100644 ${hashes} ${file}`);
      stat.push(index % 90 === 7 ? ` ${file.replace('.ts', '.png')} | Bin 100 -> ${100 + index} bytes` : ` ${file} | ${changes} ${'+'.repeat(Math.ceil(changes / 2))}${'-'.repeat(Math.floor(changes / 2))}`);
    }
  }
  stat.push(' 5000 files changed, 91234 insertions(+), 45678 deletions(-)');
  return { short: `${short.join(separator)}${separator}`, long: `${long.join(separator)}${separator}`, stat: `${stat.join('\n')}\n` };
}

/** The settings of an app that runs for a while, one project's own, and the files of a board with 30 columns. */
function settingsFiles() {
  const random = randomly(9);
  const list = (count, make) => Array.from({ length: count }, (_, index) => make(index));
  const done = { hasMigratedWindowLightDismissDefault: true, hasMigratedIdleTimeoutDefault: true, hasMigratedSkipBoardConfigConfirmDefault: true, hasPurgedSeededDiscoveredModels: true, hasMigratedNativeTerminalDefaults: true };
  const profile = (index) => ({ id: `profile-${index}`, name: `Profile ${index}`, description: sentence(random, 12), columns: Object.fromEntries(list(30, (column) => [`column-${column}`, { modelOverride: index % 2 ? 'opus' : null, effortOverride: 'high', permissionMode: 'default' }])) });
  return {
    'config.json': { ...done, theme: 'night', agent: { maxConcurrentSessions: 12, idleTimeoutMinutes: 30, permissionMode: 'default', cliPaths: { claude: '/usr/bin/claude', codex: '/usr/bin/codex' } }, terminal: { fontSize: 13, panelHeight: 320 }, notifications: { cooldownSeconds: 20 } },
    'project.json': { agent: { maxConcurrentSessions: 4, permissionMode: 'plan' }, git: { defaultBaseBranch: 'develop', copyFiles: ['.env.local'] }, cardDensity: 'compact' },
    'kangentic.json': {
      version: 2,
      columns: list(30, (index) => ({ id: `column-${index}`, name: `Column ${index}`, description: sentence(random, 20), icon: 'code', color: '#3b82f6', autoSpawn: true, permissionMode: 'default', modelOverride: 'opus', automations: { onEnter: list(3, (at) => ({ name: `Message ${at}`, type: 'send_message', message: sentence(random, 80) })) } })),
      shortcuts: list(20, (index) => ({ id: `shortcut-${index}`, label: sentence(random, 3), icon: 'hammer', command: sentence(random, 8) })),
      profiles: list(12, profile),
      defaultBaseBranch: 'main',
    },
    'kangentic.local.json': { version: 2, columns: list(3, (index) => ({ id: `column-${index}`, name: `Column ${index}`, color: '#ff0000' })), shortcuts: list(3, (index) => ({ id: `mine-${index}`, label: sentence(random, 3), command: sentence(random, 8) })) },
  };
}

/** 20 sessions: the 500 events each one holds, then the 20 that come next, and a status report of each. */
function sessionActivity() {
  const random = randomly(8);
  const tools = ['Read', 'Edit', 'Grep', 'Write', 'Glob'];
  const events = (session, from, count) => Array.from({ length: count }, (_, index) => {
    const call = Math.floor((from + index) / 2);
    return {
      ts: 1_770_000_000_000 + (from + index) * 900, type: index % 2 ? 'tool_end' : 'tool_start', tool: tools[call % tools.length],
      toolId: `toolu_${String(session).padStart(4, '0')}${String(call).padStart(20, '0')}`,
      ...(index % 2 ? {} : { detail: `C:\\Users\\dev\\project\\${sentence(random, 3).replaceAll(' ', '\\')}.ts` }),
    };
  });
  const usage = (session) => ({
    contextWindow: { usedPercentage: 42.5, usedTokens: 85_000, cacheTokens: 80_000, totalInputTokens: 85_000, totalOutputTokens: 1200, contextWindowSize: 200_000 },
    cost: { totalCostUsd: 1.25, totalDurationMs: 600_000 },
    model: { id: 'claude-opus-4-8', displayName: 'Opus 4.8', effort: 'high', reportedByAgent: true },
    sessionId: `agent-${session}`, transcriptPath: `C:\\Users\\dev\\transcripts\\agent-${session}.jsonl`,
    rateLimits: [['five_hour', 'Session (5h)', 'session', 40], ['seven_day', 'Weekly (7d)', 'weekly', 12]].map(([id, label, iconKind, usedPercentage]) => ({ id, label, iconKind, usedPercentage, resetsAt: 4_000_000_000, agent: 'claude' })),
  });
  return Array.from({ length: 20 }, (_, session) => ({ id: `session-${session}`, held: events(session, 0, 500), next: events(session, 500, 20), usage: usage(session) }));
}

/** One turn of 20 agents: a prompt, tool calls, a question, a subagent, a background shell and the end. */
function agentTurns() {
  const turn = (session) => {
    const id = (call) => `toolu_${String(session).padStart(4, '0')}${String(call).padStart(20, '0')}`;
    const call = (number, tool) => [{ type: 'tool_start', tool, toolId: id(number), detail: `src/file-${number}.ts` }, { type: 'tool_end', tool, toolId: id(number) }];
    const [ask, answered] = call(5, 'Bash');
    const [launch] = call(7, 'Bash');
    const shell = `b${String(session).padStart(6, '0')}`;
    const subagentId = `a${String(session).padStart(16, '0')}`;
    return [
      { type: 'prompt' }, ...call(1, 'Read'), ...call(2, 'Grep'), ...call(3, 'Edit'), ...call(4, 'Edit'),
      ask, { type: 'idle', tool: 'Bash', detail: 'permission' }, answered,
      { type: 'subagent_start', detail: 'Explore', subagentId }, ...call(6, 'Read').map((event) => ({ ...event, subagentId })), { type: 'subagent_stop', detail: 'Explore', subagentId },
      launch, { type: 'background_shell_start', detail: shell, toolId: id(7) }, { type: 'background_shell_end', detail: shell }, { type: 'idle' },
    ].map((event, index) => ({ ts: 1_770_000_000_000 + index * 900, ...event }));
  };
  return Array.from({ length: 20 }, (_, session) => ({ id: `session-${session}`, events: turn(session) }));
}

/** 12 projects as the app's database holds them. The first is the caller's. */
const projectRows = () => Array.from({ length: 12 }, (_, index) => ({
  id: index === 0 ? 'aaaaaaaa-0000-4000-8000-000000000001' : `bbbbbbbb-0000-4000-8000-${String(index).padStart(12, '0')}`,
  name: `Project ${index}`, path: `/repos/project-${index}`, github_url: null, default_agent: 'claude', default_model: null, default_effort: null, group_id: null,
  position: index, last_opened: '2026-01-01T00:00:00.000Z', created_at: '2026-01-01T00:00:00.000Z',
}));
/** Calls of the tool that adds a task, which has the most arguments. */
function taskCalls() {
  const random = randomly(9);
  return Array.from({ length: 100 }, (_, index) => ({ title: sentence(random, 6), description: sentence(random, 120), ...(index % 2 ? { labels: ['bug', 'windows'], priority: index % 4 } : {}), ...(index % 5 ? {} : { column: 'Planning' }) }));
}

const MAKERS = {
  'mcp-server': ({ write }, { root }) => { write('app-servers.json', fs.readFileSync(path.join(root, 'crates/libraries/mcp-server/fixtures/app-servers.json'), 'utf8')); write('calls.json', taskCalls()); },
  'tool-server': ({ write }) => write('projects.json', projectRows()),
  'activity-tracking': ({ write }) => write('sessions.json', sessionActivity()),
  'app-messages-sessions': ({ write }) => write('turns.json', agentTurns()),
  'app-config': ({ write }) => { for (const [name, value] of Object.entries(settingsFiles())) write(name, `${JSON.stringify(value, null, 2)}\n`); },
  'git-core': ({ write, folder }, { git }) => {
    const repository = path.join(folder, 'repository');
    largeRepository(repository, git);
    const { short, stat } = changedFiles('\0');
    write('status.txt', short);
    write('stat.txt', stat);
    write('log.txt', git(repository, 'log', '--topo-order', '--format=%H%x1f%h%x1f%P%x1f%an%x1f%aI%x1f%s', 'main'));
    write('blame.txt', git(repository, 'blame', '--line-porcelain', 'main', '--', 'src/big.ts'));
  },
  'git-worktrees': ({ write }) => write('status.txt', changedFiles('\0').long),
  'shared-domain': ({ write }, { root }) => { write('entries.json', transcriptEntries(1_000_000)); write('output.json', terminalOutput(root)); write('settings.json', settings(root)); write('versions.json', twoVersions()); },
  'search-index': ({ write }) => { write('board.json', boardRows(2000)); write('documents.json', indexedDocuments(2000)); },
  embeddings: ({ write }, { root }) => write('records.json', recordsToCut(root)),
  'core-link': ({ write }) => write('tasks.json', boardTasks(2000)),
  'agent-claude': ({ write }) => { writeTranscript(write, claudeTranscript(5_000_000)); write('statuses.json', claudeStatuses()); },
  'agents-codex-aider': ({ write }) => writeTranscript(write, codexTranscript(5_000_000)),
  'db-repositories': ({ write }) => write('board.json', boardRows(2000)),
  database: ({ write }) => write('board.json', boardRows(2000)),
  'pty-output': ({ write }, { root }) => write('output.json', terminalOutput(root)),
  'pty-host': ({ write }, { root }) => write('output.json', terminalOutput(root)),
  'terminal-view': ({ write }, { root }) => write('output.json', terminalOutput(root)),
};

export function makeInput(part, folder, tools) {
  const write = (name, value) => {
    const file = path.join(folder, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, typeof value === 'string' ? value : JSON.stringify(value));
  };
  MAKERS[part]?.({ write, folder }, tools);
}
