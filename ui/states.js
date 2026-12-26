// Works out what to say about each file from what the background program reports.
// No page and no Tauri in here, so it can be tested with Node.
// Rule numbers refer to docs/feats/upload-status/design-window-link.md.

const parents = path => {
  const out = [''];
  for (let i = path.indexOf('/'); i >= 0; i = path.indexOf('/', i + 1)) out.push(path.slice(0, i));
  return out;
};

export class Picture {
  constructor() { this.link = 'connecting'; this.finished = []; this.drives = new Map(); }

  #drive(id) {
    if (!this.drives.has(id)) this.drives.set(id, { files: {}, live: {}, folders: new Map(), reads: [0, 0], read: null });
    return this.drives.get(id);
  }

  /** Rule 1: once the link is gone, nothing it said is still believed. */
  lost(why) { this.link = why; this.finished = []; this.drives.clear(); }

  /** `checks` counts the scans reported so far. */
  apply(m, checks) {
    if (this.link !== 'on') this.link = 'on';
    if (m.type === 'files') {
      const d = this.#drive(m.drive);
      d.files = m.files; d.folders = new Map();
      for (const [path, f] of Object.entries(m.files)) {
        if (f.state === 'on_google') continue;
        for (const p of parents(path)) {
          const c = d.folders.get(p) || { waiting: 0, unknown: 0 };
          c[f.state === 'waiting' ? 'waiting' : 'unknown']++;
          d.folders.set(p, c);
        }
      }
    } else if (m.type === 'progress') this.#drive(m.drive).live = m.files;
    else if (m.type === 'finished') this.finished = m.files;
    else if (m.type === 'checked') {
      for (const id of m.read) { const d = this.#drive(id); d.read = true; d.reads = [d.reads[1], checks]; }
      for (const id of m.unread) this.#drive(id).read = false;
      for (const id of this.drives.keys()) if (!m.read.includes(id) && !m.unread.includes(id)) this.drives.delete(id);
    }
  }

  /** Why nothing can be said about a drive, or '' if something can. */
  #blank(d) {
    if (this.link !== 'on') return this.link === 'connecting' ? 'checking' : 'unknown';
    if (!d || d.read === null) return 'checking';
    return d.read ? '' : 'unknown';
  }

  // Two scans have to be reported after the listing: the first may have begun before it.
  #settled(d, listedAt) { return d.reads[0] > listedAt; }

  /** `listedAt` is the number of scans reported when the drive listed this file. */
  file(drive, path, listedAt) {
    const d = this.drives.get(drive), blank = this.#blank(d);
    if (blank) return { is: blank };
    const f = Object.hasOwn(d.files, path) && d.files[path];
    if (!f) return { is: this.#settled(d, listedAt) ? 'nothing' : 'checking' };
    if (f.state === 'on_google') return { is: 'on_google' };
    if (f.state !== 'waiting') return { is: 'unknown' };
    const p = Object.hasOwn(d.live, path) && d.live[path];
    if (p?.kind === 'uploading') return { is: 'uploading', percent: p.percent, left: p.seconds_left, speed: p.speed };
    if (p?.kind === 'retrying') return { is: 'retrying', tries: p.tries };
    return { is: 'waiting' };
  }

  /** A folder never says On Google, because not every file in it has a record. */
  folder(drive, path, listedAt) {
    const d = this.drives.get(drive), blank = this.#blank(d);
    if (blank) return { is: blank };
    const c = d.folders.get(path);
    if (c?.waiting) return { is: 'some', waiting: c.waiting };
    if (c?.unknown) return { is: 'unknown', unknown: c.unknown };
    return { is: this.#settled(d, listedAt) ? 'nothing' : 'checking' };
  }

  /** Everything that isn't finished, for Transfers. `unread` counts drives that can't be checked. */
  transfers() {
    const uploading = [], waiting = [], unknown = [];
    let unread = 0, total = 0, sent = 0;
    for (const [drive, d] of this.drives) {
      if (d.read === false) { unread++; continue; }
      for (const [path, f] of Object.entries(d.files)) {
        if (f.state === 'on_google') continue;
        const s = this.file(drive, path, 0), row = { drive, path, size: f.size, state: s };
        if (s.is === 'checking') continue;
        (s.is === 'uploading' ? uploading : s.is === 'unknown' ? unknown : waiting).push(row);
        if (s.is !== 'unknown') { total += f.size; sent += Math.min(f.size, d.live[path]?.sent || 0); }
      }
    }
    return { uploading, waiting, unknown, unread, total, sent, count: uploading.length + waiting.length };
  }
}

/** Folders first, then by the chosen column, then by name. */
const names = new Intl.Collator(undefined, { numeric: true });
const RANK = { some: 0, waiting: 0, retrying: 0, uploading: 1, unknown: 2, checking: 3, nothing: 4, on_google: 5 };
export function sorted(items, key, down, stateOf) {
  const of = { name: () => 0, status: i => RANK[stateOf(i).is], size: i => i.size, modified: i => -i.modified }[key];
  const d = down ? -1 : 1;
  return items.map(i => [i, of(i)])
    .sort(([a, x], [b, y]) => b.dir - a.dir || d * (x - y) || (key === 'name' ? d : 1) * names.compare(a.name, b.name))
    .map(x => x[0]);
}

export const size = b => b < 1000 ? `${b} B` : b < 1e6 ? `${Math.round(b / 1e3)} KB` : b < 1e9 ? `${(b / 1e6).toFixed(b < 1e7 ? 1 : 0)} MB` : `${(b / 1e9).toFixed(1)} GB`;
export const time = s => s < 5 ? 'a few seconds' : s < 90 ? `about ${Math.round(s)} seconds` : s < 5400 ? `about ${Math.round(s / 60)} minutes` : `about ${Math.round(s / 3600)} hours`;
