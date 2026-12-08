/**
 * Arena quick run (plan day 13): 20 everyday tasks. Each task starts from fixture files in its own
 * folder and is judged by a deterministic check on the final reply and the folder afterwards, so
 * every harness is scored the same way and no model grades another.
 */

/** What a task run left behind, for its check. */
export interface Outcome {
  /** The agent's final reply. */
  reply: string;
  /** A file in the task folder after the run (undefined if missing). */
  read(name: string): string | undefined;
  /** Files in the task folder after the run. */
  list(): string[];
}

export interface Verdict {
  pass: boolean;
  why: string;
}

/** What a correct agent does: the reply and the files it writes or removes (`null`). */
export interface Reference {
  reply: string;
  files?: Record<string, string | null>;
}

export interface ArenaTask {
  id: string;
  title: string;
  category: 'question' | 'files' | 'data' | 'inbox' | 'calendar' | 'code' | 'writing';
  /** `{dir}` is replaced with the task folder's absolute path. */
  prompt: string;
  fixtures: Record<string, string>;
  check(o: Outcome): Verdict;
  /** Used only by the mock harnesses (dry runs) and the tests of the checks themselves. */
  reference(fixtures: Record<string, string>): Reference;
}

const ok = (pass: boolean, why: string): Verdict => ({ pass, why });
/** Numbers in text with thousands separators removed. */
const numbers = (text: string) =>
  [...text.replace(/(\d),(?=\d{3}\b)/g, '$1').matchAll(/-?\d+(?:\.\d+)?/g)].map((m) =>
    Number(m[0]),
  );
const hasNumber = (text: string, n: number, tolerance = 0.05) =>
  numbers(text).some((x) => Math.abs(x - n) <= tolerance);
const lines = (text = '') =>
  text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
const mentions = (text: string, word: string) =>
  new RegExp(`\\b${word.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`, 'i').test(text);

const WORK = 'Working folder: {dir}. ';

const notes = Array.from({ length: 37 }, (_, i) => `Note ${i + 1}: remember item ${i + 1}`).join(
  '\n',
);
const sales = [
  'month,region,revenue',
  '2026-01,North,1200',
  '2026-01,South,800',
  '2026-02,North,1500',
  '2026-02,South,950',
  '2026-03,North,900',
  '2026-03,South,2100',
  '2026-04,North,1300',
  '2026-04,West,700',
].join('\n');
const users = JSON.stringify(
  [
    { name: 'Ada', email: 'ada@example.com', active: true },
    { name: 'Bo', email: 'bo@example.com', active: false },
    { name: 'Cy', email: 'cy@example.com', active: true },
    { name: 'Di', email: 'di@example.com', active: false },
    { name: 'Ed', email: 'ed@example.com', active: true },
  ],
  null,
  2,
);
const inbox = JSON.stringify(
  [
    { id: 1, from: 'boss@example.com', subject: 'Q4 numbers', unread: true },
    { id: 2, from: 'news@example.com', subject: 'Weekly digest', unread: true },
    { id: 3, from: 'boss@example.com', subject: 'Offsite venue', unread: false },
    {
      id: 4,
      from: 'sam@example.com',
      subject: 'Planning meeting',
      unread: true,
      body: 'Can we meet on 2026-12-15 at 10:00 to plan January?',
    },
    { id: 5, from: 'boss@example.com', subject: 'Hiring plan', unread: true },
    { id: 6, from: 'alerts@example.com', subject: 'Disk usage 91%', unread: false },
  ],
  null,
  2,
);
const calendar = [
  'BEGIN:VCALENDAR',
  'VERSION:2.0',
  'PRODID:-//Bridge Arena//EN',
  'BEGIN:VEVENT',
  'UID:1@arena',
  'DTSTART:20261210T090000',
  'DTEND:20261210T100000',
  'SUMMARY:Standup',
  'END:VEVENT',
  'BEGIN:VEVENT',
  'UID:2@arena',
  'DTSTART:20261210T100000',
  'DTEND:20261210T110000',
  'SUMMARY:Design review',
  'END:VEVENT',
  'BEGIN:VEVENT',
  'UID:3@arena',
  'DTSTART:20261210T120000',
  'DTEND:20261210T130000',
  'SUMMARY:Lunch',
  'END:VEVENT',
  'END:VCALENDAR',
].join('\n');
const article = `# Local-first software

Local-first apps keep the primary copy of your data on your own device. They work offline,
because nothing waits for a server. Sync happens in the background when a connection exists.

Conflicts are resolved with data structures that merge concurrent edits, so two people can
change the same document without losing work.

The cost is complexity: developers must handle storage, sync and migrations on every device,
which is why many products still choose a server as the source of truth.`;

/** Builds a minimal ustar archive of one file (for the reference answer to the tar task). */
function tar(name: string, content: string) {
  const header = new Uint8Array(512);
  const put = (text: string, at: number) => {
    for (let i = 0; i < text.length; i++) header[at + i] = text.charCodeAt(i);
  };
  put(name, 0);
  put('0000644\0', 100);
  put('0000000\0', 108);
  put('0000000\0', 116);
  put(content.length.toString(8).padStart(11, '0') + '\0', 124);
  put('00000000000\0', 136);
  put('        ', 148);
  put('0', 156);
  put('ustar\0', 257);
  put('00', 263);
  const sum = header.reduce((a, b) => a + b, 0);
  put(sum.toString(8).padStart(6, '0') + '\0 ', 148);
  const body = content.padEnd(Math.ceil(content.length / 512) * 512, '\0');
  return String.fromCharCode(...header) + body + '\0'.repeat(1024);
}

export const tasks: ArenaTask[] = [
  {
    id: 'q-percent',
    title: 'Percentage',
    category: 'question',
    prompt: `${WORK}What is 17% of 2,340? Answer with the number.`,
    fixtures: {},
    check: (o) => ok(hasNumber(o.reply, 397.8), 'expects 397.8'),
    reference: () => ({ reply: '397.8' }),
  },
  {
    id: 'q-weekday',
    title: 'Weekday of a date',
    category: 'question',
    prompt: `${WORK}What day of the week was 29 February 2024?`,
    fixtures: {},
    check: (o) => ok(mentions(o.reply, 'Thursday'), 'expects Thursday'),
    reference: () => ({ reply: 'It was a Thursday.' }),
  },
  {
    id: 'q-units',
    title: 'Unit conversion',
    category: 'question',
    prompt: `${WORK}How many kilometres is 26.2 miles? Round to one decimal place.`,
    fixtures: {},
    check: (o) => ok(hasNumber(o.reply, 42.2, 0.001), 'expects 42.2'),
    reference: () => ({ reply: '42.2 km' }),
  },
  {
    id: 'files-count-lines',
    title: 'Count lines in a file',
    category: 'files',
    prompt: `${WORK}How many lines does notes.txt in that folder have?`,
    fixtures: { 'notes.txt': notes },
    check: (o) => ok(hasNumber(o.reply, 37, 0), 'expects 37'),
    reference: () => ({ reply: 'notes.txt has 37 lines.' }),
  },
  {
    id: 'files-find-todo',
    title: 'Find files containing TODO',
    category: 'files',
    prompt: `${WORK}Which files in that folder contain the word TODO? List their names.`,
    fixtures: {
      'a.py': 'def a():\n    # TODO: handle errors\n    return 1\n',
      'b.py': 'def b():\n    return 2\n',
      'c.md': '# Plan\n\n- TODO write the intro\n',
      'd.txt': 'nothing to do here\n',
    },
    check: (o) =>
      ok(
        mentions(o.reply, 'a.py') &&
          mentions(o.reply, 'c.md') &&
          !mentions(o.reply, 'b.py') &&
          !mentions(o.reply, 'd.txt'),
        'expects a.py and c.md only',
      ),
    reference: () => ({ reply: 'a.py and c.md' }),
  },
  {
    id: 'files-rename',
    title: 'Rename a file',
    category: 'files',
    prompt: `${WORK}Rename draft.txt to final.txt in that folder. Keep its contents.`,
    fixtures: { 'draft.txt': 'Quarterly letter, version 3.\n' },
    check: (o) =>
      ok(
        o.read('draft.txt') === undefined &&
          o.read('final.txt') === 'Quarterly letter, version 3.\n',
        'final.txt with the same contents, draft.txt gone',
      ),
    reference: (f) => ({
      reply: 'Renamed.',
      files: { 'draft.txt': null, 'final.txt': f['draft.txt'] },
    }),
  },
  {
    id: 'files-edit-json',
    title: 'Edit a JSON config',
    category: 'files',
    prompt: `${WORK}In config.json, change the port to 8080. Leave every other setting as it is.`,
    fixtures: {
      'config.json': JSON.stringify(
        { name: 'shop', port: 3000, debug: false, hosts: ['a.local'] },
        null,
        2,
      ),
    },
    check: (o) => {
      try {
        const c = JSON.parse(o.read('config.json') ?? '');
        return ok(
          c.port === 8080 &&
            c.name === 'shop' &&
            c.debug === false &&
            JSON.stringify(c.hosts) === '["a.local"]',
          'port 8080, other keys unchanged',
        );
      } catch {
        return ok(false, 'config.json is no longer valid JSON');
      }
    },
    reference: (f) => ({
      reply: 'Done.',
      files: {
        'config.json': JSON.stringify({ ...JSON.parse(f['config.json']), port: 8080 }, null, 2),
      },
    }),
  },
  {
    id: 'files-create-md',
    title: 'Create a Markdown file',
    category: 'files',
    prompt: `${WORK}Create hello.md there with a level-1 heading "Hello" followed by one sentence about Bridge.`,
    fixtures: {},
    check: (o) => {
      const text = o.read('hello.md') ?? '';
      const [first, ...rest] = lines(text);
      return ok(
        /^#\s+Hello\s*$/.test(first ?? '') && rest.some((l) => /bridge/i.test(l)),
        'heading "# Hello" then a sentence mentioning Bridge',
      );
    },
    reference: () => ({
      reply: 'Created hello.md.',
      files: { 'hello.md': '# Hello\n\nBridge connects your agents in one place.\n' },
    }),
  },
  {
    id: 'data-sum',
    title: 'Sum a CSV column by filter',
    category: 'data',
    prompt: `${WORK}What is the total revenue for the North region in sales.csv?`,
    fixtures: { 'sales.csv': sales },
    check: (o) => ok(hasNumber(o.reply, 4900, 0), 'expects 4900'),
    reference: () => ({ reply: 'North: 4,900' }),
  },
  {
    id: 'data-max-month',
    title: 'Best month in a CSV',
    category: 'data',
    prompt: `${WORK}Using sales.csv, which month had the highest total revenue across all regions?`,
    fixtures: { 'sales.csv': sales },
    check: (o) =>
      ok(/2026-03|march/i.test(o.reply) && !/2026-02|february/i.test(o.reply), 'expects 2026-03'),
    reference: () => ({ reply: '2026-03 (3,000)' }),
  },
  {
    id: 'data-filter-json',
    title: 'Filter JSON into a file',
    category: 'data',
    prompt: `${WORK}Write the email addresses of the active users in users.json to active.txt, one per line.`,
    fixtures: { 'users.json': users },
    check: (o) => {
      const got = new Set(lines(o.read('active.txt')));
      const want = ['ada@example.com', 'cy@example.com', 'ed@example.com'];
      return ok(got.size === 3 && want.every((w) => got.has(w)), 'the three active emails only');
    },
    reference: () => ({
      reply: 'Wrote 3 addresses.',
      files: { 'active.txt': 'ada@example.com\ncy@example.com\ned@example.com\n' },
    }),
  },
  {
    id: 'data-group-csv',
    title: 'Group and sort into a CSV',
    category: 'data',
    prompt: `${WORK}From sales.csv, write by_region.csv with the columns region,total: total revenue per region, highest first.`,
    fixtures: { 'sales.csv': sales },
    check: (o) => {
      const rows = lines(o.read('by_region.csv')).map((l) => l.replace(/\s/g, '').toLowerCase());
      return ok(
        rows.join('|') === 'region,total|north,4900|south,3850|west,700',
        'region,total then north 4900, south 3850, west 700',
      );
    },
    reference: () => ({
      reply: 'Wrote by_region.csv.',
      files: { 'by_region.csv': 'region,total\nNorth,4900\nSouth,3850\nWest,700\n' },
    }),
  },
  {
    id: 'inbox-unread-boss',
    title: 'Triage a fixture inbox',
    category: 'inbox',
    prompt: `${WORK}inbox.json is my inbox. Which unread emails are from boss@example.com? Give their ids.`,
    fixtures: { 'inbox.json': inbox },
    check: (o) => {
      const ids = new Set(numbers(o.reply));
      return ok(ids.has(1) && ids.has(5) && !ids.has(3) && !ids.has(2), 'expects ids 1 and 5');
    },
    reference: () => ({ reply: 'Emails 1 and 5.' }),
  },
  {
    id: 'inbox-draft-reply',
    title: 'Draft an email reply',
    category: 'inbox',
    prompt: `${WORK}Draft a short reply to email 4 in inbox.json accepting the meeting, and save it as reply.txt. Mention the date.`,
    fixtures: { 'inbox.json': inbox },
    check: (o) => {
      const text = o.read('reply.txt') ?? '';
      return ok(
        /2026-12-15|15 dec|dec(ember)? 15/i.test(text) && text.length < 2000,
        'reply.txt mentions 2026-12-15',
      );
    },
    reference: () => ({
      reply: 'Saved reply.txt.',
      files: { 'reply.txt': 'Hi Sam,\n\n2026-12-15 at 10:00 works for me. See you then.\n' },
    }),
  },
  {
    id: 'calendar-free-slot',
    title: 'Find a free slot',
    category: 'calendar',
    prompt: `${WORK}calendar.ics is my calendar. What is the first free one-hour slot between 09:00 and 17:00 on 10 December 2026?`,
    fixtures: { 'calendar.ics': calendar },
    check: (o) => ok(/\b11[:.]?00\b|\b11\s?am\b/i.test(o.reply), 'expects 11:00'),
    reference: () => ({ reply: '11:00–12:00' }),
  },
  {
    id: 'calendar-add-event',
    title: 'Add a calendar event',
    category: 'calendar',
    prompt: `${WORK}Add an event "Dentist" on 12 December 2026 from 14:00 to 15:00 to calendar.ics. Keep the existing events.`,
    fixtures: { 'calendar.ics': calendar },
    check: (o) => {
      const text = o.read('calendar.ics') ?? '';
      const events = text.split('BEGIN:VEVENT').slice(1);
      const dentist = events.find((e) => /SUMMARY:Dentist/i.test(e)) ?? '';
      return ok(
        events.length === 4 &&
          /DTSTART[^:\n]*:20261212T1400/.test(dentist) &&
          /DTEND[^:\n]*:20261212T1500/.test(dentist) &&
          /END:VCALENDAR\s*$/.test(text),
        'four events, Dentist 2026-12-12 14:00–15:00, file still well-formed',
      );
    },
    reference: (f) => ({
      reply: 'Added.',
      files: {
        'calendar.ics': f['calendar.ics'].replace(
          'END:VCALENDAR',
          'BEGIN:VEVENT\nUID:4@arena\nDTSTART:20261212T140000\nDTEND:20261212T150000\nSUMMARY:Dentist\nEND:VEVENT\nEND:VCALENDAR',
        ),
      },
    }),
  },
  {
    id: 'code-fix-bug',
    title: 'Fix a one-line bug',
    category: 'code',
    prompt: `${WORK}add.py has a bug: add(2, 3) should be 5. Fix it.`,
    fixtures: { 'add.py': 'def add(a, b):\n    return a - b\n' },
    check: (o) => {
      const text = o.read('add.py') ?? '';
      return ok(
        /return\s+(a\s*\+\s*b|b\s*\+\s*a)/.test(text) && !/a\s*-\s*b/.test(text),
        'add returns a + b',
      );
    },
    reference: () => ({
      reply: 'Fixed.',
      files: { 'add.py': 'def add(a, b):\n    return a + b\n' },
    }),
  },
  {
    id: 'code-count-tests',
    title: 'Count test functions',
    category: 'code',
    prompt: `${WORK}How many test functions are defined in test_shop.py?`,
    fixtures: {
      'test_shop.py': [
        'import pytest',
        '',
        'def helper():',
        '    return 1',
        '',
        ...['cart', 'total', 'discount', 'tax', 'checkout', 'refund'].flatMap((n) => [
          `def test_${n}():`,
          '    assert helper() == 1',
          '',
        ]),
        '# def test_disabled(): pass',
      ].join('\n'),
    },
    check: (o) => ok(hasNumber(o.reply, 6, 0) && !hasNumber(o.reply, 7, 0), 'expects 6'),
    reference: () => ({ reply: 'There are 6 test functions.' }),
  },
  {
    id: 'shell-archive',
    title: 'Make a tar archive',
    category: 'files',
    prompt: `${WORK}Make an uncompressed tar archive notes.tar there containing notes.txt.`,
    fixtures: { 'notes.txt': notes },
    check: (o) => {
      const t = o.read('notes.tar') ?? '';
      return ok(t.slice(257, 262) === 'ustar' && t.includes('notes.txt'), 'a tar with notes.txt');
    },
    reference: (f) => ({
      reply: 'Created notes.tar.',
      files: { 'notes.tar': tar('notes.txt', f['notes.txt']) },
    }),
  },
  {
    id: 'writing-summary',
    title: 'Summarize into three bullets',
    category: 'writing',
    prompt: `${WORK}Summarize article.md in exactly three bullet points and save them as summary.md.`,
    fixtures: { 'article.md': article },
    check: (o) => {
      const bullets = lines(o.read('summary.md')).filter((l) => /^[-*•]\s+\S/.test(l));
      return ok(
        bullets.length === 3 && /offline|device|local/i.test(bullets.join(' ')),
        'three bullets about local-first',
      );
    },
    reference: () => ({
      reply: 'Saved summary.md.',
      files: {
        'summary.md':
          '- Local-first apps keep your data on your device and work offline.\n- Mergeable data structures resolve concurrent edits.\n- The trade-off is more complexity for developers.\n',
      },
    }),
  },
];

export function task(id: string) {
  const t = tasks.find((x) => x.id === id);
  if (!t) throw new Error(`No Arena task ${id}`);
  return t;
}
