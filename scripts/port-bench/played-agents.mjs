/**
 * Busy agents that are not there: what the core and the terminal host would tell the port's page about them, told in
 * the page itself. So the real window can be measured with 80 of them on a computer where no agent may start.
 *
 * Each does what `mock-terminal-agent.js` does: it redraws ten times a second, calls a tool every five seconds with a
 * hook before and after it and a status line, and answers a key by swapping its block. The page asks and hears
 * through the same functions as always. What is typed goes to the window's program, and then through it to the core and
 * back before the letter comes. Each piece of output takes the second way too. The core stands in for the terminal host,
 * which is as far from the window, and a real key needs one call less. What is not in it: the terminal host's own work,
 * an agent, and the window's work for the pushes.
 *
 * With `isHosted` only the news are played here. The terminals are in the real terminal host, which `played-host.mjs`
 * starts with agents that are no programs, so keys and output go the way they go in the app.
 */

/* global window, performance, TextEncoder */

/** Runs in the page before its program does. */
export function playAgents({ colors, projectId, taskIds, isHosted }) {
  const { core } = window.__TAURI__;
  const ask = core.invoke.bind(core);
  const FIRST_NUMBER = 1_000_000;
  const encoder = new TextEncoder();
  const agents = [];
  const byTerminal = new Map();
  const byNumber = new Map();
  let pushes = null;
  let revision = 0;
  let joins = FIRST_NUMBER;
  /** When each key was sent, came back and was taken in, for whoever follows them. */
  const ways = [];
  /** What the page wanted to show on the desktop. It stays here, so that no notice comes up over the work of a person. */
  const notices = [];
  const played = { agents, ways, notices, told: 0, bytes: 0, isBusy: true, pieces: null, asked: null };
  window.__played = played;

  const push = (channel, method, params) => {
    if (!pushes) return;
    revision += 1;
    played.told += 1;
    pushes(JSON.stringify({ change: { revision, change: { channel, method, params } } }));
  };

  /** For news of something that is no agent. */
  played.push = push;

  /** To the core and back through the window's program and a channel, as output comes from the terminal host. */
  const comeAcross = async () => {
    const updates = new core.Channel();
    const came = new Promise((resolve) => { updates.onmessage = resolve; });
    const following = ask('core_follow', { topic: 'window.asks', updates });
    await came;
    // Not before it came: letting go early can cancel the update that is waited for.
    void following.then((number) => ask('core_unfollow', { number }));
  };

  const block = (agent) => [1, 2].map((row) => `\x1b[${row};1H\x1b[48;2;${colors[agent.color].join(';')}m${' '.repeat(8)}\x1b[0m`).join('');
  const input = (agent) => `\x1b[1;11H> ${agent.typed.slice(-20).padEnd(20)}`;
  const lines = (agent) => {
    let output = '';
    for (let row = 4; row < agent.rows; row += 1) {
      const number = agent.step + row;
      const line = `${number} reading src/renderer/file-${number % 97}.ts and checking ${number * 7} lines of it`;
      output += `\x1b[${row};1H\x1b[3${1 + (number % 6)}m${line.slice(0, agent.columns - 1)}\x1b[0m\x1b[K`;
    }
    return output;
  };
  const picture = (agent) => `\x1b[?1049h\x1b[?25l\x1b[2J${block(agent)}${input(agent)}${lines(agent)}`;

  /** The next output waits until the page has drawn the last, as the window's program does it. */
  const send = async (agent, text) => {
    if (!agent.updates) return;
    agent.waiting += text;
    if (agent.isSending) return;
    agent.isSending = true;
    while (agent.waiting !== '' && agent.isDrawn) {
      await comeAcross();
      // A new join has asked for the whole picture meanwhile.
      if (agent.waiting === '') break;
      const holdsLetter = agent.waiting.includes('48;2;');
      const bytes = encoder.encode(agent.waiting);
      agent.waiting = '';
      agent.isDrawn = false;
      const cameAt = performance.now();
      agent.updates?.onmessage(bytes.buffer);
      if (holdsLetter && ways.length > 0) Object.assign(ways.at(-1), { cameAt, takenAt: performance.now() });
    }
    agent.isSending = false;
  };

  const type = async (agent, text) => {
    ways.push({ sentAt: performance.now() });
    // A number that no terminal has, so the window's program does all but the typing.
    await ask('terminal_type', { number: FIRST_NUMBER, text });
    const isErase = text === '\x7f' || text === '\b';
    if (!isErase && !/^[a-z]$/.test(text)) return;
    agent.typed = isErase ? agent.typed.slice(0, -1) : agent.typed + text;
    agent.color = 1 - agent.color;
    await send(agent, block(agent) + input(agent));
  };

  const rowOf = ({ sessionId, taskId }) => ({
    id: sessionId, taskId, projectId, pid: 4242, status: 'running', shell: 'powershell', cwd: 'C:\\project',
    startedAt: new Date().toISOString(), exitCode: null, resuming: false, agentSessionId: sessionId,
  });
  const about = ({ sessionId, taskId }) => ({ sessionId, taskId, projectId });
  const tellActivity = (agent, reason) => push('session:activity', 'sessions.onActivity', { ...about(agent), state: 'thinking', reason });
  const tellEvent = (agent, event) => push('session:event', 'sessions.onEvent', { ...about(agent), event: { ts: Date.now(), tool: 'Read', ...event } });
  const usageOf = (agent) => {
    const usedTokens = 64_000 + agent.step * 40;
    return {
      contextWindow: { usedPercentage: Math.min(95, usedTokens / 2000), usedTokens, cacheTokens: 60_000, totalInputTokens: usedTokens, totalOutputTokens: 800, contextWindowSize: 200_000 },
      cost: { totalCostUsd: agent.step * 0.0007, totalDurationMs: agent.step * 100 },
      model: { id: 'claude-haiku-4-5-20251001', displayName: 'Haiku 4.5' },
    };
  };
  const callTool = (agent) => {
    if (!played.isBusy) return;
    tellEvent(agent, { type: 'tool_start', detail: `src/renderer/file-${agent.step}.ts` });
    tellActivity(agent, { kind: 'tool', pendingCount: 1, currentTool: 'Read' });
    setTimeout(() => {
      tellEvent(agent, { type: 'tool_end' });
      tellActivity(agent, { kind: 'turn-active' });
      push('session:usage', 'sessions.onUsage', { ...about(agent), data: usageOf(agent) });
    }, 500);
  };

  /** 120 by 30 is the size at which both apps start a terminal, and one that nobody looks at keeps it. */
  played.start = (count) => {
    while (agents.length < count) {
      const place = agents.length;
      const agent = {
        taskId: taskIds[place], sessionId: `00000000-0000-4000-8000-${String(place).padStart(12, '0')}`, terminal: FIRST_NUMBER + place,
        color: 0, typed: '', step: 0, rows: 30, columns: 120, waiting: '', isDrawn: true, isSending: false, updates: null, number: null,
      };
      agents.push(agent);
      byTerminal.set(agent.terminal, agent);
      if (isHosted) tellHost({ start: { id: agent.sessionId, columns: agent.columns, rows: agent.rows } });
      push('session:status', 'sessions.onStatus', { sessionId: agent.sessionId, projectId, session: rowOf(agent) });
      push('session:firstOutput', 'sessions.onFirstOutput', { sessionId: agent.sessionId, projectId });
      tellActivity(agent, { kind: 'turn-active' });
      setInterval(() => {
        if (!played.isBusy) return;
        agent.step += 1;
        if (!isHosted) void send(agent, lines(agent));
      }, 100);
      setTimeout(() => { callTool(agent); setInterval(() => callTool(agent), 5000); }, Math.random() * 5000);
    }
  };

  /** One tool call of each agent now, and one more picture of each, for whoever wants hours of work in a minute. */
  played.hurry = { callTools: () => agents.forEach(callTool), print: () => agents.forEach((agent) => { agent.step += 1; void send(agent, lines(agent)); }) };

  const tellHost = (what) => window.__tellHost(JSON.stringify(what));

  const decoder = new TextDecoder();
  /** The way of the last key, when this output is the first answer to it. */
  const wayAnsweredBy = (output) => {
    const way = ways.at(-1);
    return way && !way.cameAt && output instanceof ArrayBuffer && decoder.decode(output).includes('48;2;') ? way : null;
  };

  /** Notes when the answer to a key reaches the page and when the page has taken it in. */
  const noteAnswers = (updates) => {
    const hear = updates.onmessage;
    updates.onmessage = (message) => {
      const cameAt = performance.now();
      const way = wayAnsweredBy(message);
      played.bytes += message.byteLength ?? 0;
      const piece = { cameAt, bytes: message.byteLength ?? 0 };
      played.pieces?.push(piece);
      hear(message);
      piece.takenAt = performance.now();
      if (way) Object.assign(way, { cameAt, takenAt: performance.now() });
    };
  };

  /** The same as below for terminals that the terminal host has. */
  const invokeHosted = (command, members) => {
    if (command === 'terminal_join') noteAnswers(members.updates);
    if (command === 'terminal_type' && /^[a-z\x7f\b]+$/.test(members.text)) ways.push({ sentAt: performance.now() });
    if (command === 'core_request' && members.name === 'session:setFocused') tellHost({ show: JSON.parse(members.params).sessionIds });
    const asked = ask(command, members);
    if (command === 'terminal_drawn') {
      const note = { drawnAt: performance.now() };
      played.pieces?.push(note);
      // The answer carries what the terminal printed meanwhile.
      void asked.then((answer) => {
        note.answeredAt = performance.now();
        note.carried = answer?.byteLength ?? 0;
        played.bytes += note.carried;
        const way = wayAnsweredBy(answer);
        if (!way) return;
        way.cameAt = note.answeredAt;
        // The page hears the answer after this, and takes it in before the next task.
        setTimeout(() => { way.takenAt = performance.now(); }, 0);
      });
    }
    return asked;
  };

  /**
   * A size for a session, and its picture once it has that. The core here has no sessions and refuses the first, so the window asks it
   * for the task's attachments in its place, which is a question of the same length. The host hears the size from this page.
   */
  const askHostedAfter = (command, { params, ...members }) => {
    const { name, params: size, snapshot } = JSON.parse(params);
    const first = JSON.stringify(answer(name, size));
    const instead = { name: 'attachment:list', params: { taskId: ofSession(snapshot.sessionId).taskId }, snapshot };
    return ask(command, { ...members, params: JSON.stringify(instead) }).then((bytes) => {
      const both = typeof bytes === 'string' ? bytes : decoder.decode(bytes);
      if (!both.startsWith('[[],')) throw new Error(`not a task without attachments: ${both.slice(0, 80)}`);
      return `[${first}${both.slice(3)}`;
    });
  };

  const ofSession = (sessionId) => agents.find((agent) => agent.sessionId === sessionId);
  /** What the core of the finished app answers about a played session. Undefined leaves the question to the core here, which knows no sessions. */
  const answer = (name, params) => {
    if (name === 'pty-host:snapshotAfter') {
      const first = answer(params.name, params.params);
      const snapshot = answer('pty-host:snapshot', params.snapshot);
      return snapshot && [first, snapshot];
    }
    const agent = ofSession(params?.sessionId);
    if (!agent) return undefined;
    if (isHosted && name !== 'session:resize') return undefined;
    if (name === 'pty-host:snapshot') return { data: picture(agent), place: { terminal: agent.terminal, offset: 0 } };
    if (name === 'session:resize') {
      const colsChanged = params.cols > 0 && params.cols !== agent.columns;
      if (params.cols > 0 && params.rows > 0) Object.assign(agent, { columns: params.cols, rows: params.rows });
      if (isHosted) tellHost({ resize: { id: agent.sessionId, columns: agent.columns, rows: agent.rows } });
      else void send(agent, picture(agent));
      return { colsChanged };
    }
    return undefined;
  };

  /** What a question is called in the notes, and the size that a terminal is given. */
  const nameOf = (command, members) => {
    if (command !== 'core_request') return command;
    const params = JSON.parse(members.params);
    if (![members.name, params?.name].includes('session:resize')) return members.name;
    const { cols, rows } = params.params ?? params;
    return `${members.name} ${cols}x${rows}`;
  };

  // What Tauri puts there is frozen, so another one takes its place.
  const invoke = (command, members) => {
    const answered = answerTo(command, members);
    if (!played.asked) return answered;
    const note = { what: nameOf(command, members), from: performance.now(), to: null };
    played.asked.push(note);
    const end = () => { note.to = performance.now(); };
    void Promise.resolve(answered).then((given) => {
      end();
      const length = given?.length ?? given?.byteLength ?? 0;
      if (length > 100_000) note.what += ` with ${(length / 1024).toFixed(0)} KB`;
    }, (error) => {
      end();
      // Some questions have no answer in a core without agents, and then the page does something else than in the app.
      note.what += ` FAILED: ${error?.message ?? error}`;
    });
    return answered;
  };
  const answerTo = (command, members) => {
    if (command === 'core_request' && ['notification:show', 'window:flashFrame'].includes(members.name)) {
      notices.push({ name: members.name, ...JSON.parse(members.params) });
      return Promise.resolve('null');
    }
    if (isHosted && members?.name === 'pty-host:snapshotAfter') return askHostedAfter(command, members);
    if (command === 'core_request') {
      const given = answer(members.name, JSON.parse(members.params));
      if (given !== undefined) return comeAcross().then(() => JSON.stringify(given));
    }
    if (command === 'core_follow' && members.topic === 'app.push') {
      const hear = members.updates.onmessage;
      pushes = hear;
      members.updates.onmessage = (text) => {
        const update = JSON.parse(text);
        if (update.whole) revision = update.whole.revision;
        else {
          revision += 1;
          update.change.revision = revision;
        }
        hear(JSON.stringify(update));
      };
    }
    if (isHosted) return invokeHosted(command, members);
    if (command === 'terminal_join' && byTerminal.has(members.terminal)) {
      const agent = byTerminal.get(members.terminal);
      // Each join has a number of its own, as in the window. The leave of the join before can still be on its way.
      joins += 1;
      Object.assign(agent, { updates: members.updates, isDrawn: true, waiting: '', number: joins });
      byNumber.set(joins, agent);
      return Promise.resolve(joins);
    }
    const agent = byNumber.get(members?.number);
    if (!agent) return ask(command, members);
    if (command === 'terminal_type') return type(agent, members.text);
    if (command === 'terminal_drawn') {
      return ask(command, { number: FIRST_NUMBER }).then(() => {
        if (agent.number !== members.number) return undefined;
        agent.isDrawn = true;
        return send(agent, '');
      });
    }
    if (command === 'terminal_leave') {
      if (agent.number === members.number) agent.updates = null;
      byNumber.delete(members.number);
      return Promise.resolve(null);
    }
    return ask(command, members);
  };
  Object.defineProperty(window.__TAURI__, 'core', { value: { ...core, invoke } });
}
