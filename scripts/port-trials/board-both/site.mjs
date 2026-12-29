/**
 * A site of this computer for the steps of board-both.mjs that need a page: one to press on, one that misbehaves, one behind
 * a sign-in, and what a link of a task can lead to.
 */
import http from 'node:http';

/** The same in both apps, since the address stands in the answers and the files. */
export const PORT = 47813;
export const SITE = `http://127.0.0.1:${PORT}`;

const page = (title, body, style = '') => `<!doctype html><html><head><title>${title}</title><link rel="icon" href="data:,">
<style>body{margin:0;font:16px Arial;background:#fff}${style}</style></head><body>${body}</body></html>`;

const PAGES = {
  '/': () => page('First', `<h1 id="head">First page</h1>
    <button id="count" style="width:120px;height:40px" onclick="this.textContent = 'pressed ' + (window.pressed = (window.pressed ?? 0) + 1)">Press me</button>
    <button class="twin">Twin</button><button class="twin">Twin</button><button style="display:none">Press me</button>
    <input id="name" placeholder="Name"><textarea id="long"></textarea>
    <form id="form" onsubmit="event.preventDefault(); document.getElementById('sent').textContent = 'sent ' + this.q.value"><input name="q" id="q"></form><p id="sent"></p>
    <select id="pick" onchange="document.getElementById('picked').textContent = this.value"><option value="a">Apple</option><option value="b">Berry</option></select><p id="picked"></p>
    <div id="hover" style="width:100px;height:30px;background:#ddd" onmouseenter="this.textContent = 'over'">hover</div>
    <div id="from" style="width:60px;height:60px;background:#1a7f37"></div><div id="to" style="width:60px;height:60px;background:#0969da"></div><p id="dragged"></p>
    <div id="drop" style="width:200px;height:60px;background:#fff8c5" ondragover="event.preventDefault()" ondrop="event.preventDefault(); this.textContent = [...event.dataTransfer.files].map((file) => file.name + ' ' + file.size).join()">drop</div>
    <div id="box" style="width:100px;height:80px;overflow:auto"><div style="height:600px">tall</div></div>
    <a id="second" href="/second">Second</a> <a id="blank" href="/second" target="_blank">New</a> <a id="file" href="/file.txt" download>File</a>
    <button id="ask" onclick="this.textContent = 'said ' + confirm('Sure?')">Ask</button>
    <div style="height:1500px"></div><p id="end">The end</p>
    <script>
      console.log('hello', { a: 1 }); console.warn('careful'); console.error('bad');
      let held = false;
      const { from, to } = Object.fromEntries(['from', 'to'].map((id) => [id, document.getElementById(id)]));
      from.onmousedown = () => { held = true; };
      to.onmouseup = () => { if (held) document.getElementById('dragged').textContent = 'dragged'; };
      addEventListener('keydown', (event) => { document.body.dataset.key = [event.ctrlKey && 'Ctrl', event.shiftKey && 'Shift', event.key].filter(Boolean).join('+'); });
      fetch('/data.json'); fetch('/missing');
    </script>`),
  '/second': () => page('Second', '<h1>Second page</h1><a href="/">Back to first</a>', 'body{background:#ddf4ff}'),
  '/late': () => page('Late', '<script>setTimeout(() => { document.body.innerHTML = "<p id=late>It came</p>"; }, 700)</script>'),
  '/stay': () => page('Stay', '<button id="touch">Touch</button><script>onbeforeunload = (event) => { event.preventDefault(); return "stay"; };</script>'),
  '/sign-in': () => page('Sign in', '<button id="sign" onclick="document.cookie = \'signed=yes; path=/; max-age=86400\'; this.textContent = \'signed in\'">Sign in</button>'),
  '/keys': () => page('Keys', `<p id="keys"></p><input id="field"><form id="form"><input id="query"></form><p id="sent"></p><input id="digits"><p id="kept"></p>
    <div id="target" style="width:200px;height:80px">target</div><a id="link" href="/second" style="display:inline-block;padding:20px">link</a><p id="presses"></p><script>
    const add = (id, words) => { document.getElementById(id).textContent += words + ' '; };
    addEventListener('keydown', (event) => add('keys', event.key), true);
    document.getElementById('form').onsubmit = (event) => { event.preventDefault(); add('sent', document.getElementById('query').value); };
    const digits = document.getElementById('digits');
    digits.onkeydown = (event) => { if (/^[a-z]$/.test(event.key)) event.preventDefault(); };
    digits.oninput = () => { document.getElementById('kept').textContent = digits.value; };
    for (const name of ['contextmenu', 'auxclick']) addEventListener(name, (event) => { add('presses', name + ' ' + event.target.id + ' ' + event.button); if (name === 'contextmenu') event.preventDefault(); });
  </script>`),
  '/modal': () => page('Modal', `<form><button type="button" onclick="say('form')">Save</button></form>
    <div id="backdrop" onclick="say('backdrop'); this.remove(); document.getElementById('modal').remove()"></div>
    <div id="modal" role="dialog" aria-modal="true"><h2>Edit task</h2><button onclick="say('box')">Save</button><button onclick="say('confirm')">Confirm</button>
    <button style="display:none" onclick="say('hidden')">Delete</button><button onclick="say('delete')">Delete</button></div><p id="clicks"></p>
    <script>const say = (words) => { document.getElementById('clicks').textContent += words + ' '; };</script>`,
  '#backdrop{position:fixed;inset:0;background:rgba(0,0,0,.4)}#modal{position:fixed;top:120px;left:120px;width:320px;padding:16px;background:#fff}'),
  '/opener': () => page('Opener', `<p id="told"></p><button id="look">Look</button><p id="there"></p><button id="open">Open</button><button id="shut">Shut</button><button id="script">Script</button><script>
    document.cookie = 'shared=yes; path=/';
    let other = null;
    const on = (id, work) => { document.getElementById(id).onclick = work; };
    addEventListener('message', (event) => { document.getElementById('told').textContent = event.data; });
    on('open', () => { other = open('/popup', '_blank', 'width=520,height=640'); });
    on('look', () => { document.getElementById('there').textContent = other === null ? 'none' : 'closed: ' + other.closed; });
    on('shut', () => other.close());
    on('script', () => { document.getElementById('script').textContent = String(open('javascript:alert(1)', '_blank')); });
  </script>`),
  '/popup': () => page('Popup', `<h1>Popup</h1><script>
    opener?.postMessage(['opener: ' + (opener !== null), 'cookies: ' + document.cookie, 'agent: ' + (navigator.userAgent.match(/(Electron|Kangentic)[^ ]*/gi) ?? ['no app']).join(' ')].join(', '), '*');
  </script>`),
  '/hostile': () => page('Hostile', `<p id="said">nothing yet</p><script>
    const said = [];
    const say = (name, value) => { said.push(name + ': ' + value); document.getElementById('said').textContent = said.join('\\n'); };
    say('electron', typeof window.electronAPI); say('tauri', typeof window.__TAURI__ + ' ' + typeof window.__TAURI_INTERNALS__);
    say('process', typeof window.process); say('require', typeof window.require);
    say('opened', String(open('about:blank')));
    say('scheme', (() => { try { location.href = 'file:///C:/Windows/win.ini'; return 'asked'; } catch (error) { return error.name; } })());
    for (const name of ['geolocation', 'notifications', 'camera', 'microphone', 'clipboard-read', 'clipboard-write'])
      navigator.permissions.query({ name }).then(({ state }) => say(name, state), (error) => say(name, error.name));
    navigator.mediaDevices?.getUserMedia({ audio: true }).then(() => say('listens', 'yes'), (error) => say('listens', error.name));
    fetch('http://127.0.0.1:1/').catch((error) => say('another port', error.name));
  </script>`, '#said{white-space:pre}'),
};

/** What a link of a task can lead to. A copy of a page is all in one file, and nothing in it runs. */
Object.assign(PAGES, {
  '/report': () => page('The report', `<h1>Numbers</h1><img src="/dot.png" width="40" height="40" alt="a dot"><p class="note">Styled from a file</p>
    <iframe src="/second" width="200" height="80"></iframe><iframe src="/second" style="display:none"></iframe>
    <button onclick="alert(1)">Runs</button><script>document.body.insertAdjacentHTML('beforeend', '<p>Made by a script</p>');</script>
    <div style="height:900px;background:linear-gradient(#ddf4ff,#fff8c5)"></div>`, '@import url("/report.css");h1{color:#8250df}'),
  // Tells whether it had the size of its view when its script ran.
  '/broken': () => page('Broken', `<h1>The site is ill</h1><script>fetch('/size?' + (innerWidth > 400 && innerHeight > 300 ? 'of the view' : innerWidth + 'x' + innerHeight));</script>`),
  // Shows live, as every answer that is no page, and tells the site what stands in its field.
  '/speak': () => page('Speak', `<input id="field" style="width:600px"><input type="password" id="word"><script>
    const field = document.getElementById('field');
    field.oninput = () => fetch('/heard?' + encodeURIComponent(field.value));
    document.getElementById(location.search === '?word' ? 'word' : 'field').focus();
  </script>`),
  // Signs in by itself, since no press reaches a page of the port the way it reaches one of the original.
  '/log-in': () => page('Log in', `<h1>Log in</h1><input type="password"><script>
    setTimeout(() => { document.cookie = 'member=yes; path=/'; document.cookie = 'kept=yes; path=/; max-age=86400'; location.href = new URLSearchParams(location.search).get('next'); }, 6000);</script>`),
  '/own-lock': () => page('Own lock', '<h1>Say the word</h1><input type="password">'),
  '/members': () => page('Members', '<h1>For members</h1>', 'body{background:#1a7f37}'),
});
const DOT = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

let site = null;
/** Every path that was asked for, with the names of the cookies that came along. */
export const asked = [];
/** The site runs from the first step on that needs it, and ends with this program. */
export async function serve() {
  if (site) return;
  site = http.createServer((request, response) => {
    const { pathname } = new URL(request.url, SITE);
    asked.push(`${request.method} ${request.url} ${(request.headers.cookie ?? '').split('; ').map((one) => one.split('=')[0]).sort().join(' ')}`.trim());
    const made = PAGES[pathname];
    if (pathname === '/members' && !request.headers.cookie?.includes('member=yes')) return void response.writeHead(302, { Location: '/log-in?next=/members' }).end();
    if (pathname === '/dot.png') return void response.writeHead(200, { 'Content-Type': 'image/png' }).end(DOT);
    if (pathname === '/report.css') return void response.writeHead(200, { 'Content-Type': 'text/css' }).end('.note{color:#cf222e;font-weight:bold}');
    if (made) return void response.writeHead(['/broken', '/speak'].includes(pathname) ? 503 : 200, { 'Content-Type': 'text/html' }).end(made());
    if (pathname === '/data.json') return void response.writeHead(200, { 'Content-Type': 'application/json' }).end('{"a":1}');
    if (pathname === '/file.txt') return void response.writeHead(200, { 'Content-Type': 'application/octet-stream' }).end('what is in the file');
    return void response.writeHead(404, { 'Content-Type': 'text/plain' }).end('no');
  });
  await new Promise((done, failed) => { site.once('error', failed); site.listen(PORT, '127.0.0.1', done); });
  site.unref();
}
