// Checks that the Rust engine (crates/filter-core) gives exactly the same
// result as the 1.x TypeScript engine: same text, same count, same details.
// Usage: npm run parity [-- <seed>]
//
// Texts are generated from the patterns themselves, then altered, so that no
// sample credential is stored here. A failure prints the seed to replay it.
const { spawn, fork } = require('child_process');
const fs = require('fs');
const path = require('path');
const readline = require('readline');

require('../test/setup');
const { compileRules, applyRules } = require('../dist/filterEngine');
const { inMatchOrder } = require('../dist/filterManager');
const { SAMPLE, bigText } = require('../test/fixtures');

const root = path.join(__dirname, '..');
const WORKER = path.join(root, 'target', 'release', process.platform === 'win32' ? 'filter-worker.exe' : 'filter-worker');
const load = (file) => JSON.parse(fs.readFileSync(path.join(root, file), 'utf-8')).filters;

// ---------- Random texts ----------

let state = 1;
/** mulberry32 */
function random() {
  state = (state + 0x6d2b79f5) | 0;
  let t = Math.imul(state ^ (state >>> 15), 1 | state);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
}
const int = (n) => Math.floor(random() * n);
const pick = (list) => list[int(list.length)];

const PRINTABLE = Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i));
const ANY = [...PRINTABLE, '\n', '\t', 'é', '€', 'ß', 'İ', 'ı', 'ſ', '\u212a', '😀', '\u00a0', '\u2028', 'å', '\u212b'];

/** A random string built from a pattern. Lookaheads are ignored: the caller checks the match. */
function generate(pattern) {
  let i = 0;
  const classMembers = (source) => {
    const regex = new RegExp(source);
    const members = PRINTABLE.filter(c => regex.test(c));
    return members.length ? members : ['\n'];
  };
  const alternation = () => {
    const options = [[]];
    while (i < pattern.length && pattern[i] !== ')') {
      if (pattern[i] === '|') { i++; options.push([]); continue; }
      options[options.length - 1].push(quantified());
    }
    return () => pick(options).map(make => make()).join('');
  };
  const quantified = () => {
    const make = atom();
    const m = /^(?:([*+?])|\{(\d+)(,(\d*))?\})\??/.exec(pattern.slice(i));
    if (!m) return make;
    i += m[0].length;
    let min = m[1] ? (m[1] === '+' ? 1 : 0) : Number(m[2]);
    let max = m[1] === '?' ? 1 : m[1] ? min + 12 : m[3] === undefined ? min : m[4] ? Number(m[4]) : min + 12;
    return () => {
      const n = random() < 0.3 ? pick([min, max]) : min + int(max - min + 1);
      return Array.from({ length: n }, make).join('');
    };
  };
  const atom = () => {
    const c = pattern[i++];
    if (c === '(') {
      const m = /^\?(?:[:=!]|<[=!]|<\w+>)/.exec(pattern.slice(i));
      if (m) i += m[0].length;
      const make = alternation();
      i++;
      return m && ['?=', '?!', '?<!'].includes(m[0]) ? () => '' : make;
    }
    if (c === '[') {
      const start = i - 1;
      while (pattern[i] !== ']') i += pattern[i] === '\\' ? 2 : 1;
      i++;
      const members = classMembers(pattern.slice(start, i));
      return () => pick(members);
    }
    if (c === '\\') {
      const e = pattern[i++];
      if (e === 'b' || e === 'B') return () => '';
      if ('dDwWsS'.includes(e)) { const members = classMembers('\\' + e); return () => pick(members); }
      return () => ({ n: '\n', r: '\r', t: '\t' }[e] ?? e);
    }
    if (c === '^' || c === '$') return () => '';
    if (c === '.') return () => pick(PRINTABLE);
    return () => (random() < 0.05 ? (random() < 0.5 ? c.toUpperCase() : c.toLowerCase()) : c);
  };
  return alternation()();
}

function alter(text) {
  const chars = Array.from(text);
  for (let n = 1 + int(3); n > 0; n--) {
    const at = int(chars.length + 1);
    switch (int(4)) {
      case 0: chars.splice(at, 1); break;
      case 1: chars.splice(at, 0, pick(ANY)); break;
      case 2: chars.splice(at, 1, pick(ANY)); break;
      default: chars.splice(at, 0, ...chars.slice(at, at + 1 + int(6)));
    }
  }
  return chars.join('');
}

const surround = (text) => pick(['', ' ', '\n', '"', 'é', 'x', '1', '😀', '/', ': ']) + text + pick(['', ' ', '\n', '"', 'é', 'x', '1', '😀', '/', ';']);

// ---------- Comparison ----------

class RustEngine {
  constructor() {
    this.child = spawn(WORKER, [], { stdio: ['pipe', 'pipe', 'inherit'] });
    this.waiting = [];
    readline.createInterface({ input: this.child.stdout, crlfDelay: Infinity }).on('line', l => this.waiting.shift()(JSON.parse(l)));
    this.child.on('exit', () => this.waiting.splice(0).forEach(done => done({ type: 'exit' })));
  }

  send(message) {
    return new Promise(done => { this.waiting.push(done); this.child.stdin.write(JSON.stringify(message) + '\n'); });
  }
}

const stats = { texts: 0, masked: 0, differences: 0 };

/** Shows the Rust result and where it differs; the seed replays the texts. */
function report(what, expected, actual) {
  if (++stats.differences > 10) return;
  const [a, b] = [JSON.stringify(expected), JSON.stringify(actual)];
  let at = 0;
  while (at < b.length && a[at] === b[at]) at++;
  console.error(`DIFFERENCE ${what}, character ${at} of the Rust result:\n  ${b.slice(Math.max(0, at - 60), at + 200)}`);
}

async function compare(rust, rules, texts, label) {
  const set = compileRules(rules);
  const { errors } = await rust.send({ type: 'rules', rules });
  const expectedErrors = set.errors.map(e => [e.id, e.error]);
  if (JSON.stringify(errors) !== JSON.stringify(expectedErrors)) report(`${label} (errors)`, expectedErrors, errors);
  // By batches: neither side waits for a full pipe
  for (let i = 0; i < texts.length; i += 100) {
    const batch = texts.slice(i, i + 100);
    const answers = await Promise.all(batch.map(text => rust.send({ type: 'filter', text, timeoutMs: 20000 })));
    batch.forEach((text, n) => {
      const r = applyRules(set, text, true);
      const expected = [r.filtered.toWellFormed(), r.count, r.details];
      const a = answers[n];
      const actual = a.type === 'filtered' ? [a.filtered, a.count, a.details] : a;
      stats.texts++;
      stats.masked += r.count;
      if (JSON.stringify(actual) !== JSON.stringify(expected)) report(`${label}, text ${i + n}`, expected, actual);
    });
  }
}

const withIds = (filters, all) => filters.map((f, i) => ({ ...f, id: f.descriptionKey || `f${i}`, enabled: all || f.enabled }));

/** Texts matched by one filter (and near misses). */
function textsFor(filter, matching) {
  const regex = new RegExp(filter.pattern, filter.caseSensitive ? '' : 'i');
  const texts = [];
  for (let tries = 0; texts.length < matching && tries < matching * 200; tries++) {
    const text = generate(filter.pattern);
    if (regex.test(text)) texts.push(text);
  }
  if (texts.length < matching) throw new Error(`${filter.descriptionKey}: only ${texts.length} matching texts generated`);
  return texts;
}

const SUITES = {
  // Each filter alone, on texts it matches and on altered ones
  async filters(rust, part) {
    const filters = [...withIds(load('default-filters.json'), true), ...withIds(load('test/legacy-default-filters.json'), true)
      // Never-matching or catastrophic patterns of 1.0.0, fixed since
      .filter(f => !['filters.finance.swift', 'filters.personal.passport', 'filters.personal.drivingLicense', 'filters.hr.salary', 'filters.developer.azureSas'].includes(f.id))];
    for (const [i, filter] of filters.entries()) {
      if (i % 2 !== part) continue;
      const matching = textsFor(filter, 150);
      const texts = [...matching, ...matching.map(surround), ...matching.map(alter), ...matching.map(t => surround(alter(t)))];
      await compare(rust, [filter], texts, filter.id);
    }
  },

  // All the filters together, in the order of the app
  async together(rust, part) {
    const defaults = load('default-filters.json');
    const samples = defaults.map(f => textsFor(f, 40));
    const normal = fs.readFileSync(path.join(root, 'test', 'normal-text.txt'), 'utf-8');
    const texts = [SAMPLE, bigText(200000), normal, normal.replace(/\n/g, '\r\n'), ''];
    for (let n = 0; n < 1500; n++) {
      const lines = Array.from({ length: 1 + int(8) }, () => (random() < 0.2 ? pick(normal.split('\n')) : surround(random() < 0.7 ? pick(pick(samples)) : alter(pick(pick(samples))))));
      texts.push(lines.join(pick(['\n', ' ', '\r\n', ', '])));
    }
    await compare(rust, inMatchOrder(withIds(defaults, part === 1)), texts, part ? 'all filters' : 'default filters');
  },

  // Random user filters: syntax, case, replacement templates, literals
  async custom(rust, part) {
    const atoms = ['a', 'B', 'k', 's', '-', '.', '\\.', '\\d', '\\w', '\\W', '\\s', '\\S', '\\b', '\\B', '^', '$', '[a-c]', '[^a-c]', '[\\w-]', '[é-ü]',
      '(?:ab|c)', '(x)', '(b|)', '(?<n>a)', '\\1', '\\k<n>', '\\x41', '\\u0062', '\\u{62}', 'é', 'É', 'ß', 'ſ', 'ı', '\u212a', 'i', '[a-zà-ÿ]', '[\\u017F-\\u0200]', '[\\x80-\\uFFFF]', '[^\\x00-\\x7F]', '[\\W_]', '[^\\W]', '[^\\w]', '[^\\S]', '[\\w-a]', '[a-]', '[-ſ]', '[é😀]', '[^😀]', '[!-😀]', '\\ud83d', '(?<=\\b[a-c][^\\n]{0,4})', '😀', '_', ':', '@', '/', '(?=a)', '(?!a)', '(?<=a)',
      '(?<!a)', '(?<=a.{0,3})', '(?<!b+)', '|', '\\-', '\\_', '\\é', '{', '}', ']', '\\cA', '\\0', '\\12', '[\\b]', '[]', '[^]', '\\p{L}', '(', ')'];
    const quantifiers = ['', '', '', '', '?', '*', '+', '{2}', '{0,2}', '{1,}', '+?', '*?', '??'];
    const templates = ['X', '***', '', '€', '[$&]', '$1', '$2$1', '$10', '$01', '$0', '$$', '$', '$<n>', '$<zz>', '$<', "$`|$'", 'a$', '$é', '***$1-😀'];
    const alphabet = ['a', 'A', 'b', 'B', 'c', 'x', 'k', 'K', 's', 'S', 'ſ', '\u212a', 'ı', 'i', '-', '.', '_', ':', '@', '/', '1', ' ', '\n', 'é', 'É', 'ß', 'ẞ', 'ü', '😀', '{', '}', ']', '$'];
    for (let n = 0; n < 6000; n++) {
      if (n % 2 !== part) state += 1;
      const pattern = Array.from({ length: 1 + int(5) }, () => pick(atoms) + pick(quantifiers)).join('');
      const rules = [{ id: 'r', pattern, replacement: pick(templates), useRegex: random() < 0.95, enabled: true, caseSensitive: random() < 0.3 }];
      const ascii = random() < 0.5;
      const texts = Array.from({ length: 12 }, () => Array.from({ length: int(14) }, () => pick(ascii ? alphabet.filter(c => c < '\x7f') : alphabet)).join(''));
      await compare(rust, rules, texts, JSON.stringify(rules[0]));
    }
  }
};

if (process.argv[2] === '--suite') {
  const [, , , name, part, seed] = process.argv;
  state = Number(seed) + Number(part) * 7919;
  const rust = new RustEngine();
  SUITES[name](rust, Number(part)).then(() => {
    console.log(`${`${name} ${Number(part) + 1}/2`.padEnd(14)} ${String(stats.texts).padStart(7)} texts, ${String(stats.masked).padStart(8)} replacements, ${stats.differences} difference(s)`);
    process.exit(stats.differences ? 1 : 0);
  }).catch(e => { console.error(e); process.exit(1); });
} else {
  const seed = process.argv[2] ?? String(Date.now() % 1e9);
  console.log(`Seed: ${seed}`);
  const runs = Object.keys(SUITES).flatMap(name => ['0', '1'].map(part => new Promise(done => fork(__filename, ['--suite', name, part, seed]).on('exit', done))));
  Promise.all(runs).then(codes => {
    const ok = codes.every(c => c === 0);
    console.log(ok ? 'Both engines give the same results.' : 'The engines differ.');
    process.exit(ok ? 0 : 1);
  });
}
