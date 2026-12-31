// End-to-end test of the 2.0 app on Wayland, in a headless sway session:
// clipboard through wl-clipboard, automatic mode, paste, and the shortcut
// registered in GNOME (the desktop is declared as GNOME; its shortcut runs a
// command, which this test runs itself).
// Usage: dbus-run-session -- node scripts/e2e-wayland.js <binary>
const assert = require('node:assert/strict');
const { execFileSync, spawn } = require('child_process');
const fs = require('fs');
const os = require('os');
const path = require('path');

const binary = path.resolve(process.argv[2]);
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'cf2-e2e-'));
const runtime = path.join(home, 'runtime');
fs.mkdirSync(runtime, { mode: 0o700 });
const env = {
  ...process.env, HOME: home, XDG_RUNTIME_DIR: runtime, XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'),
  WLR_BACKENDS: 'headless', WLR_RENDERER: 'pixman', WLR_LIBINPUT_NO_DEVICES: '1', GSETTINGS_BACKEND: 'keyfile', XDG_CURRENT_DESKTOP: 'GNOME', XDG_SESSION_TYPE: 'wayland'
};
delete env.DISPLAY;
delete env.WAYLAND_DISPLAY;
const config = path.join(env.XDG_CONFIG_HOME, 'com.clipboardfilter.v2', 'config.json');
const MEDIA_KEYS = 'org.gnome.settings-daemon.plugins.media-keys';
const BINDING = '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/clipboardfilter2/';

const sleep = (ms) => new Promise(r => setTimeout(r, ms));
async function until(what, check, timeout = 15000) {
  const end = Date.now() + timeout;
  let last;
  while (Date.now() < end) {
    try { const value = await check(); if (value) return value; last = value; } catch (e) { last = e.message; }
    await sleep(100);
  }
  throw new Error(`Timed out: ${what} (last: ${String(last).slice(0, 300)})`);
}
const start = (command, args) => spawn(command, args, { env, stdio: ['ignore', 'ignore', 'inherit'] });
const run = (command, args) => execFileSync(command, args, { env, encoding: 'utf-8', timeout: 5000, stdio: ['ignore', 'pipe', 'pipe'] });
const read = () => run('wl-paste', ['--no-newline']);
const copy = (text) => execFileSync('wl-copy', [], { env, input: text, stdio: ['pipe', 'ignore', 'ignore'] });
const auto = () => JSON.parse(fs.readFileSync(config, 'utf-8')).settings.autoFilter;

const steps = {
  async 'starts in a Wayland session'() {
    const swayConfig = path.join(home, 'sway');
    fs.writeFileSync(swayConfig, 'xwayland disable\noutput * resolution 1280x900\n');
    const log = fs.openSync(path.join(home, 'sway.log'), 'w');
    spawn('sway', ['-d', '-c', swayConfig], { env, stdio: ['ignore', log, log] });
    env.WAYLAND_DISPLAY = await until('sway', () => fs.readdirSync(runtime).find(f => /^wayland-\d+$/.test(f)));
    // A session has a keyboard: without one, windows miss the first simulated keys
    start('wtype', ['-s', '120000', '-k', 'Shift_L']);
    start(binary, ['--hidden']);
    await until('configuration', () => fs.existsSync(config));
  },
  async 'registers the shortcut in GNOME'() {
    await until('custom shortcut', () => run('gsettings', ['get', MEDIA_KEYS, 'custom-keybindings']).includes(BINDING));
    const get = (key) => run('gsettings', ['get', `${MEDIA_KEYS}.custom-keybinding:${BINDING}`, key]).trim();
    assert.equal(get('binding'), "'<Control><Shift>v'");
    assert.equal(get('command'), `'${binary} --paste'`);
  },
  async 'the command of the shortcut pastes filtered text'() {
    const pasted = path.join(home, 'pasted.txt');
    start(process.env.E2E_PYTHON || 'python3', [path.join(__dirname, 'e2e-paste-target.py'), pasted]);
    await sleep(2500);
    copy('écrire à jane.doe@example.com 😀');
    start(binary, ['--paste']);
    const text = await until('pasted text', () => fs.readFileSync(pasted, 'utf-8'));
    assert.equal(text, 'écrire à ***@***.*** 😀');
    assert.equal(read(), text);
  },
  async 'automatic mode filters what is copied'() {
    await sleep(700);
    start(binary, ['--toggle-auto']);
    await until('auto mode', auto);
    await sleep(500);
    copy('auto john@example.com');
    await until('filtered', () => read() === 'auto ***@***.***');
    start(binary, ['--toggle-auto']);
    await until('auto mode off', () => !auto());
    copy('manual john@example.com');
    await sleep(1000);
    assert.equal(read(), 'manual john@example.com');
  }
};

(async () => {
  let failed = false;
  for (const [name, action] of Object.entries(steps)) {
    try {
      await action();
      console.log(`ok   ${name}`);
    } catch (error) {
      failed = true;
      console.log(`FAIL ${name}\n     ${error.message}`);
      console.log(fs.readFileSync(path.join(home, 'sway.log'), 'utf-8').split('\n').slice(-25).join('\n'));
      break;
    }
  }
  for (const pid of fs.readdirSync('/proc').filter(p => /^\d+$/.test(p) && Number(p) !== process.pid)) {
    try { if (fs.readFileSync(`/proc/${pid}/environ`, 'utf-8').includes(home)) process.kill(Number(pid)); } catch { /* ended, or not ours */ }
  }
  await sleep(500);
  fs.rmSync(home, { recursive: true, force: true });
  process.exit(failed ? 1 : 0);
})();
