// Smoke test of the 2.0 app on Windows and macOS: the app starts, and filters
// the real clipboard on command and in automatic mode.
// Usage: node scripts/e2e-desktop.js <binary>
const { execFileSync, spawn } = require('child_process');
const path = require('path');

const binary = path.resolve(process.argv[2]);
const windows = process.platform === 'win32';
const sleep = (ms) => new Promise(r => setTimeout(r, ms));
const powershell = (command) => execFileSync('powershell', ['-NoProfile', '-Command', command], { encoding: 'utf-8' });
const copy = (text) => (windows ? powershell(`Set-Clipboard -Value '${text}'`) : execFileSync('pbcopy', { input: text }));
const read = () => (windows ? powershell('Get-Clipboard') : execFileSync('pbpaste', { encoding: 'utf-8' })).trim();
const start = (...args) => spawn(binary, args, { stdio: 'inherit' });

async function expect(what, expected) {
  let text;
  for (let i = 0; i < 40; i++) {
    text = read();
    if (text === expected) { console.log(`ok   ${what}`); return; }
    await sleep(250);
  }
  throw new Error(`${what}: ${JSON.stringify(text)} instead of ${JSON.stringify(expected)}`);
}

(async () => {
  const app = start('--hidden');
  let ended = false;
  app.on('exit', (code) => { ended = true; console.log(`the app ended (${code})`); });
  let failed = false;
  try {
    await sleep(6000);
    if (ended) throw new Error('the app does not keep running');
    copy('mail one@example.com');
    start('--filter-clipboard');
    await expect('filters on command', 'mail ***@***.***');
    await sleep(1000);
    start('--toggle-auto');
    await sleep(2000);
    copy('auto two@example.com');
    await expect('filters automatically', 'auto ***@***.***');
    start('--show');
    await sleep(4000);
    if (ended) throw new Error('the app ended when its window opened');
    console.log('ok   opens its window');
  } catch (error) {
    failed = true;
    console.log(`FAIL ${error.message}`);
  }
  app.kill();
  process.exit(failed ? 1 : 0);
})();
