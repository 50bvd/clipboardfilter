// End-to-end test of the updates of the 2.0 app on Linux, with a fake GitHub:
// the running app finds a newer version, downloads it, refuses a wrong file,
// installs the right one (AppImage: the file is replaced) and restarts.
// The app must be built with `--features test-server`.
// Usage: dbus-run-session -- xvfb-run -a node scripts/e2e-update.js <binary>
const assert = require('node:assert/strict');
const { spawn } = require('child_process');
const crypto = require('crypto');
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'cf2-update-'));
// Two versions of an "AppImage": the same program, with something at the end
const original = fs.readFileSync(path.resolve(process.argv[2]));
const next = Buffer.concat([original, Buffer.from('new version')]);
const app = path.join(home, 'ClipboardFilter2.AppImage');
fs.writeFileSync(app, original, { mode: 0o755 });

const sleep = (ms) => new Promise(r => setTimeout(r, ms));
const sha256 = (data) => crypto.createHash('sha256').update(data).digest('hex');
const NAME = 'ClipboardFilter2_9.0.0_amd64.AppImage';
const RELEASE = 'https://github.com/50bvd/clipboardfilter/releases';
let checksum = sha256('something else');
const requests = [];
const server = http.createServer((request, response) => {
  requests.push(request.url);
  if (request.url.startsWith('/repos/')) {
    const asset = (name, size) => ({ name, size, browser_download_url: `${RELEASE}/download/v9.0.0/${name}` });
    response.end(JSON.stringify([{
      tag_name: 'v9.0.0', html_url: `${RELEASE}/tag/v9.0.0`, body: '### Added\n- News',
      assets: [asset(NAME, next.length), asset('SHA256SUMS.txt', 100)]
    }]));
  } else if (request.url.endsWith('SHA256SUMS.txt')) response.end(`${checksum}  ${NAME}\n`);
  else if (request.url.endsWith(NAME)) response.end(next);
  else response.writeHead(404).end();
});

const PORT = 4778;
const env = () => ({
  ...process.env, APPIMAGE: app, CF2_TEST_SERVER: `http://127.0.0.1:${server.address().port}`, TAURI_WEBVIEW_AUTOMATION: 'true',
  XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'), XDG_CACHE_HOME: path.join(home, 'cache')
});
let session = '';
function driver(method, url, body) {
  return new Promise((resolve, reject) => {
    const data = body && Buffer.from(JSON.stringify(body));
    const headers = data ? { 'Content-Type': 'application/json', 'Content-Length': data.length } : {};
    http.request({ host: '127.0.0.1', port: PORT, path: session + url, method, headers, agent: false }, (response) => {
      const parts = [];
      response.on('data', d => parts.push(d)).on('end', () => {
        const text = Buffer.concat(parts).toString();
        if (response.statusCode === 200) resolve(JSON.parse(text).value);
        else reject(new Error(text));
      });
    }).on('error', reject).end(data);
  });
}
const call = (channel) => driver('POST', '/execute/async', {
  script: 'const [c, done] = arguments; window.api.invoke(c).then(done, e => done("error " + e.message))', args: [channel]
});
async function until(what, check, timeout = 20000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try { last = await check(); if (last) return last; } catch (e) { last = e.message; }
    await sleep(100);
  }
  throw new Error(`Timed out: ${what} (last: ${JSON.stringify(last).slice(0, 300)})`);
}
const phase = (wanted) => until(wanted, async () => {
  const progress = await call('updates:download-state');
  return progress.phase === wanted && progress;
});
function processes() {
  return fs.readdirSync('/proc').filter(p => /^\d+$/.test(p) && Number(p) !== process.pid).flatMap((pid) => {
    try {
      if (!fs.readFileSync(`/proc/${pid}/environ`, 'utf-8').includes(home)) return [];
      return [[Number(pid), fs.readFileSync(`/proc/${pid}/cmdline`, 'utf-8').split('\0')]];
    } catch { return []; }
  });
}
const running = () => processes().filter(([, args]) => args[0] === app && args[1] !== '--filter-worker').map(([pid]) => pid);

(async () => {
  let failed = false;
  try {
    await new Promise(done => server.listen(0, '127.0.0.1', done));
    spawn('WebKitWebDriver', [`--port=${PORT}`], { env: env(), stdio: 'inherit' });
    await until('driver', () => driver('GET', '/status').then(() => true));
    const capabilities = { alwaysMatch: { 'webkitgtk:browserOptions': { binary: app, args: ['--show'] } } };
    session = `/session/${(await driver('POST', '/session', { capabilities })).sessionId}`;
    await until('page', () => driver('POST', '/execute/sync', { script: 'return !!document.querySelector(".filter-card")', args: [] }));

    const info = await call('updates:check');
    assert.equal(info.status, 'available');
    assert.equal(info.latest, '9.0.0');
    assert.equal((await call('updates:download-state')).supported, true);
    console.log('ok   finds the new version');

    await call('updates:download');
    assert.equal((await phase('error')).error, 'checksumMismatch');
    assert.equal(await call('updates:install'), false);
    assert.ok(fs.readFileSync(app).equals(original));
    console.log('ok   refuses a file with a wrong checksum');

    checksum = sha256(next);
    await call('updates:download');
    assert.equal((await phase('ready')).received, next.length);
    console.log('ok   downloads and checks the file');

    const before = running();
    assert.equal(before.length, 1);
    call('updates:install').catch(() => undefined); // The app ends before it answers
    await until('new process', () => running().some(pid => !before.includes(pid)) && !running().includes(before[0]));
    assert.ok(fs.readFileSync(app).equals(next));
    await sleep(3000);
    assert.equal(running().length, 1, 'the new version keeps running');
    assert.deepEqual(fs.readdirSync(os.tmpdir()).filter(f => f.startsWith('clipboardfilter2-update-')), []);
    console.log('ok   replaces the file and restarts');
  } catch (error) {
    failed = true;
    console.log(`FAIL ${error.message}\n${JSON.stringify(requests)}`);
  }
  for (const [pid] of processes()) try { process.kill(pid); } catch { /* already ended */ }
  await sleep(500);
  fs.rmSync(home, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
})();
