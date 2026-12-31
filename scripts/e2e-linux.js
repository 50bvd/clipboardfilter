// End-to-end test of the 2.0 app on Linux (X11): drives the real interface
// with WebKitWebDriver, and uses the real clipboard, shortcut and paste.
// Usage: dbus-run-session -- xvfb-run -a node scripts/e2e-linux.js <binary> [screenshots dir]
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('child_process');
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');
const { SAMPLE, FAKE } = require('../test/fixtures');

const binary = path.resolve(process.argv[2]);
const shots = process.argv[3];
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'cf2-e2e-'));
const env = { ...process.env, XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'), XDG_CACHE_HOME: path.join(home, 'cache'), TAURI_WEBVIEW_AUTOMATION: 'true' };
delete env.WAYLAND_DISPLAY;
const config = path.join(env.XDG_CONFIG_HOME, 'com.clipboardfilter.v2', 'config.json');
const PORT = 4777;

const sleep = (ms) => new Promise(r => setTimeout(r, ms));
async function until(what, check, timeout = 15000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try { const value = await check(); if (value) return value; last = value; } catch (e) { last = e.message; }
    await sleep(100);
  }
  throw new Error(`Timed out: ${what} (last: ${String(last).slice(0, 500)})`);
}

function start(command, args, options = {}) {
  return spawn(command, args, { env, stdio: 'inherit', ...options });
}
const run = (command, args, input) => execFileSync(command, args, { env, input, encoding: 'utf-8', timeout: 10000, stdio: ['pipe', 'pipe', 'inherit'] });
const readClipboard = () => run('xclip', ['-selection', 'clipboard', '-o']);
/** xclip stays in the background to serve the text: its outputs are not read */
const copy = (text) => execFileSync('xclip', ['-selection', 'clipboard', '-i'], { env, input: text, stdio: ['pipe', 'ignore', 'ignore'] });

let session = '';
async function driver(method, url, body) {
  // Not `fetch`: its header "Content-Type: …; charset" or its connection are
  // refused by some versions of the driver
  const { ok, value } = await new Promise((resolve, reject) => {
    const data = body && Buffer.from(JSON.stringify(body));
    const headers = data ? { 'Content-Type': 'application/json', 'Content-Length': data.length } : {};
    http.request({ host: '127.0.0.1', port: PORT, path: session + url, method, headers, agent: false }, (response) => {
      const parts = [];
      response.on('data', d => parts.push(d)).on('end', () => {
        const text = Buffer.concat(parts).toString();
        try { resolve({ ok: response.statusCode === 200, value: JSON.parse(text).value }); } catch { reject(new Error(`${url}: ${response.statusCode} ${text}`)); }
      });
    }).on('error', e => reject(new Error(`${url}: ${e.message}`)))
      .setTimeout(30000, function () { this.destroy(new Error('no answer')); }).end(data);
  });
  if (!ok) throw new Error(`${url}: ${JSON.stringify(value).slice(0, 500)}`);
  return value;
}
/** Runs the body of a function in the page. */
const page = (script, ...args) => driver('POST', '/execute/sync', { script, args });
async function screenshot(name) {
  if (shots) fs.writeFileSync(path.join(shots, `${name}.png`), Buffer.from(await driver('GET', '/screenshot'), 'base64'));
}

/** Some distributions have no WebKitWebDriver, or one that never answers
 * (E2E_NO_DRIVER): the page is then not checked. */
const hasDriver = !process.env.E2E_NO_DRIVER && (process.env.PATH || '').split(':').some(d => fs.existsSync(path.join(d, 'WebKitWebDriver')));

const steps = [];
const step = (name, action) => steps.push([name, action]);
const pageStep = (name, action) => step(name, hasDriver ? action : async () => console.log('     skipped: no WebKitWebDriver'));

step('starts and copies the 1.x configuration', async () => {
  const previous = path.join(env.XDG_CONFIG_HOME, 'clipboard-filter');
  fs.mkdirSync(previous, { recursive: true });
  const filters = JSON.parse(fs.readFileSync(path.join(__dirname, '..', 'default-filters.json'), 'utf-8')).filters
    .map((f, i) => ({ ...f, id: `id${i}` }));
  filters.push({ id: 'mine', description: 'Projet secret', pattern: 'PROJET-[0-9]+', replacement: '[projet]', useRegex: true, enabled: true, category: 'Custom' });
  fs.writeFileSync(path.join(previous, 'config.json'), JSON.stringify({
    schemaVersion: 2, filters, customFolders: [], settings: { language: 'fr', startMinimized: false, checkUpdates: false, notifications: false }
  }));
  start('openbox', [], { stdio: 'ignore' });
  if (!hasDriver) {
    start(binary, []);
    await until('window', () => run('xdotool', ['search', '--name', '^ClipboardFilter$']));
    await sleep(3000);
    if (shots) try { run('import', ['-window', 'root', path.join(shots, 'window.png')]); } catch { /* no ImageMagick */ }
    assert.equal(JSON.parse(fs.readFileSync(config, 'utf-8')).filters.length, 113);
    return;
  }
  start('WebKitWebDriver', [`--port=${PORT}`]);
  await until('WebKitWebDriver', () => driver('GET', '/status').then(() => true));
  const capabilities = { alwaysMatch: { 'webkitgtk:browserOptions': { binary, args: [] } } };
  session = `/session/${(await driver('POST', '/session', { capabilities })).sessionId}`;
  await until('filters', () => page('return document.querySelectorAll(".filter-card").length === 113'));
  assert.equal(await page('return document.documentElement.lang || "fr"'), 'fr');
  assert.match(await page('return document.querySelector(\'[data-tab="settings"]\').textContent'), /Param/);
  await screenshot('1-filters');
});

pageStep('the page has no access to the system', async () => {
  assert.equal(await page('return typeof require + typeof process + typeof window.__TAURI__'), 'undefinedundefinedundefined');
  const refused = (command) => driver('POST', '/execute/async', {
    script: 'const [c, done] = arguments; window.__TAURI_INTERNALS__.invoke(c, {}).then(() => done("allowed"), e => done(String(e)))', args: [command]
  });
  for (const command of ['plugin:opener|open_url', 'plugin:dialog|open', 'plugin:event|emit', 'plugin:autostart|enable']) {
    assert.match(await refused(command), /not allowed/, command);
  }
});

pageStep('filters the text of the Test tab', async () => {
  await page('document.querySelector(\'[data-tab="test"]\').click()');
  await page(`const i = document.getElementById('test-input'); i.value = arguments[0]; i.dispatchEvent(new Event('input'))`, `${SAMPLE}\nPROJET-42 😀`);
  const output = await until('result', () => page('const o = document.getElementById("test-output"); return (o.value ?? o.textContent).includes("[projet]") && (o.value ?? o.textContent)'));
  for (const secret of [FAKE.openai, FAKE.github, FAKE.dbPassword]) assert.ok(!output.includes(secret));
  assert.match(output, /\[projet\] 😀/);
  await screenshot('2-test');
});

pageStep('changes a setting and stores it', async () => {
  await page('document.querySelector(\'[data-tab="settings"]\').click()');
  await page(`const s = document.getElementById('theme-select'); s.value = 'dark'; s.dispatchEvent(new Event('change', { bubbles: true }))`);
  await until('dark theme', () => page('return document.body.classList.contains("dark-theme")'));
  const stored = JSON.parse(fs.readFileSync(config, 'utf-8'));
  assert.equal(stored.settings.theme, 'dark');
  assert.equal(stored.filters.length, 113);
  assert.equal(fs.statSync(config).mode & 0o777, 0o600);
  await until('diagnostics', () => page('return document.getElementById("diag-table").textContent.includes("X11")'));
  assert.match(await page('return document.getElementById("shortcut-badge").className'), /ok/, 'the shortcut is registered');
  console.log('   ', (await page('return [...document.querySelectorAll("#diag-table tr")].map(r => [...r.children].map(c => c.textContent).join(": ")).join(" | ")')));
  await screenshot('3-settings');
});

step('the shortcut pastes filtered text in another window', async () => {
  const pasted = path.join(home, 'pasted.txt');
  start(process.env.E2E_PYTHON || 'python3', [path.join(__dirname, 'e2e-paste-target.py'), pasted]);
  const id = (await until('target window', () => run('xdotool', ['search', '--name', '^paste-target$']))).trim();
  run('xdotool', ['windowactivate', '--sync', id]);
  await sleep(700); // The text field receives the focus after the window
  copy(`clé ${FAKE.github} et PROJET-7`);
  // Held for a moment, as fingers do
  run('xdotool', ['keydown', 'ctrl', 'keydown', 'shift', 'keydown', 'v', 'sleep', '0.25', 'keyup', 'v', 'sleep', '0.1', 'keyup', 'shift', 'keyup', 'ctrl']);
  const text = await until('pasted text', () => fs.readFileSync(pasted, 'utf-8')).catch((error) => {
    throw new Error(`${error.message}\n     clipboard: ${readClipboard()}, active window: ${run('xdotool', ['getactivewindow', 'getwindowname'])}`);
  });
  assert.equal(text, 'clé gh*_REDACTED et [projet]');
  assert.equal(readClipboard(), text);
});

step('a second launch gives commands to the running app', async () => {
  await sleep(600); // Triggers right after a paste are ignored (key repeat)
  copy('PROJET-1');
  start(binary, ['--filter-clipboard']);
  await until('filtered', () => readClipboard() === '[projet]');
});

step('automatic mode filters what is copied', async () => {
  await sleep(500);
  start(binary, ['--toggle-auto']);
  await until('auto mode', () => JSON.parse(fs.readFileSync(config, 'utf-8')).settings.autoFilter);
  copy('auto PROJET-2 é');
  await until('filtered', () => readClipboard() === 'auto [projet] é');
  start(binary, ['--toggle-auto']);
  await until('auto mode off', () => !JSON.parse(fs.readFileSync(config, 'utf-8')).settings.autoFilter);
  await sleep(700);
  copy('manual PROJET-3');
  await sleep(1200);
  assert.equal(readClipboard(), 'manual PROJET-3');
});

/** Processes started by this test, with their command line. */
function processes() {
  return fs.readdirSync('/proc').filter(p => /^\d+$/.test(p)).flatMap((pid) => {
    try {
      if (!fs.readFileSync(`/proc/${pid}/environ`, 'utf-8').includes(home)) return [];
      return [[Number(pid), fs.readFileSync(`/proc/${pid}/cmdline`, 'utf-8')]];
    } catch { return []; /* ended, or not ours */ }
  });
}

/** Memory of the app, shared memory counted once (MB). */
function memory() {
  const sizes = processes()
    .filter(([, command]) => command.startsWith(binary) || /WebKit(Web|Network)Process/.test(command))
    .map(([pid]) => Number(/^Pss:\s+(\d+)/m.exec(fs.readFileSync(`/proc/${pid}/smaps_rollup`, 'utf-8'))[1]));
  return Math.round(sizes.reduce((a, b) => a + b, 0) / 1024);
}

step('keeps working once its window is closed', async () => {
  const open = memory();
  const id = run('xdotool', ['search', '--name', '^ClipboardFilter$']).trim().split('\n').pop();
  run('xdotool', ['windowclose', id]);
  await sleep(2500);
  console.log(`    memory: ${open} MB with the window, ${memory()} MB without`);
  copy('PROJET-4');
  start(binary, ['--filter-clipboard']);
  await until('filtered', () => readClipboard() === '[projet]');
});

(async () => {
  let failed = false;
  for (const [name, action] of steps) {
    try {
      await action();
      console.log(`ok   ${name}`);
    } catch (error) {
      failed = true;
      console.log(`FAIL ${name}\n     ${error.message}`);
      if (shots) try { run('import', ['-window', 'root', path.join(shots, 'failure.png')]); } catch { /* no ImageMagick */ }
      break;
    }
  }
  for (const [pid] of processes()) try { process.kill(pid); } catch { /* already ended */ }
  await sleep(500);
  fs.rmSync(home, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
})();
