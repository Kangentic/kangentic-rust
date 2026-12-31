/**
 * A relay and a push service on this computer, and a phone that speaks the original's own protocol, for the check of the
 * phone link. The relay is the one of `tests/unit/mobile-bridge/relay-double.ts`: it joins the two ends of a slot and
 * reads nothing. As the real one does, it keeps what the first end sends until the second is there, because the desktop
 * begins once and waits. It also ends the other end of a slot when one leaves, so the desktop has to dial again.
 */
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { WebSocket, WebSocketServer } from 'ws';
import { sleep } from '../port-bench/cdp.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

/** The protocol package has no built form in a checkout, so this makes one. Who only loads it needs no `esbuild`. */
export async function buildProtocol(outfile) {
  const { build } = await import('esbuild');
  await build({
    entryPoints: [path.join(ROOT, 'packages', 'protocol', 'src', 'index.ts')], outfile, bundle: true, platform: 'node', format: 'esm', logLevel: 'error',
  });
}

export async function loadProtocol(work) {
  const outfile = path.join(work, 'protocol.mjs');
  await buildProtocol(outfile);
  return import(pathToFileURL(outfile).href);
}

const listen = (server) => new Promise((resolve) => { server.listen(0, '127.0.0.1', () => resolve(server.address().port)); });

/** What the real relay closes one end with when the other has left. */
const PEER_CLOSED = 4000;

/** `seen` has each frame that passed, for a look at whether anything in it can be read. */
export async function startRelay() {
  const slots = new Map();
  const seen = [];
  const dials = [];
  const server = http.createServer((request, response) => {
    response.writeHead(request.url.startsWith('/healthz') ? 200 : 404, { 'content-type': 'application/json' });
    response.end(JSON.stringify({ status: 'ok', version: '9.9.9' }));
  });
  const sockets = new WebSocketServer({ server });
  sockets.on('connection', (socket, request) => {
    const query = new URL(request.url, 'http://localhost').searchParams;
    const slot = query.get('slot');
    dials.push({ role: query.get('role'), names: [...query.keys()], agent: request.headers['user-agent'] ?? null });
    const ends = (slots.get(slot) ?? []).filter((end) => end.readyState === WebSocket.OPEN);
    if (ends.length === 2) {
      socket.close(1013);
      return;
    }
    const isDesktop = query.get('role') === 'desktop';
    slots.set(slot, [...ends, socket]);
    for (const [data, binary] of ends[0]?.parked?.splice(0) ?? []) socket.send(data, { binary });
    socket.parked = [];
    socket.on('message', (data, isBinary) => {
      seen.push({ isDesktop, bytes: Buffer.from(data) });
      const other = slots.get(slot)?.find((end) => end !== socket && end.readyState === WebSocket.OPEN);
      if (other) other.send(data, { binary: isBinary });
      else socket.parked.push([data, isBinary]);
    });
    socket.on('close', () => {
      const ends = slots.get(slot) ?? [];
      // One that was closed here is not in the slot any more, and somebody new may be.
      if (!ends.includes(socket)) return;
      const left = ends.filter((end) => end !== socket);
      slots.delete(slot);
      left.forEach((end) => end.close(PEER_CLOSED));
    });
  });
  const port = await listen(server);
  return {
    url: `ws://127.0.0.1:${port}`,
    seen,
    dials,
    /** Ends every connection, as a relay that starts again does. */
    cut() { for (const end of sockets.clients) end.terminate(); },
    close() {
      for (const end of sockets.clients) end.terminate();
      return new Promise((resolve) => { server.close(resolve); });
    },
  };
}

/** Takes each push message. */
export async function startPushService() {
  const messages = [];
  const server = http.createServer((request, response) => {
    let text = '';
    request.on('data', (piece) => { text += piece; });
    request.on('end', () => {
      messages.push({ method: request.method, type: request.headers['content-type'], accept: request.headers.accept, body: JSON.parse(text) });
      response.writeHead(200, { 'content-type': 'application/json' });
      response.end(JSON.stringify({ data: { status: 'ok', id: 'ticket' } }));
    });
  });
  const port = await listen(server);
  return { url: `http://127.0.0.1:${port}/push`, messages, close: () => new Promise((resolve) => { server.close(resolve); }) };
}

/** What `wait` gives once it is something, or an error that says `what` did not come. */
export async function until(what, wait, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const found = await wait();
    if (found) return found;
    if (Date.now() > deadline) throw new Error(`${what} did not come within ${timeoutMs} ms`);
    await sleep(50);
  }
}

function dial(relay, slot) {
  const socket = new WebSocket(`${relay}?slot=${slot}&role=phone`);
  const frames = [];
  let wake = () => undefined;
  socket.on('message', (data) => {
    frames.push(new Uint8Array(data));
    wake();
  });
  return new Promise((resolve, reject) => {
    socket.once('error', reject);
    socket.once('open', () => resolve({
      socket,
      send: (bytes) => socket.send(bytes),
      onFrame(take) {
        wake = () => { while (frames.length > 0) take(frames.shift()); };
        wake();
      },
      next: () => until('a frame of the desktop', () => frames.shift()),
    }));
  });
}

/** One phone and its link to one desktop. Two that are given the same `keys` are one phone that is paired with two desktops. */
export function makePhone(protocol, name, keys = protocol.generateX25519KeyPair()) {
  const phone = { id: protocol.bytesToHex(keys.publicKey), name, events: [], errors: [], desktopKey: undefined, eventsAtAnswer: 0 };
  let link;
  let streams;
  let last = 0;
  const answers = new Map();

  /** Shows the code, and gives the digits both sides should have. `confirm` is the tap on Confirm. */
  phone.pair = async (uri, { token } = {}) => {
    const code = protocol.decodePairingQrPayload(uri);
    phone.desktopKey = code.desktopStaticPublicKey;
    const pairing = await dial(code.relayAddress, protocol.derivePairingSlotId(code.pairingToken));
    const handshake = protocol.createPairingInitiatorHandshake({
      localStatic: keys, remoteStatic: code.desktopStaticPublicKey, pairingToken: token ?? code.pairingToken,
    });
    pairing.send(handshake.writeMessage(new TextEncoder().encode(name)).message);
    if (token) return { code, leave: () => pairing.socket.close() };
    const { split } = handshake.readMessage(await pairing.next());
    const { digits } = protocol.deriveShortAuthenticationString(handshake.getHandshakeHash());
    return {
      code, digits, confirm: () => pairing.send(protocol.sealPairingConfirm(split[0])), leave: () => pairing.socket.close(),
    };
  };

  function take(frame) {
    try {
      const { kind, payload } = protocol.unwrapSessionFrame(frame);
      if (kind === protocol.SessionFrameKind.Handshake) {
        const handshake = protocol.createKKHandshake({ initiator: false, localStatic: keys, remoteStatic: phone.desktopKey });
        handshake.readMessage(payload);
        link.send(protocol.wrapSessionFrame(protocol.SessionFrameKind.Handshake, handshake.writeMessage(new Uint8Array(0)).message));
        streams = protocol.deriveSecretstreamPair(handshake.getChainingKey(), false);
        return;
      }
      const { tag, plaintext } = streams.receive.open(payload);
      if (tag === protocol.FrameTag.Final) {
        phone.isRevoked = true;
        return;
      }
      const message = protocol.decodeMessage(plaintext);
      if (message.type === 'event') phone.events.push(message.event);
      else if (message.type === 'capability-response') {
        // A terminal that is opened from this answer goes on with the events that come after it.
        phone.eventsAtAnswer = phone.events.length;
        answers.get(message.requestId)?.(message);
      }
    } catch (error) {
      phone.errors.push(error.message);
    }
  }

  phone.connect = async (relay) => {
    streams = undefined;
    link = await dial(relay, protocol.deriveSessionSlotId(phone.desktopKey, keys.publicKey));
    link.onFrame(take);
    await until('the handshake of the desktop', () => streams, 60_000);
  };
  phone.leave = () => link?.socket.close();
  phone.isConnected = () => link?.socket.readyState === WebSocket.OPEN;

  /** Asks one verb, and gives the answer without its number. */
  phone.ask = (verb, payload, timeoutMs = 20_000) => new Promise((resolve) => {
    last += 1;
    const requestId = `request-${last}`;
    const timer = setTimeout(() => resolve({ failed: `no answer within ${timeoutMs} ms` }), timeoutMs);
    answers.set(requestId, ({ requestId: _, type: __, ...answer }) => {
      clearTimeout(timer);
      answers.delete(requestId);
      resolve(answer);
    });
    const message = protocol.encodeMessage({ type: 'capability-request', requestId, verb, payload });
    link.send(protocol.wrapSessionFrame(protocol.SessionFrameKind.Application, streams.send.seal(message)));
  });
  return phone;
}
